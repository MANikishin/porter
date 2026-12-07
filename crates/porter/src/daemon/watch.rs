//! The registry as the daemon sees it: reloaded when the file changes, and
//! the last valid version kept when it does not parse (v0.1, spec §11.1:
//! "the daemon works from the last valid registry").

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::logs::{file_id, FileId};
use super::snapshot::{Issue, RegistryState};
use crate::registry::check::{check_with, Finding};
use crate::registry::model::Registry;
use crate::registry::parse::parse_all;
use crate::strings::cli;

/// Watches one registry file. [`RegistryWatch::poll`] runs on every tick: a
/// `stat`, and a read only when the size or modification time moved.
pub struct RegistryWatch {
    path: PathBuf,
    home: Option<PathBuf>,
    stamp: Option<Stamp>,
    registry: Option<Registry>,
    state: RegistryState,
}

impl RegistryWatch {
    pub fn new(path: PathBuf, home: Option<PathBuf>) -> RegistryWatch {
        let state = RegistryState {
            ok: false,
            file: path.display().to_string(),
            errors: Vec::new(),
        };
        RegistryWatch {
            path,
            home,
            stamp: None,
            registry: None,
            state,
        }
    }

    /// Reads the file again if it changed; returns whether it did.
    pub fn poll(&mut self) -> bool {
        let stamp = Stamp::of(&self.path);
        let first = self.state.errors.is_empty() && !self.state.ok && self.registry.is_none();
        if !first && stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        let file = self.path.display().to_string();
        match std::fs::read_to_string(&self.path) {
            Ok(text) => self.load(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let message = format!("{} ({})", cli::NO_REGISTRY, cli::looked_for(&file));
                self.fail(error("no-file", message, None));
            }
            // A folder where the file was, no permission, …: like an invalid
            // edit, the daemon goes on with the last valid registry.
            Err(e) => self.fail(error("read-failed", format!("{file}: {e}"), None)),
        }
        true
    }

    fn fail(&mut self, issue: Issue) {
        self.state.ok = false;
        self.state.errors = vec![issue];
    }

    /// A registry that parses replaces the last one, and its rule findings
    /// are reported (v0.1); one that does not parse leaves the last one.
    fn load(&mut self, text: &str) {
        match parse_all(text) {
            Ok((registry, index)) => {
                let report = check_with(&registry, &|p| p.exists(), self.home.as_deref());
                let issue = |level: &str, f: &Finding| Issue {
                    level: level.into(),
                    code: f.rule.into(),
                    message: f.message.clone(),
                    path: Issue::path_from_pointer(&f.path),
                    line: Some(index.line(&f.path)),
                };
                let mut issues: Vec<Issue> =
                    report.errors.iter().map(|f| issue("error", f)).collect();
                issues.extend(report.warnings.iter().map(|f| issue("warning", f)));
                self.state.ok = report.errors.is_empty();
                self.state.errors = issues;
                self.registry = Some(registry);
            }
            Err(errors) => {
                self.state.ok = false;
                self.state.errors = errors
                    .into_iter()
                    .map(|e| error(cli::SCHEMA_RULE, e.message, Some(e.line)))
                    .collect();
            }
        }
    }

    /// The last registry that parsed, if any.
    pub fn registry(&self) -> Option<&Registry> {
        self.registry.as_ref()
    }

    /// Whether the file is valid right now, with its errors and warnings.
    pub fn state(&self) -> &RegistryState {
        &self.state
    }
}

/// What tells the watch that the file changed. Size and modification time
/// alone miss an editor that saves through a temp file and a rename within
/// one clock tick, so the file's identity (T10's `file_id()`: the inode, or
/// the file ID on Windows) and, on unix, its change time are part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    changed: Option<(i64, i64)>,
    id: Option<FileId>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            Some((meta.ctime(), meta.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let changed = None;
        Some(Stamp {
            len: meta.len(),
            modified: meta.modified().ok(),
            changed,
            id: file_id(path, &meta),
        })
    }
}

