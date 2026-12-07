//! Service logs (spec §7.3, §7.6): one file per service at
//! `<home>/logs/<project>/<service>.log`, written by the child itself.
//!
//! - The daemon opens the file in **append mode** and hands it to the child
//!   as stdout and stderr. There is no pipe: a pipe breaks when the daemon
//!   restarts (v0.1 saw `EPIPE` crashes).
//! - Rotation is **copytruncate** at 5 MB, keeping 3 files (`.log`, `.log.1`,
//!   `.log.2`), run from the daemon's tick. The child keeps writing through
//!   its handle; append mode puts every write at the new end, so a truncated
//!   file never gets a hole of NUL bytes.
//! - A [`Follower`] tails a file and recognises a rotation by the change of
//!   `.log.1`: a size smaller than the last offset is not enough, because a
//!   new record after the truncation can be as long as the old offset.
//! - Followers exist only while the UI shows a log. A spawned one calls its
//!   handlers from its own thread; see [`FollowHandle`] for the contract.
//! - On Windows every handle allows the others to read, write and delete
//!   (Rust's default share mode), so the daemon can copy and truncate the
//!   file while the child holds it open.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, SystemTime};

/// Rotation threshold.
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Files kept: the log itself, `.1` and `.2`.
pub const KEEP: usize = 3;
/// Lines `tail` returns when the caller does not say.
pub const DEFAULT_TAIL: usize = 200;
/// The largest number of lines `tail` returns.
pub const MAX_TAIL: usize = 5000;
/// How often a spawned follower looks at its file (v0.1: 500 ms).
pub const FOLLOW_INTERVAL: Duration = Duration::from_millis(500);

/// Opens `path` for a child's stdout and stderr: append mode, parent folders
/// created. Pass the same handle as both (`Stdio::from(file.try_clone()?)`).
pub fn open_for_child(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Append mode: after a truncation the child's next write lands at the new
    // end (offset 0), not at its old offset with a hole of NULs before it.
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    share_everything(&mut options);
    options.open(path)
}

/// Windows: let other handles read, write and delete while this one is
/// open (`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`), so the
/// daemon can copy and truncate the log the child holds. It is Rust's
/// default too; it is spelled out because rotation depends on it.
#[cfg(windows)]
fn share_everything(options: &mut OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x1 | 0x2 | 0x4;
    options.share_mode(FILE_SHARE_READ_WRITE_DELETE);
}

#[cfg(not(windows))]
fn share_everything(_options: &mut OpenOptions) {}

/// Rotates `path` when it reaches [`MAX_BYTES`]; returns whether it did.
pub fn rotate_if_needed(path: &Path) -> io::Result<bool> {
    rotate_with(path, MAX_BYTES, KEEP)
}

/// [`rotate_if_needed`] with an explicit threshold and number of files
/// (`keep` counts the log itself). Copytruncate: the older copies move up
/// (`.1` → `.2`, the oldest is replaced), the log is copied to a new `.1`,
/// then truncated in place. A log that grew past `max` (a burst between two
/// ticks) keeps only its last `max` bytes in the copy, so a rotation never
/// copies an unbounded file. If the copy fails (a full disk), the half-made
/// `.1` is removed and the log is not truncated.
///
/// Bytes the child writes between the copy and the truncation are lost;
/// that is the price of never reopening the child's file. Rotation has a
/// single caller, the daemon's tick: two rotations of one file at the same
/// time are not supported.
pub fn rotate_with(path: &Path, max: u64, keep: usize) -> io::Result<bool> {
    rotate_using(path, max, keep, copy_tail)
}

/// Copies `from` after its first `skip` bytes into `to`.
fn copy_tail(from: &mut File, to: &mut File, skip: u64) -> io::Result<()> {
    from.seek(SeekFrom::Start(skip))?;
    io::copy(from, to)?;
    to.sync_all()
}

/// [`rotate_with`] with the copy step injected, for the failure test.
pub(crate) fn rotate_using(
    path: &Path,
    max: u64,
    keep: usize,
    mut copy: impl FnMut(&mut File, &mut File, u64) -> io::Result<()>,
) -> io::Result<bool> {
    let size = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if size < max || keep < 2 {
        return Ok(false);
    }
    for n in (2..keep).rev() {
        let older = numbered(path, n - 1);
        if older.exists() {
            std::fs::rename(&older, numbered(path, n))?;
        }
    }
    // A new `.1` every time (a fresh file, not overwritten in place): its
    // change is how a follower recognises the rotation.
    let first = numbered(path, 1);
    if keep == 2 {
        let _ = std::fs::remove_file(&first);
    }
    let mut source = File::open(path)?;
    let mut target = File::create(&first)?;
    if let Err(e) = copy(&mut source, &mut target, size.saturating_sub(max)) {
        drop(target);
        let _ = std::fs::remove_file(&first);
        return Err(e);
    }
    OpenOptions::new().write(true).open(path)?.set_len(0)?;
    Ok(true)
}

/// `<path>.<n>`.
fn numbered(path: &Path, n: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    PathBuf::from(name)
}

