//! The one registry writer (spec §5.6). Every write, from any command or from
//! the daemon, goes through [`edit`]:
//!
//! 1. take an exclusive lock on `registry.lock` (`flock` on unix, `LockFileEx`
//!    on Windows, both through `std::fs::File::try_lock`), waiting up to
//!    [`EditOptions::lock_timeout`];
//! 2. read the registry and keep its bytes;
//! 3. apply the change to a [`RegistryDoc`] (comments and formatting kept);
//! 4. validate the new text with `parse` and `check`; any error aborts and
//!    nothing is written;
//! 5. write a temp file in the same folder and flush it to disk;
//! 6. read the registry again: a hand edit since step 2 (hand edits do not
//!    take the lock) means start over from step 2, once; a second one fails
//!    with [`WriteError::ChangedDuringWrite`] and the hand edit stays;
//! 7. rename the temp file over the registry.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::check::{check, Finding, Report};
use super::doc::{EditError, RegistryDoc};
use super::parse::{parse_all, ParseError};
use crate::paths::PorterPaths;
use crate::strings::registry as msg;

/// Why a write did not happen. In every case the registry is unchanged.
#[derive(Debug)]
pub enum WriteError {
    /// Another writer held the lock for longer than the timeout.
    Locked,
    /// `registry.lock` (in `PORTER_HOME`) could not be made or locked: its
    /// folder is missing and cannot be made, is a file, or is read-only.
    Lock {
        path: PathBuf,
        error: io::Error,
    },
    /// The registry (or the result of the change) breaks the schema or a rule.
    Invalid(Report),
    /// The file was edited by hand during the write, twice in a row.
    ChangedDuringWrite,
    Io(io::Error),
    /// The change itself refused (an unknown project, activity or service).
    Edit(EditError),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Locked => f.write_str(msg::WRITE_LOCKED),
            WriteError::Lock { path, error } => {
                f.write_str(&msg::lock_unusable(path.display(), error))
            }
            WriteError::Invalid(report) => f.write_str(&msg::write_invalid(report.errors.len())),
            WriteError::ChangedDuringWrite => f.write_str(msg::WRITE_CHANGED),
            WriteError::Io(e) => write!(f, "{e}"),
            WriteError::Edit(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<io::Error> for WriteError {
    fn from(e: io::Error) -> Self {
        WriteError::Io(e)
    }
}

/// A test hook: the attempt number and the temp file.
pub type BeforeRename<'a> = dyn FnMut(usize, &Path) + 'a;

/// How [`edit_with`] behaves; [`edit`] uses the defaults.
pub struct EditOptions<'a> {
    /// How long to wait for another writer.
    pub lock_timeout: Duration,
    /// Called with the attempt number (0, then 1) and the temp file just
    /// before the registry is compared again and replaced. For tests.
    pub before_rename: Option<&'a mut BeforeRename<'a>>,
}

impl Default for EditOptions<'_> {
    fn default() -> Self {
        EditOptions {
            lock_timeout: Duration::from_secs(10),
            before_rename: None,
        }
    }
}

/// Changes the registry at `paths.registry` through `change`. `change` may
/// run twice: when the file is edited by hand during the write, it is applied
/// again to the new content.
pub fn edit<T>(
    paths: &PorterPaths,
    change: impl FnMut(&mut RegistryDoc) -> Result<T, EditError>,
) -> Result<T, WriteError> {
    edit_with(paths, EditOptions::default(), change)
}

