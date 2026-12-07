//! `state.json`: which services the daemon started, so a restarted daemon
//! can hold them again (spec §7.5).
//!
//! Per service key it stores the PID, the process start time and the log.
//! A process is re-adopted only when both the PID and the start time match:
//! PIDs get reused, and without the time check `stop` could kill a
//! stranger (v0.1). Writes are atomic (a temp file, then a rename), so a
//! crash in the middle never leaves half a file. A file that cannot be
//! read is moved aside to `state.json.bad` and the daemon starts empty
//! instead of refusing to start.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One service the daemon started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub pid: u32,
    /// The start mark discovery reports (`ProcessInfo::start_time`).
    pub start_time: u64,
    pub log: PathBuf,
    /// The port the service was started on (POR-36): a restarted daemon
    /// waits for it to be free on `stop` even when the registry has no
    /// valid version. Absent in files of earlier versions, where the
    /// registry's port is taken. A value that is not a port number from 1 to
    /// 65535 is read as absent: it costs the port, never the entry.
    #[serde(
        default,
        deserialize_with = "port_or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub port: Option<u16>,
    /// Windows: the name of the service's Job Object, reopened by a
    /// restarted daemon. Absent on unix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

/// `port` as a whole number from 1 to 65535; anything else is `None`.
fn port_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u16>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0))
}

/// Every saved service by key (`<project>/<service>`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub services: BTreeMap<String, Saved>,
}

/// Why the file was set aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub path: PathBuf,
    pub moved_to: Option<PathBuf>,
    pub reason: String,
}

impl State {
    /// Reads `path`. A missing file is an empty state. A file that is not
    /// a JSON object is moved to `<path>.bad` and reported in the second
    /// value; entries without a valid PID (above 1), start time and log are
    /// skipped.
    pub fn load(path: &Path) -> (State, Option<Broken>) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (State::default(), None),
            Err(e) => return (State::default(), Some(set_aside(path, e.to_string()))),
        };
        let root = match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(serde_json::Value::Object(root)) => root,
            Ok(other) => {
                let reason = format!("the root is {}, not an object", kind(&other));
                return (State::default(), Some(set_aside(path, reason)));
            }
            Err(e) => return (State::default(), Some(set_aside(path, e.to_string()))),
        };
        let services = root
            .into_iter()
            .filter_map(|(key, value)| {
                let saved: Saved = serde_json::from_value(value).ok()?;
                // PID 0 and 1 would make a group signal hit our own group or
                // init.
                (saved.pid > 1).then_some((key, saved))
            })
            .collect();
        (State { services }, None)
    }

    /// Writes `path` atomically: `<path>.tmp`, flushed, then renamed over.
    /// The folder itself is not flushed: after a power loss the rename may
    /// be lost and the previous `state.json` read, which at worst means a
    /// service started just before is not re-adopted.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = with_suffix(path, ".tmp");
        let text = serde_json::to_string_pretty(&self.services).map_err(io::Error::other)?;
        {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        rename_over(&tmp, path)
    }
}

/// Moves a broken file to `<path>.bad`. If even that fails, the next save
/// replaces the file anyway.
fn set_aside(path: &Path, reason: String) -> Broken {
    let bad = with_suffix(path, ".bad");
    let moved_to = std::fs::rename(path, &bad).ok().map(|()| bad);
    Broken {
        path: path.to_path_buf(),
        moved_to,
        reason,
    }
}