/// The number of lines for a `?n=` parameter, exactly as v0.1 `clampLines`:
/// `Math.min(5000, Math.max(1, Math.trunc(Number(raw))))`, and
/// [`DEFAULT_TAIL`] for a missing or empty value or one that is not a finite
/// number. The API keeps v0.1's request shapes (spec §7.8), so `3.5`, `+5`,
/// `1e3` and `0x10` mean what they meant there.
pub fn lines_param(raw: Option<&str>) -> usize {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return DEFAULT_TAIL;
    };
    match js_number(raw) {
        Some(n) if n.is_finite() => n.trunc().clamp(1.0, MAX_TAIL as f64) as usize,
        _ => DEFAULT_TAIL,
    }
}

/// JavaScript's `Number(string)` for the forms a query value can take:
/// surrounding white space, an empty string as 0, `0x` / `0o` / `0b`
/// integers, and decimal literals with an optional sign, fraction and
/// exponent. `None` stands for `NaN`. `Infinity` is not finite either way,
/// so it is not parsed.
fn js_number(raw: &str) -> Option<f64> {
    let s = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if s.is_empty() {
        return Some(0.0);
    }
    let lower = s.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = lower.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return None;
            }
            return Some(digits.chars().fold(0.0, |acc, c| {
                acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
            }));
        }
    }
    // [+-]? (digits [. digits?] | . digits) ([eE] [+-]? digits)?
    let bytes = lower.as_bytes();
    let mut i = usize::from(matches!(bytes[0], b'+' | b'-'));
    let int = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    i += int;
    let mut frac = 0;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        frac = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        i += frac;
    }
    if int + frac == 0 {
        return None;
    }
    if bytes.get(i) == Some(&b'e') {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let exp = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        if exp == 0 {
            return None;
        }
        i += exp;
    }
    if i != bytes.len() {
        return None;
    }
    lower.parse::<f64>().ok()
}

/// How far back [`tail`] reads at most: a log rotates at [`MAX_BYTES`], so
/// this only bounds a file that grew past it between two ticks.
const TAIL_READ_LIMIT: u64 = 4 * MAX_BYTES;
const TAIL_CHUNK: u64 = 64 * 1024;

/// The last `n` lines of `path` (`n` clamped to 1..=[`MAX_TAIL`]), without
/// line endings (`\n` or `\r\n`); invalid UTF-8 is replaced. A missing file
/// has no lines. A file truncated by a rotation while it is read is read
/// again, never reported as an error.
pub fn tail(path: &Path, n: usize) -> io::Result<Vec<String>> {
    let n = n.clamp(1, MAX_TAIL);
    // A rotation truncates the file between the size and the read: try again.
    for _ in 0..TAIL_ATTEMPTS {
        if let Some(lines) = tail_once(path, n)? {
            return Ok(lines);
        }
    }
    Ok(Vec::new())
}

const TAIL_ATTEMPTS: usize = 5;

/// `None` when the file shrank while it was read.
fn tail_once(path: &Path, n: usize) -> io::Result<Option<Vec<String>>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Some(Vec::new())),
        Err(e) => return Err(e),
    };
    let size = file.metadata()?.len();
    let floor = size.saturating_sub(TAIL_READ_LIMIT);
    // Read backwards until the window holds n complete lines. Each step
    // copies the window again, so a single line of megabytes costs time
    // quadratic in its length; logs rotate at 5 MB, which bounds it.
    let mut start = size;
    let mut window: Vec<u8> = Vec::new();
    while start > floor {
        let from = start.saturating_sub(TAIL_CHUNK).max(floor);
        let want = start - from;
        let mut chunk = Vec::with_capacity(want as usize);
        file.seek(SeekFrom::Start(from))?;
        (&mut file).take(want).read_to_end(&mut chunk)?;
        if (chunk.len() as u64) < want {
            return Ok(None);
        }
        chunk.extend_from_slice(&window);
        window = chunk;
        start = from;
        let body = window.strip_suffix(b"\n").unwrap_or(&window);
        if bytecount(body, b'\n') >= n {
            break;
        }
    }
    let mut all = split_lines(&window);
    // The first line of a window that does not start the file may be cut.
    if start > 0 && !all.is_empty() {
        all.remove(0);
    }
    let skip = all.len().saturating_sub(n);
    Ok(Some(all.split_off(skip)))
}

fn bytecount(bytes: &[u8], b: u8) -> usize {
    bytes.iter().filter(|x| **x == b).count()
}

/// Lines of `bytes` without their endings; a final newline adds no empty line.
fn split_lines(bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let body = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    body.split(|b| *b == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            String::from_utf8_lossy(line).into_owned()
        })
        .collect()
}

/// What identifies a `.1` copy: rotation always makes a new one, so a change
/// of this mark is a rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    len: u64,
    modified: Option<SystemTime>,
    id: Option<FileId>,
}