/// [`edit`] with options.
pub fn edit_with<T>(
    paths: &PorterPaths,
    mut options: EditOptions<'_>,
    mut change: impl FnMut(&mut RegistryDoc) -> Result<T, EditError>,
) -> Result<T, WriteError> {
    // No registry, no lock file: `registry.lock` is only made for a
    // registry that exists (a symlink to nowhere counts as missing).
    fs::metadata(&paths.registry)?;
    let _lock = lock(&paths.lock, options.lock_timeout)?;
    // A symlinked registry is written through to its target, so the link
    // stays a link; temp file and rename happen next to the target.
    let registry = resolve_link(&paths.registry)?;
    remove_stale_temps(&registry);
    for attempt in 0..2 {
        let original = fs::read(&registry)?;
        let permissions = fs::metadata(&registry)?.permissions();
        if permissions.readonly() {
            let message = msg::read_only(&registry.display().to_string());
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, message).into());
        }
        let text = String::from_utf8(original.clone())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut doc =
            RegistryDoc::parse(&text).map_err(|e| WriteError::Invalid(schema_report(&e)))?;
        let value = change(&mut doc).map_err(WriteError::Edit)?;
        let new_text = doc.text();
        if new_text == text {
            return Ok(value);
        }
        validate(&new_text)?;

        let temp = temp_path(&registry);
        let result = write_temp(&temp, new_text.as_bytes())
            // The new file gets the old one's mode (a 600 registry stays 600).
            .and_then(|()| fs::set_permissions(&temp, permissions.clone()))
            .and_then(|()| {
                if let Some(hook) = options.before_rename.as_mut() {
                    hook(attempt, &temp);
                }
                if fs::read(&registry)? != original {
                    return Ok(false);
                }
                rename(&temp, &registry)?;
                Ok(true)
            });
        match result {
            Ok(true) => return Ok(value),
            Ok(false) => {
                let _ = fs::remove_file(&temp);
            }
            Err(e) => {
                let _ = fs::remove_file(&temp);
                return Err(e.into());
            }
        }
    }
    Err(WriteError::ChangedDuringWrite)
}

/// Creates the registry with `text` if there is none (`porter adopt` on a
/// first run). Under the lock, with `create_new`, so an existing file is
/// never overwritten. Returns whether the file was created.
pub fn create(paths: &PorterPaths, text: &str) -> Result<bool, WriteError> {
    create_with(paths, CreateOptions::default(), text)
}

/// A test hook: the temp file, just before it is published as the registry.
pub type BeforePublish<'a> = dyn FnMut(&Path) + 'a;

/// How [`create_with`] behaves; [`create`] uses the defaults.
#[derive(Default)]
pub struct CreateOptions<'a> {
    /// Called with the temp file after the last existence check, right
    /// before it is published. For tests: a file made here stands for one
    /// made without the lock (by hand, by an editor, by another
    /// `PORTER_HOME`) between the check and the publish.
    pub before_publish: Option<&'a mut BeforePublish<'a>>,
}

/// [`create`] with options.
pub fn create_with(
    paths: &PorterPaths,
    mut options: CreateOptions<'_>,
    text: &str,
) -> Result<bool, WriteError> {
    let _lock = lock(&paths.lock, EditOptions::default().lock_timeout)?;
    if fs::symlink_metadata(&paths.registry).is_ok() {
        return Ok(false);
    }
    if let Some(dir) = paths.registry.parent() {
        fs::create_dir_all(dir)?;
    }
    // A complete temp file renamed into place, as every write: a crash
    // leaves no half-written registry. The temp file itself is `create_new`.
    let temp = temp_path(&paths.registry);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| {
            // Checked again under the lock, right before the rename: hand
            // creation does not take the lock.
            if fs::symlink_metadata(&paths.registry).is_ok() {
                return Ok(false);
            }
            if let Some(hook) = options.before_publish.as_mut() {
                hook(&temp);
            }
            publish_new(&temp, &paths.registry)
        });
    let _ = fs::remove_file(&temp);
    Ok(written?)
}

/// Makes the complete `temp` file appear as `target` only if `target` does
/// not exist. A rename would replace a file made without the lock since the
/// last check; a hard link refuses it in the same step (`link(2)`,
/// `CreateHardLinkW`). Returns whether `target` was made; the caller removes
/// `temp`.
fn publish_new(temp: &Path, target: &Path) -> io::Result<bool> {
    match fs::hard_link(temp, target) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        // A file system without hard links (FAT, exFAT, some network
        // shares): the rename, after one more check, is the best left.
        Err(e) if links_unsupported(&e) => {
            if fs::symlink_metadata(target).is_ok() {
                return Ok(false);
            }
            rename(temp, target).map(|()| true)
        }
        Err(e) => Err(e),
    }
}

