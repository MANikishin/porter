//! Guards over the daemon's source (plan T12 review): every process the
//! daemon starts for itself goes through `daemon::spawn` (no console window
//! on Windows), and every message goes through `daemon::log` (stderr and
//! `daemon.log`, since a service manager reads neither stdout nor stderr).

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Each file's text before its unit tests, with its path from `src/daemon`.
fn daemon_code() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/daemon");
    let mut files = Vec::new();
    sources(&root, &mut files);
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            let code = match text.find("#[cfg(test)]\nmod tests") {
                Some(at) => text[..at].to_string(),
                None => text,
            };
            let name = path
                .strip_prefix(&root)
                .unwrap()
                .display()
                .to_string()
                .replace('\\', "/");
            (name, code)
        })
        .collect()
}

fn offenders(needle: &str, allowed: &[&str]) -> Vec<String> {
    daemon_code()
        .into_iter()
        .filter(|(name, _)| !allowed.contains(&name.as_str()))
        .flat_map(|(name, code)| {
            code.lines()
                .enumerate()
                .filter(|(_, l)| l.contains(needle) && !l.trim_start().starts_with("//"))
                .map(|(i, l)| format!("{name}:{}: {}", i + 1, l.trim()))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn every_daemon_spawn_goes_through_the_quiet_helper() {
    // `supervisor.rs` starts services, with flags of their own
    // (`supervisor::windows::prepare`: a windowless console each).
    let found = offenders("Command::new(", &["spawn.rs", "supervisor.rs"]);
    assert!(found.is_empty(), "use daemon::spawn: {found:#?}");
}

#[test]
fn every_daemon_message_goes_through_the_log() {
    let found = offenders("eprintln!", &["log.rs"]);
    assert!(found.is_empty(), "use daemon::log::line: {found:#?}");
}