fn mark(path: &Path) -> io::Result<Option<Mark>> {
    match std::fs::metadata(path) {
        Ok(meta) => Ok(Some(Mark {
            len: meta.len(),
            modified: meta.modified().ok(),
            id: file_id(path, &meta),
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// What identifies a file itself: copytruncate keeps it, a new file under
/// the same name (renamed over it, or deleted and created again) changes
/// it. The device and inode on unix; the volume serial number and the
/// 128-bit file ID on Windows. Creation time is no identity there: NTFS
/// "tunnelling" gives a file created under a name deleted or renamed away
/// within ~15 s the old file's creation time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileId {
    /// The device on unix, the volume serial number on Windows.
    volume: u64,
    /// The inode on unix, the file ID on Windows.
    file: u128,
}

#[cfg(unix)]
pub(crate) fn file_id(_path: &Path, meta: &std::fs::Metadata) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    Some(FileId {
        volume: meta.dev(),
        file: u128::from(meta.ino()),
    })
}

/// `None` when the file cannot be opened right now; a missing identity is
/// never taken as a change.
#[cfg(windows)]
pub(crate) fn file_id(path: &Path, _meta: &std::fs::Metadata) -> Option<FileId> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO,
    };
    let file = File::open(path).ok()?;
    let handle = file.as_raw_handle();
    // FILE_ID_INFO: a 128-bit ID that stays unique on ReFS as well.
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the handle is open for the duration of the call, and the
    // buffer is a FILE_ID_INFO of the size passed.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok != 0 {
        return Some(FileId {
            volume: info.VolumeSerialNumber,
            file: u128::from_le_bytes(info.FileId.Identifier),
        });
    }
    // Older systems: the 64-bit index from GetFileInformationByHandle.
    let mut basic = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: as above, with a BY_HANDLE_FILE_INFORMATION.
    if unsafe { GetFileInformationByHandle(handle, &mut basic) } == 0 {
        return None;
    }
    let index = (u64::from(basic.nFileIndexHigh) << 32) | u64::from(basic.nFileIndexLow);
    Some(FileId {
        volume: u64::from(basic.dwVolumeSerialNumber),
        file: u128::from(index),
    })
}

/// Bytes `from..to` of `path`; fewer if the file shrank meanwhile, none if
/// it is gone.
fn read_range(path: &Path, from: u64, to: u64) -> io::Result<Vec<u8>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    file.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::with_capacity(to.saturating_sub(from) as usize);
    file.take(to.saturating_sub(from)).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Follows one log file from its current end, across copytruncate.
pub struct Follower {
    path: PathBuf,
    copy: PathBuf,
    offset: u64,
    /// Bytes after the last newline: a poll can split a line, or a UTF-8
    /// character, so they wait for the rest (at most [`PARTIAL_LIMIT`]).
    partial: Vec<u8>,
    /// The last bytes read before `offset`, to check that a new `.1` is a
    /// full copy that lines up with `offset`; `None` when they could not be
    /// read, and then the copy is not trusted.
    seen: Option<Vec<u8>>,
    mark: Option<Mark>,
    id: Option<FileId>,
}

/// An unfinished line longer than this (a `\r` progress bar, binary output)
/// is delivered as it is rather than held without bound.
const PARTIAL_LIMIT: usize = 64 * 1024;
/// How many bytes before the offset are kept in `seen`.
const SEEN: u64 = 64;

/// The last [`SEEN`] bytes of `bytes`.
fn last_bytes(mut bytes: Vec<u8>) -> Vec<u8> {
    let cut = bytes.len().saturating_sub(SEEN as usize);
    bytes.drain(..cut);
    bytes
}

