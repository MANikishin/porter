//! The daemon's own messages: to stderr, and timestamped to `daemon.log`
//! once `porter daemon run` has named it (`to_file`). Under a service
//! manager nobody reads stderr, so everything the daemon says goes through
//! [`line`]; `tests/daemon_sources.rs` checks that no `eprintln!` bypasses
//! it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::logs;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Names the log file; the first call wins.
pub fn to_file(path: PathBuf) {
    let _ = FILE.set(path);
}

/// One message, to stderr and to `daemon.log`.
pub fn line(text: &str) {
    eprintln!("{text}");
    if let Some(file) = FILE.get() {
        append(file, text);
    }
}

/// Appends `2026-11-30T12:00:00Z <text>` to `file` (one line per line of
/// `text`), rotating it first like a service log (5 MB × 3, T10), in one
/// write: a line written in pieces could be cut in half by a kill. A log
/// that cannot be written is skipped.
pub fn append(file: &Path, text: &str) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = logs::rotate_if_needed(file);
    let stamp = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ");
    let mut lines = String::new();
    for line in text.lines() {
        lines.push_str(&format!("{stamp} {line}\n"));
    }
    if let Ok(mut f) = logs::open_for_child(file) {
        let _ = f.write_all(lines.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_stamps_every_line_in_one_write() {
        let dir = std::env::temp_dir().join(format!("porter log Анна-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("daemon.log");
        append(&file, "first\nsecond");
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        for (line, word) in lines.iter().zip(["first", "second"]) {
            let (stamp, rest) = line.split_once(' ').unwrap();
            assert_eq!(rest, word);
            assert!(stamp.len() == 20 && stamp.ends_with('Z'), "{line}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