/// An error of the registry file as a snapshot issue.
fn error(code: &str, message: String, line: Option<usize>) -> Issue {
    Issue {
        level: "error".into(),
        code: code.into(),
        message,
        path: Vec::new(),
        line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const VALID: &str = r#"version: 2
allocation: { block_size: 10, first_block: 41000 }
projects:
  - id: demo
    title: Demo
    blocks: [41000]
    services:
      - { port: 41000, id: web, kind: process, cmd: [node, server.js] }
      - { port: 41001, id: api, kind: process, cmd: [node, api.js] }
"#;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Dir {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "porter watch Анна-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn services(w: &RegistryWatch) -> usize {
        w.registry()
            .map_or(0, |r| r.projects.iter().map(|p| p.services.len()).sum())
    }

    /// Writes `text` in place. The tests' edits change the file's length,
    /// so the stamp moves even when the clock does not.
    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn a_valid_registry_is_loaded() {
        let dir = Dir::new();
        let file = dir.0.join("registry.yaml");
        write(&file, VALID);
        let mut w = RegistryWatch::new(file.clone(), None);
        assert!(w.poll(), "the first poll reads it");
        assert!(w.state().ok);
        assert!(w.state().errors.is_empty());
        assert_eq!(w.state().file, file.display().to_string());
        assert_eq!(services(&w), 2);
        assert!(!w.poll(), "unchanged: nothing read");
    }

    #[test]
    fn invalid_edit_keeps_last_valid_and_reports_line() {
        let dir = Dir::new();
        let file = dir.0.join("registry.yaml");
        write(&file, VALID);
        let mut w = RegistryWatch::new(file.clone(), None);
        w.poll();
        // A hand edit breaks the YAML on line 4.
        write(
            &file,
            "version: 2\nprojects:\n  - id: demo\n    title: [unclosed\n",
        );
        assert!(w.poll());
        assert!(!w.state().ok);
        assert_eq!(services(&w), 2, "the last valid registry stays");
        let issue = &w.state().errors[0];
        assert_eq!(issue.level, "error");
        assert!(issue.line.is_some_and(|l| l >= 4), "{issue:?}");
        // Fixed again: back to normal.
        write(&file, &VALID.replace("api.js", "api2.js"));
        assert!(w.poll());
        assert!(w.state().ok);
    }

    #[test]
    fn a_replaced_file_of_the_same_size_and_time_is_read_again() {
        let dir = Dir::new();
        let file = dir.0.join("registry.yaml");
        write(&file, VALID);
        let mut w = RegistryWatch::new(file.clone(), None);
        w.poll();
        let mtime = std::fs::metadata(&file).unwrap().modified().unwrap();
        // An editor that saves through a temp file and a rename, with the
        // same length and modification time: only the file itself changed.
        let edited = VALID.replace("api.js", "api.ts");
        assert_eq!(edited.len(), VALID.len());
        let temp = dir.0.join("registry.yaml.tmp");
        write(&temp, &edited);
        std::fs::File::options()
            .write(true)
            .open(&temp)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        std::fs::rename(&temp, &file).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), mtime);
        assert!(w.poll(), "the new file is read");
        let cmd = &w.registry().unwrap().projects[0].services[1];
        assert!(format!("{cmd:?}").contains("api.ts"), "{cmd:?}");
    }

    #[test]
    fn a_rule_error_is_reported_with_its_line() {
        let dir = Dir::new();
        let file = dir.0.join("registry.yaml");
        // Port 41000 booked twice.
        write(&file, &VALID.replace("port: 41001", "port: 41000"));
        let mut w = RegistryWatch::new(file, None);
        w.poll();
        assert!(!w.state().ok);
        let issue = &w.state().errors[0];
        assert_eq!(issue.level, "error");
        assert!(issue.line.is_some(), "{issue:?}");
        assert!(!issue.path.is_empty(), "a path into the file: {issue:?}");
    }

    #[test]
    fn without_a_registry_the_state_says_how_to_make_one() {
        let dir = Dir::new();
        let mut w = RegistryWatch::new(dir.0.join("registry.yaml"), None);
        w.poll();
        assert!(!w.state().ok);
        assert!(w.registry().is_none());
        let issue = &w.state().errors[0];
        assert_eq!(issue.code, "no-file");
        assert!(issue.message.contains("porter adopt"), "{issue:?}");
        // It appears later: loaded.
        write(&dir.0.join("registry.yaml"), VALID);
        assert!(w.poll());
        assert!(w.state().ok);
    }

    #[test]
    fn an_unreadable_registry_is_reported_and_the_last_valid_kept() {
        let dir = Dir::new();
        let file = dir.0.join("registry.yaml");
        write(&file, VALID);
        let mut w = RegistryWatch::new(file.clone(), None);
        w.poll();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap(); // a folder where the file was
        w.poll();
        assert!(!w.state().ok);
        assert_eq!(w.state().errors[0].code, "read-failed");
        assert_eq!(services(&w), 2);
    }
}
