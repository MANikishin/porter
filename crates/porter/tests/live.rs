//! The live commands of plan T12 — `status`, `start`, `stop`, `logs [-n]
//! [-f]` and `ui` — run as the `porter` binary against `porter daemon run`
//! on port 7725, with a service that is this test binary in a helper role on
//! 7722. Without a daemon they exit 3 and do nothing else (spec §4, "one
//! path per action"). Ports 7722–7725, one test at a time; run under the
//! machine-wide port lock.
//!
//! Its own runner (`harness = false`): a helper must not print the standard
//! harness's lines into its service log.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use porter::net::is_listening;

const HELPER_ENV: &str = "PORTER_T12_HELPER";
const TEST_PORTS: [u16; 4] = [7722, 7723, 7724, 7725];
const DAEMON_PORT: u16 = 7725;
const NOT_RUNNING: &str = "daemon is not running — run `porter daemon install`";

fn until(mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    cond()
}

/// A folder with a space and Cyrillic in its name, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "porter live Анна-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("demo project")).unwrap();
        Dir(porter::paths::canonical(&dir))
    }

    fn home(&self) -> PathBuf {
        self.0.join("porter home")
    }

    /// A made-up registry: project `demo`, service `web` on 7722 that is
    /// this binary in the `listen` role.
    fn write_registry(&self) {
        let exe = std::env::current_exe().unwrap().display().to_string();
        let project = self.0.join("demo project").display().to_string();
        let text = format!(
            "version: 2\nallocation: {{ block_size: 10, first_block: 7720 }}\nprojects:\n  - id: demo\n    title: Demo\n    path: {project:?}\n    blocks: [7720]\n    services:\n      - {{ port: 7722, id: web, kind: process, cmd: [{exe:?}], env: {{ {HELPER_ENV}: \"listen:7722\" }} }}\n"
        );
        std::fs::create_dir_all(self.home()).unwrap();
        std::fs::write(self.home().join("registry.yaml"), text).unwrap();
    }

    /// Every file under the home folder with its content: "nothing done"
    /// means this does not change.
    fn snapshot(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for e in entries.flatten() {
                let path = e.path();
                if path.is_dir() {
                    out.push((path.clone(), Vec::new()));
                    walk(&path, out);
                } else {
                    out.push((path.clone(), std::fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.home(), &mut out);
        out.sort();
        out
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `porter <args>` with the test's home and port; `path` replaces `PATH`
/// when given (a folder with no browser opener in it).
fn porter(dir: &Dir, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_porter"));
    c.args(args)
        .env("PORTER_HOME", dir.home())
        .env("PORTER_PORT", DAEMON_PORT.to_string())
        .env_remove("PORTER_REGISTRY")
        .env("DOCKER_HOST", "tcp://127.0.0.1:1")
        // A home of its own: `status` looks for a daemon left under an old
        // label in the user's LaunchAgents or systemd folder, and a real
        // machine may have one.
        .env("HOME", dir.0.join("user home"))
        .env("XDG_CONFIG_HOME", dir.0.join("user home").join(".config"));
    c
}

fn run(dir: &Dir, args: &[&str]) -> Output {
    porter(dir, args).stdin(Stdio::null()).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A running `porter daemon run`; stops its service and itself on drop,
/// also when an assertion fails.
struct Daemon<'a> {
    dir: &'a Dir,
    child: Child,
}

impl<'a> Daemon<'a> {
    fn start(dir: &'a Dir) -> Daemon<'a> {
        let child = porter(dir, &["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Daemon { dir, child };
        assert!(
            until(|| run(dir, &["status", "--json"]).status.code() == Some(0)),
            "the daemon answers"
        );
        daemon
    }
}

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        let _ = run(self.dir, &["stop", "demo/web"]);
        #[cfg(unix)]
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.child.id() as i32, libc::SIGTERM);
        }
        #[cfg(not(unix))]
        let _ = self.child.kill();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_ports() {
    assert!(
        until(|| TEST_PORTS.iter().all(|p| !is_listening(*p))),
        "the test ports are free before the test"
    );
}

// --- Tests --------------------------------------------------------------------

fn live_commands_exit_3_without_daemon_and_do_nothing() {
    free_ports();
    let dir = Dir::new();
    dir.write_registry();
    let before = dir.snapshot();
    // No browser opener on the PATH: `ui` must not get as far as one.
    let empty = dir.0.join("empty path");
    std::fs::create_dir_all(&empty).unwrap();
    for args in [
        &["status"][..],
        &["status", "--json"],
        &["start", "demo/web"],
        &["stop", "demo/web"],
        &["logs", "demo/web"],
        &["logs", "demo/web", "-n", "5"],
        &["logs", "demo/web", "-f"],
        &["ui"],
    ] {
        let started = Instant::now();
        let out = porter(&dir, args)
            .env("PATH", &empty)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3), "{args:?}: {out:?}");
        assert_eq!(text(&out.stderr).trim(), NOT_RUNNING, "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {}", text(&out.stdout));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{args:?} gave up at once: {:?}",
            started.elapsed()
        );
    }
    assert!(!is_listening(7722), "nothing was started");
    assert_eq!(dir.snapshot(), before, "nothing was written");
}

fn status_start_logs_stop_through_the_daemon() {
    free_ports();
    let dir = Dir::new();
    dir.write_registry();
    let _daemon = Daemon::start(&dir);

    let out = run(&dir, &["status"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let table = text(&out.stdout);
    let line = table
        .lines()
        .find(|l| l.contains("demo/web"))
        .expect("a row");
    assert!(line.contains("7722") && line.contains("stopped"), "{table}");

    let out = run(&dir, &["status", "--json"]);
    let snapshot: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(snapshot["services"][0]["key"], "demo/web");

    let out = run(&dir, &["start", "demo/web"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(text(&out.stdout).contains("demo/web"), "{out:?}");
    assert!(until(|| is_listening(7722)), "started");
    assert!(until(|| text(&run(&dir, &["status"]).stdout)
        .lines()
        .any(|l| l.contains("demo/web") && l.contains("running"))));

    // The helper prints a line every 100 ms.
    assert!(until(|| text(
        &run(&dir, &["logs", "demo/web", "-n", "3"]).stdout
    )
    .lines()
    .filter(|l| l.starts_with("tick "))
    .count()
        == 3));
    let out = run(&dir, &["logs", "demo/web", "--json", "-n", "2"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["lines"].as_array().unwrap().len(), 2, "{json}");

    let out = run(&dir, &["start", "demo/nope"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        text(&out.stderr).contains("no service demo/nope"),
        "{out:?}"
    );
    let out = run(&dir, &["start", "demo/web", "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false, "already running: {json}");
    assert_eq!(out.status.code(), Some(1));

    // An unknown key: refused at once, not an empty stream that never ends.
    for args in [&["logs", "demo/nope"][..], &["logs", "demo/nope", "-f"]] {
        let started = Instant::now();
        let out = run(&dir, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(
            text(&out.stderr).contains("no service demo/nope"),
            "{out:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    let out = run(&dir, &["stop", "demo/web"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(!is_listening(7722), "stop means the port is free");
}

fn logs_follow_streams_new_lines() {
    free_ports();
    let dir = Dir::new();
    dir.write_registry();
    let _daemon = Daemon::start(&dir);
    assert_eq!(run(&dir, &["start", "demo/web"]).status.code(), Some(0));
    assert!(until(|| is_listening(7722)));
    // A backlog of at least 6 lines, of which `-n 1` shows only the last.
    assert!(until(|| text(&run(&dir, &["logs", "demo/web"]).stdout)
        .lines()
        .filter(|l| l.starts_with("tick "))
        .count()
        >= 6));
    let mut follower = porter(&dir, &["logs", "demo/web", "-f", "-n", "1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let stdout = follower.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    while seen.len() < 5 && Instant::now() < deadline {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
            seen.push(line);
        }
    }
    let _ = follower.kill();
    let _ = follower.wait();
    assert!(seen.len() >= 5, "a backlog line, then new ones: {seen:?}");
    let ticks: Vec<u64> = seen
        .iter()
        .filter_map(|l| l.strip_prefix("tick ")?.parse().ok())
        .collect();
    assert_eq!(
        ticks.len(),
        seen.len(),
        "only the service's lines: {seen:?}"
    );
    assert!(
        ticks.windows(2).all(|w| w[1] == w[0] + 1),
        "in order, none twice, none lost: {ticks:?}"
    );
    assert!(
        ticks[0] >= 5,
        "-n 1: the backlog is cut to its last line: {ticks:?}"
    );
}

/// The browser opener `porter ui` runs, per platform; the command is built
/// and checked, never run.
fn ui_opens_the_daemon_address() {
    let url = "http://127.0.0.1:7725";
    let (program, args) = porter::cli::remote::opener("macos", url);
    assert_eq!(
        (program.as_str(), args.as_slice()),
        ("open", &[url.to_string()][..])
    );
    let (program, args) = porter::cli::remote::opener("linux", url);
    assert_eq!(
        (program.as_str(), args.as_slice()),
        ("xdg-open", &[url.to_string()][..])
    );
    let (program, args) = porter::cli::remote::opener("windows", url);
    assert_eq!(program, "cmd");
    // `start`'s first quoted argument is a window title: an empty one keeps
    // the URL from being read as the title.
    assert_eq!(args, ["/C", "start", "", url]);
}

/// With the daemon up, `porter ui` runs the opener with the daemon's
/// address: here a fake `open`/`xdg-open` on the PATH that records it.
#[cfg(unix)]
fn ui_runs_the_opener_with_the_address() {
    free_ports();
    let dir = Dir::new();
    dir.write_registry();
    let _daemon = Daemon::start(&dir);
    let bin = dir.0.join("fake bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = dir.0.join("opened.txt");
    for name in ["open", "xdg-open"] {
        let script = bin.join(name);
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > {:?}\n",
                record.display().to_string()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = porter(&dir, &["ui"]).env("PATH", &bin).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(until(|| record.exists()));
    let opened = std::fs::read_to_string(&record).unwrap();
    assert_eq!(opened.trim(), format!("http://127.0.0.1:{DAEMON_PORT}"));
}

// --- Runner and helper ----------------------------------------------------------

/// The helper role: listens on the port (accepting and dropping every
/// connection, so probes never fill its queue) and prints `tick N` every
/// 100 ms. Ends by itself after 60 s.
fn helper(role: &str) {
    let port: u16 = role.strip_prefix("listen:").unwrap().parse().unwrap();
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    let accepting = server.try_clone().unwrap();
    std::thread::spawn(move || {
        for connection in accepting.incoming() {
            drop(connection);
        }
    });
    let mut out = std::io::stdout();
    for n in 0..600u64 {
        let _ = writeln!(out, "tick {n}");
        let _ = out.flush();
        std::thread::sleep(Duration::from_millis(100));
    }
}

type TestFn = fn();

fn main() {
    if let Ok(role) = std::env::var(HELPER_ENV) {
        helper(&role);
        return;
    }
    let tests: Vec<(&str, TestFn)> = vec![
        (
            "live_commands_exit_3_without_daemon_and_do_nothing",
            live_commands_exit_3_without_daemon_and_do_nothing,
        ),
        (
            "status_start_logs_stop_through_the_daemon",
            status_start_logs_stop_through_the_daemon,
        ),
        (
            "logs_follow_streams_new_lines",
            logs_follow_streams_new_lines,
        ),
        ("ui_opens_the_daemon_address", ui_opens_the_daemon_address),
        #[cfg(unix)]
        (
            "ui_runs_the_opener_with_the_address",
            ui_runs_the_opener_with_the_address,
        ),
    ];
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut filters, mut skips, mut list) = (Vec::new(), Vec::new(), false);
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        match arg.as_str() {
            "--list" => list = true,
            "--skip" => skips.extend(words.next().cloned()),
            flag if flag.starts_with('-') => {}
            word => filters.push(word.to_string()),
        }
    }
    let selected: Vec<_> = tests
        .into_iter()
        .filter(|(n, _)| filters.is_empty() || filters.iter().any(|f| n.contains(f.as_str())))
        .filter(|(n, _)| !skips.iter().any(|s| n.contains(s.as_str())))
        .collect();
    if list {
        for (name, _) in &selected {
            println!("{name}: test");
        }
        return;
    }
    println!("\nrunning {} tests", selected.len());
    let mut failed = Vec::new();
    for (name, test) in &selected {
        let started = Instant::now();
        let ok = std::panic::catch_unwind(test).is_ok();
        let took = started.elapsed().as_secs_f32();
        println!(
            "test {name} ... {} ({took:.1} s)",
            if ok { "ok" } else { "FAILED" }
        );
        if !ok {
            failed.push(*name);
        }
    }
    let result = if failed.is_empty() { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {result}. {} passed; {} failed",
        selected.len() - failed.len(),
        failed.len()
    );
    if !failed.is_empty() {
        println!("failures:\n    {}", failed.join("\n    "));
        std::process::exit(101);
    }
}