impl Follower {
    /// Starts at the end of `path`; a missing file starts at 0.
    pub fn new(path: &Path) -> io::Result<Follower> {
        let copy = numbered(path, 1);
        let (offset, id) = match std::fs::metadata(path) {
            Ok(meta) => (meta.len(), file_id(path, &meta)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (0, None),
            Err(e) => return Err(e),
        };
        Ok(Follower {
            seen: read_range(path, offset.saturating_sub(SEEN), offset).ok(),
            path: path.to_path_buf(),
            mark: mark(&copy)?,
            copy,
            offset,
            partial: Vec::new(),
            id,
        })
    }

    /// The complete lines written since the last poll. A missing file has
    /// nothing new. Any other error is returned and changes nothing: the
    /// next poll goes on from the same place, unfinished line included.
    ///
    /// After a rotation the lines written between the last poll and the
    /// copy are read from the new `.1` first, when it is a full copy that
    /// lines up with the last offset; a record the rotation cut short is
    /// delivered as a line of its own.
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        // Every read comes first; the state changes only after all succeed.
        let rotation = mark(&self.copy)?;
        let meta = match std::fs::metadata(&self.path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let size = meta.len();
        let id = file_id(&self.path, &meta);
        // "Smaller than the offset" is not enough: a record written after the
        // truncation can be as long as the old offset, or longer.
        let rotated = rotation.is_some() && rotation != self.mark;
        let mut before_rotation = Vec::new();
        let (from, continues) = if rotated {
            let copied = rotation.as_ref().map_or(0, |m| m.len);
            // The copy exists but the file is not truncated yet (another
            // process is half-way through): wait, or the old part is read
            // twice.
            if copied > 0 && size >= copied && self.starts_with_copy(copied)? {
                return Ok(Vec::new());
            }
            if copied > self.offset && self.copy_lines_up()? {
                before_rotation = read_range(&self.copy, self.offset, copied)?;
            }
            (0, true)
        } else if matches!((self.id, id), (Some(old), Some(new)) if old != new)
            || size < self.offset
        {
            (0, false) // replaced by another file, or truncated by someone else
        } else {
            (self.offset, true)
        };
        let chunk = if size > from {
            read_range(&self.path, from, size)?
        } else {
            Vec::new()
        };
        // A rotation during the read: what was read may be from the old file.
        if mark(&self.copy)? != rotation {
            return Ok(Vec::new());
        }

        let mut head = std::mem::take(&mut self.partial);
        if !continues {
            head.clear();
        }
        let mut out = Vec::new();
        if rotated {
            // The old file ends here: its unfinished record is a line too.
            head.extend_from_slice(&before_rotation);
            out = split_lines(&head);
            head.clear();
        }
        let continuing = from == self.offset && !rotated;
        self.seen = match self.seen.take() {
            Some(mut seen) if continuing => {
                seen.extend_from_slice(&chunk);
                Some(last_bytes(seen))
            }
            // A read from 0, or one long enough, is known on its own.
            _ if from == 0 || chunk.len() as u64 >= SEEN => Some(last_bytes(chunk.clone())),
            _ => None,
        };
        self.mark = rotation;
        if id.is_some() {
            self.id = id;
        }
        self.offset = from + chunk.len() as u64;

        head.extend_from_slice(&chunk);
        if let Some(nl) = head.iter().rposition(|b| *b == b'\n') {
            self.partial = head.split_off(nl + 1);
            out.extend(split_lines(&head));
        } else {
            self.partial = head;
        }
        if self.partial.len() > PARTIAL_LIMIT {
            out.extend(split_lines(&std::mem::take(&mut self.partial)));
        }
        Ok(out)
    }

    fn starts_with_copy(&self, copied: u64) -> io::Result<bool> {
        let n = copied.min(64 * 1024);
        Ok(read_range(&self.path, 0, n)? == read_range(&self.copy, 0, n)?)
    }

    /// Whether the copy holds, just before `offset`, the bytes this follower
    /// read there: then it is a full copy and `copy[offset..]` is what was
    /// written since. A copy of only the tail (a huge log) does not line up.
    fn copy_lines_up(&self) -> io::Result<bool> {
        let Some(seen) = &self.seen else {
            return Ok(false);
        };
        let start = self.offset - seen.len() as u64;
        Ok(read_range(&self.copy, start, self.offset)? == *seen)
    }
}

/// Why a spawned follower could not deliver lines. Following goes on after
/// either.
#[derive(Debug)]
pub enum FollowError {
    /// The file could not be read (not counting "it is gone for now").
    Read(io::Error),
    /// The line handler panicked; the message, if it had one.
    Handler(String),
}

/// A follower running on its own thread. Dropping it wakes the thread and
/// joins it: it stops without waiting for the next poll, once the handler
/// call in flight (if any) returns. So never drop a handle from inside its
/// own handlers, and make the handlers neither block nor take a lock that
/// the code dropping the handle holds.
pub struct FollowHandle {
    polls: Arc<AtomicU64>,
    /// Dropped to wake and stop the thread.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FollowHandle {
    /// Polls made so far.
    pub fn polls(&self) -> u64 {
        self.polls.load(Ordering::SeqCst)
    }
}

impl Drop for FollowHandle {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Follower {
    /// Follows `path` on a thread, polling every `interval` (the daemon uses
    /// [`FOLLOW_INTERVAL`]; the thread sleeps in between, it never spins).
    /// New lines go to `on_lines`; read errors and panics of `on_lines` go
    /// to `on_error`, and following goes on. A panic of `on_error` itself is
    /// caught and dropped: there is nowhere left to report it.
    ///
    /// Contract (see [`FollowHandle`]): the handlers must not block and must
    /// not take locks held by whoever drops the handle.
    pub fn spawn(
        path: &Path,
        interval: Duration,
        mut on_lines: impl FnMut(Vec<String>) + Send + 'static,
        mut on_error: impl FnMut(FollowError) + Send + 'static,
    ) -> io::Result<FollowHandle> {
        let mut follower = Follower::new(path)?;
        let polls = Arc::new(AtomicU64::new(0));
        let (stop, wake) = mpsc::channel::<()>();
        let counter = polls.clone();
        let thread = std::thread::Builder::new()
            .name("porter-log-follow".into())
            .spawn(move || {
                // Sleeps until the interval passes or the handle is dropped.
                while let Err(mpsc::RecvTimeoutError::Timeout) = wake.recv_timeout(interval) {
                    counter.fetch_add(1, Ordering::SeqCst);
                    let lines = match follower.poll() {
                        Ok(lines) if lines.is_empty() => continue,
                        Ok(lines) => lines,
                        Err(e) => {
                            report(&mut on_error, FollowError::Read(e));
                            continue;
                        }
                    };
                    let delivered = panic::catch_unwind(AssertUnwindSafe(|| on_lines(lines)));
                    if let Err(payload) = delivered {
                        report(&mut on_error, FollowError::Handler(panic_message(&payload)));
                    }
                }
            })?;
        Ok(FollowHandle {
            polls,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

/// Calls the error handler; its own panic must not end the thread.
fn report(on_error: &mut impl FnMut(FollowError), error: FollowError) {
    let _ = panic::catch_unwind(AssertUnwindSafe(|| on_error(error)));
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicU32;

    const MB: usize = 1024 * 1024;

    /// A fresh folder under the system temp dir, with a space and
    /// non-ASCII characters in its name; removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("porter logs Анна-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dot(path: &Path, n: usize) -> PathBuf {
        let mut s = path.as_os_str().to_owned();
        s.push(format!(".{n}"));
        PathBuf::from(s)
    }

    /// Rotates at the file's current size, so the copy is a full copy.
    fn rotate_now(path: &Path) -> bool {
        let size = std::fs::metadata(path).unwrap().len().max(1);
        rotate_with(path, size, KEEP).unwrap()
    }

    fn lines(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn open_for_child_creates_folders_and_appends() {
        let dir = TempDir::new();
        let log = dir.file("demo project/web.log");
        let mut a = open_for_child(&log).unwrap();
        a.write_all(b"first\n").unwrap();
        let mut b = open_for_child(&log).unwrap();
        b.write_all(b"second\n").unwrap();
        a.write_all(b"third\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "first\nsecond\nthird\n"
        );
    }

    #[test]
    fn rotation_leaves_no_nul_bytes() {
        let dir = TempDir::new();
        let log = dir.file("api.log");
        let mut child = open_for_child(&log).unwrap();
        child.write_all(&vec![b'x'; 6 * MB]).unwrap();
        assert!(rotate_if_needed(&log).unwrap());
        // The child keeps writing through the same handle.
        child.write_all("after rotation\n".as_bytes()).unwrap();
        drop(child);
        let body = std::fs::read(&log).unwrap();
        assert!(!body.contains(&0), "no NUL hole");
        assert_eq!(body, b"after rotation\n");
        // 6 MB is past the limit: the copy keeps the newest 5 MB.
        assert_eq!(std::fs::metadata(dot(&log, 1)).unwrap().len(), MAX_BYTES);
    }

    #[test]
    fn rotation_keeps_at_most_three_files() {
        let dir = TempDir::new();
        let log = dir.file("api.log");
        for i in 0..4u8 {
            let mut f = open_for_child(&log).unwrap();
            f.write_all(&vec![b'0' + i; MB]).unwrap();
            assert!(rotate_with(&log, (MB / 2) as u64, 3).unwrap());
        }
        assert!(dot(&log, 1).exists() && dot(&log, 2).exists());
        assert!(!dot(&log, 3).exists());
        // .1 holds the newest copy, .2 the one before.
        assert_eq!(std::fs::read(dot(&log, 1)).unwrap()[0], b'3');
        assert_eq!(std::fs::read(dot(&log, 2)).unwrap()[0], b'2');
    }

    #[test]
    fn rotation_below_the_limit_or_without_a_file_does_nothing() {
        let dir = TempDir::new();
        let log = dir.file("api.log");
        assert!(!rotate_if_needed(&log).unwrap(), "no file");
        open_for_child(&log).unwrap().write_all(b"small\n").unwrap();
        assert!(!rotate_if_needed(&log).unwrap());
        assert!(!dot(&log, 1).exists());
    }

    #[test]
    fn tail_bounds_1_to_5000() {
        assert_eq!(lines_param(None), 200);
        assert_eq!(lines_param(Some("")), 200);
        assert_eq!(lines_param(Some("abc")), 200);
        assert_eq!(lines_param(Some("3.5")), 3);
        assert_eq!(lines_param(Some("50")), 50);
        assert_eq!(lines_param(Some("0")), 1);
        assert_eq!(lines_param(Some("-7")), 1);
        assert_eq!(lines_param(Some("99999")), 5000);
        assert_eq!(lines_param(Some("99999999999999999999")), 5000);

        let dir = TempDir::new();
        let log = dir.file("big.log");
        let mut f = open_for_child(&log).unwrap();
        for i in 0..6000 {
            writeln!(f, "line {i}").unwrap();
        }
        assert_eq!(tail(&log, 0).unwrap(), lines(&["line 5999"]));
        let most = tail(&log, 10_000).unwrap();
        assert_eq!(most.len(), 5000);
        assert_eq!(most[0], "line 1000");
        assert_eq!(tail(&log, DEFAULT_TAIL).unwrap().len(), 200);
    }

    #[test]
    fn tail_last_lines() {
        let dir = TempDir::new();
        let log = dir.file("t.log");
        assert!(tail(&log, 5).unwrap().is_empty(), "no file, no lines");
        open_for_child(&log)
            .unwrap()
            .write_all("a\nб\r\nc\nd\n".as_bytes())
            .unwrap();
        assert_eq!(
            tail(&log, 3).unwrap(),
            lines(&["б", "c", "d"]),
            "CRLF ends lines too"
        );
        open_for_child(&log)
            .unwrap()
            .write_all(b"unfinished")
            .unwrap();
        assert_eq!(tail(&log, 2).unwrap(), lines(&["d", "unfinished"]));
    }

    #[test]
    fn tail_reads_long_lines_beyond_one_chunk() {
        let dir = TempDir::new();
        let log = dir.file("long.log");
        let long = "z".repeat(300 * 1024);
        let mut f = open_for_child(&log).unwrap();
        writeln!(f, "{long}").unwrap();
        writeln!(f, "{long}").unwrap();
        assert_eq!(tail(&log, 2).unwrap(), vec![long.clone(), long]);
    }

    #[test]
    fn follower_starts_at_the_end() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        child.write_all(b"old\n").unwrap();
        let mut f = Follower::new(&log).unwrap();
        assert!(f.poll().unwrap().is_empty(), "old lines are not replayed");
        child.write_all(b"new\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["new"]));
    }

    #[test]
    fn follower_sees_new_lines_and_survives_truncation() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all("one\n".as_bytes()).unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["one"]));
        assert!(rotate_now(&log));
        child.write_all("2\n".as_bytes()).unwrap(); // shorter than the old offset
        assert_eq!(f.poll().unwrap(), lines(&["2"]));
    }

    #[test]
    fn follow_survives_rotation_when_new_size_equals_old_offset() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["one"]));
        assert!(rotate_now(&log));
        // Exactly as long as the old offset: the size alone shows no change.
        child.write_all(b"two\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["two"]));
    }