fn kind(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Renames `from` over `to`. On Windows a rename is refused while another
/// handle (a reader, an antivirus scan) has `to` open without delete
/// sharing; that passes in a moment, so it is tried a few times.
fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e)
                if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied && tries < 50 =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "porter state Анна-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> State {
        let mut s = State::default();
        s.services.insert(
            "shop/web".into(),
            Saved {
                pid: 4242,
                start_time: 1_700_000_000,
                log: PathBuf::from("/home/demo/.porter/logs/shop/web.log"),
                port: Some(7601),
                job: None,
            },
        );
        s.services.insert(
            "my project/api".into(),
            Saved {
                pid: 4343,
                start_time: 1_700_000_100,
                log: PathBuf::from("/home/demo/my project/Анна/api.log"),
                port: None,
                job: Some(r"Local\porter-4343-1700000100".into()),
            },
        );
        s
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = TempDir::new();
        let file = dir.0.join("nested").join("state.json");
        sample().save(&file).unwrap();
        assert_eq!(State::load(&file), (sample(), None));
    }

    #[test]
    fn missing_file_is_an_empty_state() {
        let dir = TempDir::new();
        assert_eq!(
            State::load(&dir.0.join("state.json")),
            (State::default(), None)
        );
    }

    #[test]
    fn state_corrupt_moved_aside_to_bad() {
        for body in ["{ not json", "[]", "42", "null", ""] {
            let dir = TempDir::new();
            let file = dir.0.join("state.json");
            std::fs::write(&file, body).unwrap();
            let (state, broken) = State::load(&file);
            assert_eq!(state, State::default(), "{body:?}");
            let broken = broken.expect("reported");
            let bad = dir.0.join("state.json.bad");
            assert_eq!(broken.moved_to.as_deref(), Some(bad.as_path()));
            assert_eq!(
                std::fs::read_to_string(&bad).unwrap(),
                body,
                "kept for a look"
            );
            assert!(!file.exists(), "moved, not copied");
            state.save(&file).unwrap();
            assert_eq!(
                State::load(&file),
                (State::default(), None),
                "the next write is clean"
            );
        }
    }

    #[test]
    fn entries_without_valid_fields_are_skipped() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        std::fs::write(
            &file,
            r#"{
              "demo/a": {"start_time": 1, "log": "/x"},
              "demo/b": {"pid": "42", "start_time": 1, "log": "/x"},
              "demo/c": {"pid": 1, "start_time": 1, "log": "/x"},
              "demo/d": {"pid": 0, "start_time": 1, "log": "/x"},
              "demo/e": 7,
              "demo/f": {"pid": 4242, "log": "/x"},
              "demo/ok": {"pid": 4242, "start_time": 1700000000, "log": "/x"}
            }"#,
        )
        .unwrap();
        let (state, broken) = State::load(&file);
        assert_eq!(broken, None, "the file itself is fine");
        assert_eq!(state.services.keys().collect::<Vec<_>>(), vec!["demo/ok"]);
        assert_eq!(
            state.services["demo/ok"].port, None,
            "a file of an earlier version has no port"
        );
    }

    /// A file written by a later version, with a key this one does not know,
    /// still loads: the state is never set aside for it (POR-36 review).
    #[test]
    fn an_unknown_key_in_an_entry_is_ignored() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        std::fs::write(
            &file,
            r#"{"demo/web": {"pid": 4242, "start_time": 1, "log": "/x", "port": 7722, "future": 1}}"#,
        )
        .unwrap();
        let (state, broken) = State::load(&file);
        assert_eq!(broken, None);
        assert_eq!(state.services["demo/web"].port, Some(7722));
    }

    /// A port that is not a port number loses only the port: the entry and
    /// its service are kept, and the registry's port is taken instead.
    #[test]
    fn a_bad_port_loses_only_the_port() {
        for port in [r#""7722""#, "70000", "-1", "0", "7722.5", "null", "[7722]"] {
            let dir = TempDir::new();
            let file = dir.0.join("state.json");
            std::fs::write(
                &file,
                format!(r#"{{"demo/web": {{"pid": 4242, "start_time": 1, "log": "/x", "port": {port}}}}}"#),
            )
            .unwrap();
            let (state, broken) = State::load(&file);
            assert_eq!(broken, None, "{port}");
            let entry = state.services.get("demo/web");
            assert!(entry.is_some(), "the entry is kept with port {port}");
            assert_eq!(entry.unwrap().port, None, "{port}");
        }
    }

    #[test]
    fn state_write_atomic() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        sample().save(&file).unwrap();
        // A reader racing the writer never sees half a file.
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let (file, stop) = (file.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut torn = 0;
                while !stop.load(Ordering::SeqCst) {
                    if let Ok(text) = std::fs::read_to_string(&file) {
                        if serde_json::from_str::<serde_json::Value>(&text).is_err() {
                            torn += 1;
                        }
                    }
                }
                torn
            })
        };
        let mut big = sample();
        for i in 0..200u32 {
            big.services.insert(
                format!("demo/s{i}"),
                Saved {
                    pid: 10_000 + i,
                    start_time: 1_700_000_000,
                    log: PathBuf::from(format!("/home/demo/logs/s{i}.log")),
                    port: None,
                    job: None,
                },
            );
            big.save(&file).unwrap();
        }
        stop.store(true, Ordering::SeqCst);
        assert_eq!(reader.join().unwrap(), 0, "no torn read");
        assert!(!dir.0.join("state.json.tmp").exists(), "no temp file left");
        // A temp file left by a crash does not get in the way.
        std::fs::write(dir.0.join("state.json.tmp"), "{ half").unwrap();
        assert_eq!(State::load(&file).0.services.len(), big.services.len());
        sample().save(&file).unwrap();
        assert_eq!(State::load(&file).0, sample());
    }
}