/// Errors that mean "this file system has no hard links", never "the target
/// exists": `Unsupported` (`ENOTSUP`, `EOPNOTSUPP`, `ENOSYS`,
/// `ERROR_NOT_SUPPORTED`); `EPERM` on unix, which Linux returns for a file
/// system without links; `ERROR_INVALID_FUNCTION` (1) on Windows, which FAT
/// returns. A real permission problem falls through to the rename and fails
/// there with its own error.
fn links_unsupported(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    match e.raw_os_error() {
        Some(1) => true, // EPERM on unix, ERROR_INVALID_FUNCTION on Windows.
        _ => false,
    }
}

/// Holds `registry.lock` until dropped (the OS releases it with the file).
fn lock(path: &Path, timeout: Duration) -> Result<File, WriteError> {
    let unusable = |error: io::Error| WriteError::Lock {
        path: path.to_path_buf(),
        error,
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(unusable)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(unusable)?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::WouldBlock) => return Err(WriteError::Locked),
            Err(TryLockError::Error(e)) => return Err(unusable(e)),
        }
    }
}

fn validate(text: &str) -> Result<(), WriteError> {
    let (registry, _) = parse_all(text).map_err(|e| WriteError::Invalid(schema_report(&e)))?;
    let report = check(&registry);
    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(WriteError::Invalid(report))
    }
}

/// Schema and YAML errors as a report, so callers handle one shape.
fn schema_report(errors: &[ParseError]) -> Report {
    Report {
        errors: errors
            .iter()
            .map(|e| Finding {
                rule: "schema",
                message: msg::at_line(e.line, &e.message),
                path: String::new(),
            })
            .collect(),
        warnings: vec![],
    }
}

/// The registry's real file: the target when `path` is a symlink.
fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path),
        Ok(_) => Ok(path.to_path_buf()),
        Err(e) => Err(e),
    }
}

/// Temp files of writers that died more than an hour ago. A live writer's
/// temp file exists for milliseconds, and only under the lock we hold.
fn remove_stale_temps(registry: &Path) {
    let (Some(dir), Some(name)) = (registry.parent(), registry.file_name()) else {
        return;
    };
    let prefix = format!(".{}.porter-tmp-", name.to_string_lossy());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE_TEMP);
        if stale && entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// How old a leftover temp file must be to be removed.
const STALE_TEMP: Duration = Duration::from_secs(3600);

/// A temp file next to the registry, so the rename stays on one file system.
fn temp_path(registry: &Path) -> PathBuf {
    let name = registry
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    registry.with_file_name(format!(".{name}.porter-tmp-{}", std::process::id()))
}

fn write_temp(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Renames over the registry. Windows refuses while another process (an
/// editor, the daemon's reader) has the file open without delete sharing;
/// that passes quickly, so retry for a short while.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            // ERROR_ACCESS_DENIED, or ERROR_SHARING_VIOLATION (32).
            Err(e)
                if cfg!(windows)
                    && (e.kind() == io::ErrorKind::PermissionDenied
                        || e.raw_os_error() == Some(32))
                    && tries < 50 =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_target_is_never_taken_for_missing_hard_links() {
        let exists = io::Error::from(io::ErrorKind::AlreadyExists);
        assert!(!links_unsupported(&exists));
        // EEXIST on unix; ERROR_FILE_EXISTS and ERROR_ALREADY_EXISTS on Windows.
        for code in [17, 80, 183] {
            assert!(!links_unsupported(&io::Error::from_raw_os_error(code)));
        }
        assert!(links_unsupported(&io::Error::from(
            io::ErrorKind::Unsupported
        )));
        assert!(links_unsupported(&io::Error::from_raw_os_error(1)));
    }
}