    #[test]
    fn follow_after_rotation_reads_a_record_longer_than_the_old_offset() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\n").unwrap();
        f.poll().unwrap();
        rotate_now(&log);
        child
            .write_all("two, and much longer than before\n".as_bytes())
            .unwrap();
        assert_eq!(
            f.poll().unwrap(),
            lines(&["two, and much longer than before"])
        );
    }

    #[test]
    fn follow_poll_between_truncate_and_a_write_of_the_same_length() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\n").unwrap();
        f.poll().unwrap();
        rotate_now(&log);
        assert!(f.poll().unwrap().is_empty(), "an empty file and a new .1");
        child.write_all(b"two\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["two"]));
    }

    #[test]
    fn follow_joins_a_character_split_at_a_poll_boundary() {
        let dir = TempDir::new();
        let log = dir.file("u.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        let bytes = "привет\n".as_bytes();
        child.write_all(&bytes[..3]).unwrap(); // "п" and the first byte of "р"
        assert!(f.poll().unwrap().is_empty());
        child.write_all(&bytes[3..]).unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["привет"]));
    }

    #[test]
    fn follow_waits_while_a_copy_exists_but_the_file_is_not_truncated() {
        // Another process is half-way through copytruncate.
        let dir = TempDir::new();
        let log = dir.file("h.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["one"]));
        std::fs::copy(&log, dot(&log, 1)).unwrap(); // first half
        assert!(
            f.poll().unwrap().is_empty(),
            "the old content is not read again"
        );
        File::options()
            .write(true)
            .open(&log)
            .unwrap()
            .set_len(0)
            .unwrap(); // second half
        child.write_all(b"two\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["two"]));
    }

    #[test]
    fn follow_of_a_missing_file_waits_for_it() {
        let dir = TempDir::new();
        let log = dir.file("later.log");
        let mut f = Follower::new(&log).unwrap();
        assert!(f.poll().unwrap().is_empty());
        open_for_child(&log).unwrap().write_all(b"hello\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["hello"]));
    }

    /// Waits up to 5 s for `cond`.
    fn wait_for(cond: impl Fn() -> bool) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    type Shared<T> = std::sync::Arc<std::sync::Mutex<T>>;

    #[test]
    fn failing_handler_is_reported_and_following_continues() {
        let dir = TempDir::new();
        let log = dir.file("e.log");
        let mut child = open_for_child(&log).unwrap();
        let got: Shared<Vec<String>> = Default::default();
        let errors: Shared<Vec<String>> = Default::default();
        let (g, e) = (got.clone(), errors.clone());
        let mut calls = 0;
        let _h = Follower::spawn(
            &log,
            Duration::from_millis(20),
            move |lines| {
                calls += 1;
                if calls == 1 {
                    panic!("handler failure");
                }
                g.lock().unwrap().extend(lines);
            },
            move |err| e.lock().unwrap().push(format!("{err:?}")),
        )
        .unwrap();
        child.write_all(b"one\n").unwrap();
        assert!(
            wait_for(|| !errors.lock().unwrap().is_empty()),
            "the panic is reported"
        );
        assert!(errors.lock().unwrap()[0].contains("handler failure"));
        child.write_all(b"two\n").unwrap();
        assert!(
            wait_for(|| *got.lock().unwrap() == lines(&["two"])),
            "following goes on"
        );
    }

    #[cfg(unix)]
    #[test]
    fn read_error_is_reported_not_swallowed_and_following_continues() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let log = dir.file("p.log");
        let mut child = open_for_child(&log).unwrap();
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&log).is_ok() {
            skip("running as root, a mode-000 file stays readable");
            return;
        }
        let got: Shared<Vec<String>> = Default::default();
        let errors: Shared<Vec<String>> = Default::default();
        let (g, e) = (got.clone(), errors.clone());
        let _h = Follower::spawn(
            &log,
            Duration::from_millis(20),
            move |lines| g.lock().unwrap().extend(lines),
            move |err| e.lock().unwrap().push(format!("{err:?}")),
        )
        .unwrap();
        child.write_all(b"one\n").unwrap(); // the child's handle still writes
        assert!(
            wait_for(|| !errors.lock().unwrap().is_empty()),
            "EACCES is reported"
        );
        assert!(errors.lock().unwrap()[0].starts_with("Read("));
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            wait_for(|| *got.lock().unwrap() == lines(&["one"])),
            "following goes on"
        );
    }

    #[test]
    fn follower_polls_at_its_interval_not_busy() {
        let dir = TempDir::new();
        let log = dir.file("idle.log");
        let interval = Duration::from_millis(100);
        let started = std::time::Instant::now();
        let h = Follower::spawn(&log, interval, |_| {}, |_| {}).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        let polls = h.polls();
        // Bounded by the time that really passed, so a slow CI machine does
        // not make it flaky; a busy loop would make millions.
        let most = (started.elapsed().as_millis() / interval.as_millis()) as u64 + 1;
        assert!(polls <= most, "{polls} polls, at most {most} expected");
        assert!(polls >= 1, "it polls at all");
    }

    #[test]
    fn dropping_the_handle_stops_without_waiting_for_the_interval() {
        let dir = TempDir::new();
        let log = dir.file("stop.log");
        let stopped: Shared<bool> = Default::default();
        let s = stopped.clone();
        struct OnDrop(Shared<bool>);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                *self.0.lock().unwrap() = true;
            }
        }
        let guard = OnDrop(s);
        let h = Follower::spawn(
            &log,
            Duration::from_secs(60),
            move |_| {
                let _ = &guard;
            },
            |_| {},
        )
        .unwrap();
        // Drop on a helper thread with a deadline: a broken stop would block
        // forever, and the test must fail instead of hanging the suite.
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            drop(h);
            let _ = done.send(());
        });
        assert!(
            finished.recv_timeout(Duration::from_secs(1)).is_ok(),
            "dropping the handle did not stop the follower within 1 s"
        );
        assert!(
            *stopped.lock().unwrap(),
            "the thread ended and dropped its handler"
        );
    }

    /// A skip message the test harness does not capture.
    fn skip(reason: &str) {
        let _ = writeln!(std::io::stderr(), "SKIPPED: {reason}");
    }

    #[test]
    fn lines_param_matches_v01_clamp_lines() {
        // v0.1: Math.min(5000, Math.max(1, Math.trunc(Number(raw)))), and 200
        // for a missing, empty or non-finite value.
        let cases: &[(Option<&str>, usize)] = &[
            (None, 200),
            (Some(""), 200),
            (Some("abc"), 200),
            (Some("50"), 50),
            (Some("99999"), 5000),
            (Some("0"), 1),
            (Some("-3"), 1),
            (Some("3.5"), 3),
            (Some("+5"), 5),
            (Some("1e3"), 1000),
            (Some(" "), 1),
            (Some(" 12 "), 12),
            (Some("0x10"), 16),
            (Some("0b101"), 5),
            (Some("0o7"), 7),
            (Some(".5"), 1),
            (Some("5."), 5),
            (Some("-0x10"), 200),
            (Some("Infinity"), 200),
            (Some("-Infinity"), 200),
            (Some("NaN"), 200),
            (Some("inf"), 200),
            (Some("1_000"), 200),
            (Some("9e999"), 200),
            (Some("1e-3"), 1),
            (Some("12abc"), 200),
        ];
        for (raw, want) in cases {
            assert_eq!(lines_param(*raw), *want, "{raw:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn read_error_keeps_the_partial_line() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let log = dir.file("partial.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"hel").unwrap();
        assert!(f.poll().unwrap().is_empty());
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&log).is_ok() {
            skip("running as root, a mode-000 file stays readable");
            return;
        }
        child.write_all(b"lo").unwrap();
        assert!(f.poll().is_err());
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        child.write_all(b"\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["hello"]));
    }

    #[test]
    fn tail_survives_a_concurrent_truncation() {
        // A writer fills ~600 KB and truncates, again and again; tail(5000)
        // reads several 64 KB chunks per call, so a truncation often lands
        // between the size and a read.
        let dir = TempDir::new();
        let log = dir.file("busy.log");
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (log, stop) = (log.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut f = open_for_child(&log).unwrap();
                let block = ("x".repeat(99) + "\n").repeat(100);
                while !stop.load(Ordering::SeqCst) {
                    for _ in 0..60 {
                        f.write_all(block.as_bytes()).unwrap();
                    }
                    OpenOptions::new()
                        .write(true)
                        .open(&log)
                        .unwrap()
                        .set_len(0)
                        .unwrap();
                }
            })
        };
        let (mut calls, mut errors) = (0, 0);
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until {
            calls += 1;
            if tail(&log, MAX_TAIL).is_err() {
                errors += 1;
            }
        }
        stop.store(true, Ordering::SeqCst);
        writer.join().unwrap();
        assert_eq!(
            errors, 0,
            "tail failed {errors} of {calls} times while the file was truncated"
        );
    }

    #[test]
    fn follow_keeps_lines_written_just_before_a_rotation() {
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["one"]));
        child.write_all(b"A\nB\n").unwrap();
        rotate_now(&log);
        child.write_all(b"C\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["A", "B", "C"]));
    }

    #[test]
    fn follow_ends_an_unfinished_line_at_a_rotation() {
        // The record cut by the rotation does not glue onto the new file's
        // first line.
        let dir = TempDir::new();
        let log = dir.file("f.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"one\npar").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["one"]));
        child.write_all(b"tial").unwrap();
        rotate_now(&log);
        child.write_all(b"new\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["partial", "new"]));
    }

    #[test]
    fn panicking_error_handler_does_not_stop_following() {
        let dir = TempDir::new();
        let log = dir.file("e2.log");
        let mut child = open_for_child(&log).unwrap();
        let got: Shared<Vec<String>> = Default::default();
        let g = got.clone();
        let mut calls = 0;
        let _h = Follower::spawn(
            &log,
            Duration::from_millis(20),
            move |lines| {
                calls += 1;
                if calls == 1 {
                    panic!("handler failure");
                }
                g.lock().unwrap().extend(lines);
            },
            |_| panic!("error handler failure"),
        )
        .unwrap();
        child.write_all(b"one\n").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        child.write_all(b"two\n").unwrap();
        assert!(
            wait_for(|| *got.lock().unwrap() == lines(&["two"])),
            "the thread survived both panics"
        );
    }

    #[test]
    fn rotation_of_a_huge_log_copies_only_the_last_max_bytes() {
        let dir = TempDir::new();
        let log = dir.file("huge.log");
        let mut child = open_for_child(&log).unwrap();
        let mut body = Vec::new();
        for i in 0..40_000 {
            body.extend_from_slice(format!("record {i:06}\n").as_bytes());
        }
        child.write_all(&body).unwrap();
        let max = 64 * 1024;
        assert!(rotate_with(&log, max, KEEP).unwrap());
        let copy = std::fs::read(dot(&log, 1)).unwrap();
        assert_eq!(copy.len() as u64, max);
        assert_eq!(
            copy,
            body[body.len() - max as usize..],
            "the newest bytes are kept"
        );
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);
    }

    #[test]
    fn follow_after_a_tail_only_copy_reads_no_wrong_bytes() {
        let dir = TempDir::new();
        let log = dir.file("huge.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        child.write_all(b"first line\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["first line"]));
        // A burst far beyond the limit, then a rotation that keeps only the
        // tail: the copy no longer lines up with the follower's offset.
        for i in 0..20_000 {
            writeln!(child, "burst {i:05}").unwrap();
        }
        rotate_with(&log, 4096, KEEP).unwrap();
        child.write_all(b"after\n").unwrap();
        let got = f.poll().unwrap();
        assert_eq!(got.last().map(String::as_str), Some("after"));
        assert!(
            got.iter()
                .all(|l| l == "after" || (l.starts_with("burst ") && l.len() == 11)),
            "only whole records, none cut at a wrong offset: {:?}",
            &got[..got.len().min(3)]
        );
    }

    #[test]
    fn partial_longer_than_64k_is_flushed_as_a_line() {
        let dir = TempDir::new();
        let log = dir.file("bar.log");
        let mut child = open_for_child(&log).unwrap();
        let mut f = Follower::new(&log).unwrap();
        // A progress bar redraws with \r and never ends the line.
        let bar = "\r[=====>    ] 42%".repeat(5000);
        child.write_all(bar.as_bytes()).unwrap();
        let got = f.poll().unwrap();
        assert_eq!(got.len(), 1, "flushed once it passed 64 KB");
        assert!(f.partial.is_empty());
        child.write_all(b"\ndone\n").unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["", "done"]));
    }

    #[test]
    fn follow_rereads_a_replaced_log_from_the_start() {
        let dir = TempDir::new();
        let log = dir.file("r.log");
        open_for_child(&log)
            .unwrap()
            .write_all(b"old content\n")
            .unwrap();
        let mut f = Follower::new(&log).unwrap();
        // Replaced by another file, longer than the old offset.
        let fresh = dir.file("r.log.new");
        std::fs::write(&fresh, b"a completely new file\n").unwrap();
        std::fs::rename(&fresh, &log).unwrap();
        assert_eq!(f.poll().unwrap(), lines(&["a completely new file"]));
    }

    /// NTFS tunnelling: a file created under a name that was deleted a
    /// moment ago gets the old file's creation time, so only the file ID
    /// shows that the log was replaced.
    #[cfg(windows)]
    #[test]
    fn replaced_log_detected_despite_tunnelled_creation_time() {
        let dir = TempDir::new();
        let log = dir.file("t.log");
        std::fs::write(&log, b"old content\n").unwrap();
        let mut f = Follower::new(&log).unwrap();
        let created = std::fs::metadata(&log).unwrap().created().unwrap();
        std::fs::remove_file(&log).unwrap();
        std::fs::write(&log, b"a completely new file\n").unwrap();
        let tunnelled = std::fs::metadata(&log).unwrap().created().unwrap() == created;
        assert_eq!(f.poll().unwrap(), lines(&["a completely new file"]));
        // Not required for the follower, but the reason this test exists.
        if !tunnelled {
            skip("this volume did not tunnel the creation time; the ID check still ran");
        }
    }

    #[test]
    fn failed_copy_leaves_no_partial_copy_and_no_truncation() {
        let dir = TempDir::new();
        let log = dir.file("nospace.log");
        open_for_child(&log)
            .unwrap()
            .write_all(&vec![b'y'; 4096])
            .unwrap();
        let failing = |_: &mut File, to: &mut File, _: u64| -> io::Result<()> {
            to.write_all(b"half")?;
            Err(io::Error::other("no space left on device"))
        };
        assert!(rotate_using(&log, 1024, KEEP, failing).is_err());
        assert!(!dot(&log, 1).exists(), "the half-written copy is removed");
        assert_eq!(
            std::fs::metadata(&log).unwrap().len(),
            4096,
            "not truncated"
        );
    }
}
