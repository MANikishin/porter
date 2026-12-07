//! Shared by the live discovery tests: helper child processes (the test
//! binary started again in a helper role), cleanup and polling.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpListener};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use porter::daemon::discovery::{Discovery, Listener, ProcessTable};

pub const HELPER_ENV: &str = "PORTER_T6_HELPER";

/// Refreshes until `found` holds or 10 s pass.
pub fn refresh_until(
    d: &mut Discovery,
    found: impl Fn(&[Listener], &ProcessTable) -> bool,
) -> (Vec<Listener>, ProcessTable) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (listeners, table) = d.refresh();
        if found(&listeners, &table) || Instant::now() > deadline {
            return (listeners, table);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The PIDs listening on `port`.
pub fn owners_of(listeners: &[Listener], port: u16) -> Vec<u32> {
    listeners
        .iter()
        .filter(|l| l.port == port)
        .map(|l| l.pid)
        .collect()
}

/// Kills helper processes when a test ends, even on a failed assert.
pub struct Helpers(pub Vec<Child>, pub Vec<u32>);

impl Drop for Helpers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
        for &pid in &self.1 {
            kill(pid);
        }
    }
}

pub fn kill(pid: u32) {
    #[cfg(unix)]
    // SAFETY: kill only sends a signal.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
}

/// Starts this test binary as a helper (its `helper` test calls
/// [`run_helper`]); returns it and the first line it prints from `pid=` on.
pub fn spawn_helper(role: &str) -> (Child, String) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "helper",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER_ENV, role)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start helper");
    let mut out = BufReader::new(child.stdout.take().unwrap());
    // The harness prints its own text, even on the same line ("test helper
    // ... pid=42"); the helper's part starts at "pid=".
    let mut line = String::new();
    while out.read_line(&mut line).unwrap() > 0 {
        if let Some(at) = line.find("pid=") {
            return (child, line[at..].trim().to_string());
        }
        line.clear();
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("helper {role} printed no pid");
}

/// The role a helper process plays, set by `PORTER_T6_HELPER`:
/// - `listen:<port>` listens on 127.0.0.1:<port> and prints its PID;
/// - `fork:<port>` (unix) listens, forks, prints `pid=<self> child=<child>`
///   and exits when stdin closes; the child keeps the socket;
/// - `wrapper` starts a `leaf` and prints the leaf's PID;
/// - `leaf` prints its PID.
///
/// Every role ends by itself after 30 s at most.
pub fn run_helper() {
    let Ok(role) = std::env::var(HELPER_ENV) else {
        return;
    };
    let linger = Duration::from_secs(30);
    let port = |p: &str| p.parse::<u16>().unwrap();
    if let Some(p) = role.strip_prefix("listen:") {
        let _server = TcpListener::bind((Ipv4Addr::LOCALHOST, port(p))).unwrap();
        println!("pid={}", std::process::id());
        std::thread::sleep(linger);
    } else if let Some(p) = role.strip_prefix("fork:") {
        #[cfg(unix)]
        {
            let _server = TcpListener::bind((Ipv4Addr::LOCALHOST, port(p))).unwrap();
            // SAFETY: the child only sleeps and exits; it takes no locks.
            let child = unsafe { libc::fork() };
            if child == 0 {
                unsafe {
                    libc::sleep(30);
                    libc::_exit(0);
                }
            }
            println!("pid={} child={child}", std::process::id());
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
        }
        #[cfg(not(unix))]
        let _ = p;
    } else if role == "wrapper" {
        let (mut leaf, line) = spawn_helper("leaf");
        println!("{line}");
        std::thread::sleep(linger);
        let _ = leaf.kill();
        let _ = leaf.wait();
    } else {
        println!("pid={}", std::process::id());
        std::thread::sleep(linger);
    }
}
