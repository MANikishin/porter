//! The idle budget of the whole daemon (spec §7.9, plan T14): `porter daemon
//! run` from a release build, 30 made-up services, Docker running, the UI
//! closed, 5 minutes. Measures the daemon process from outside — its CPU %
//! of one core (average over the run and the busiest 10 s window) and its
//! resident memory (average and peak of 2 s samples) — prints one `MEASURED`
//! line and fails when the budget is exceeded:
//!
//! ```text
//! PORTER_MEASURE=idle lockf -k ~/.cache/porter-test-ports.lock \
//!     cargo test --release -p porter --test idle_budget
//! ```
//!
//! Without `PORTER_MEASURE=idle` it prints a `SKIPPED` line and passes, so a
//! regular `cargo test` stays fast. `PORTER_MEASURE_SECS` sets the length
//! (default 300). `PORTER_MEASURE_LOAD=<n>` runs `n` load workers next to the
//! daemon, each spawning short shell loops back to back: CPU load plus
//! process churn, the part of a parallel build that costs discovery work.
//! Without Docker reachable it is a `SKIPPED` too: the budget is defined with
//! Docker running. Unix only (macOS and Linux are the budget's platforms).
//!
//! The services, in three made-up projects: 3 running (two processes that
//! are this test binary in a helper role, on 7722 and 7723, and one busybox
//! container publishing 7724), 13 stopped processes, 4 docker services whose
//! containers do not exist, 10 reserved ports. The daemon listens on 7725.
//! The test takes no lock itself: run it under the machine-wide port lock as
//! above (`flock` on Linux), so the lock is held for the whole run and other
//! test runs neither disturb the measurement nor find 7722–7725 taken.
//!
//! The 27 services that are not running need ports of their own, more than
//! the test ports hold. They are made up in 29100–29139: below every OS's
//! ephemeral range (Linux 32768+, macOS and Windows 49152+), so no program
//! gets one by binding port 0. Nothing binds them; on macOS the daemon only
//! connects to them (its probe of ports with no visible owner). They must be
//! closed for those services to read as stopped, so the test checks that
//! before it starts and fails naming any that answers.
//!
//! Its own runner (`harness = false`): a helper must not print the standard
//! harness's lines into its service log.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use porter::net::is_listening;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const HELPER_ENV: &str = "PORTER_T14_HELPER";
const TEST_PORTS: [u16; 4] = [7722, 7723, 7724, 7725];
const DAEMON_PORT: u16 = 7725;
const BUDGET_CPU_PERCENT: f64 = 0.5;
const BUDGET_RSS_MB: f64 = 30.0;
const SAMPLE_EVERY: Duration = Duration::from_secs(2);
const PEAK_WINDOW_SAMPLES: usize = 5;
const WARM_UP: Duration = Duration::from_secs(10);
const IMAGE: &str = "busybox:1.36";

fn until(secs: u64, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    cond()
}

fn skip(reason: &str) {
    // Written to stderr directly, never captured: a skip must show in CI.
    let _ = writeln!(std::io::stderr(), "SKIPPED idle_budget: {reason}");
}

/// A temp folder for `PORTER_HOME` and the projects, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let dir = std::env::temp_dir().join(format!("porter idle budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(porter::paths::canonical(&dir))
    }

    fn home(&self) -> PathBuf {
        self.0.join("porter home")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The made-up registry: 30 services in three projects (see the module doc).
fn registry(dir: &Dir, container: &str) -> String {
    let exe = std::env::current_exe().unwrap().display().to_string();
    // Started or not, a process service is this binary in the helper role.
    let process = |id: &str, port: u16| {
        format!("{{ port: {port}, id: {id}, kind: process, cmd: [{exe:?}], env: {{ {HELPER_ENV}: \"listen:{port}\" }} }}")
    };
    let docker = |id: &str, port: u16, name: &str| {
        format!("{{ port: {port}, id: {id}, kind: docker, container: {name:?} }}")
    };
    let reserved = |id: &str, port: u16| format!("{{ port: {port}, id: {id}, kind: reserved }}");

    let alpha = vec![
        process("web", 7722),
        process("api", 7723),
        docker("db", 7724, container),
    ];
    let mut beta = Vec::new();
    for (i, port) in (29100..29110).enumerate() {
        beta.push(process(&format!("app{i}"), port));
    }
    for (i, port) in (29110..29112).enumerate() {
        beta.push(docker(
            &format!("store{i}"),
            port,
            &format!("porter-t14-absent-{i}"),
        ));
    }
    for (i, port) in (29112..29115).enumerate() {
        beta.push(reserved(&format!("tunnel{i}"), port));
    }
    let mut gamma = Vec::new();
    for (i, port) in (29120..29123).enumerate() {
        gamma.push(process(&format!("job{i}"), port));
    }
    for (i, port) in (29123..29125).enumerate() {
        gamma.push(docker(
            &format!("cache{i}"),
            port,
            &format!("porter-t14-absent-{}", i + 2),
        ));
    }
    for (i, port) in (29125..29130).enumerate() {
        gamma.push(reserved(&format!("spare{i}"), port));
    }
    for (i, port) in (29130..29132).enumerate() {
        gamma.push(reserved(&format!("demo{i}"), port));
    }

    let mut text =
        String::from("version: 2\nallocation: { block_size: 10, first_block: 7720 }\nprojects:\n");
    for (id, blocks, services) in [
        ("alpha", "[7720]", &alpha),
        ("beta", "[29100, 29110]", &beta),
        ("gamma", "[29120, 29130]", &gamma),
    ] {
        let path = dir.0.join(format!("{id} project"));
        std::fs::create_dir_all(&path).unwrap();
        text.push_str(&format!(
            "  - id: {id}\n    title: {id}\n    path: {:?}\n    blocks: {blocks}\n    services:\n",
            path.display().to_string()
        ));
        for s in services.iter() {
            text.push_str(&format!("      - {s}\n"));
        }
    }
    let count = alpha.len() + beta.len() + gamma.len();
    assert_eq!(count, 30, "the registry has 30 services");
    text
}

fn porter(dir: &Dir, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_porter"));
    c.args(args)
        .env("PORTER_HOME", dir.home())
        .env("PORTER_PORT", DAEMON_PORT.to_string())
        .env_remove("PORTER_REGISTRY");
    c
}

fn run(dir: &Dir, args: &[&str]) -> Output {
    porter(dir, args).stdin(Stdio::null()).output().unwrap()
}

fn docker(args: &[&str]) -> Option<Output> {
    Command::new("docker")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()
}

/// The running container of `alpha/db`; removed on drop, also on a panic.
struct Container(String);

impl Container {
    fn start() -> Container {
        let name = format!(
            "porter-t14-idle-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis()
        );
        // The guard first: a `docker run` that fails after creating the
        // container still leaves one to remove.
        let container = Container(name);
        let out = docker(&[
            "run",
            "-d",
            "--name",
            &container.0,
            "-p",
            "127.0.0.1:7724:80",
            IMAGE,
            "sleep",
            "3600",
        ])
        .expect("docker runs");
        assert!(out.status.success(), "docker run: {out:?}");
        container
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", &self.0]);
    }
}

/// `porter daemon run`; stops the started services and itself on drop.
struct Daemon<'a> {
    dir: &'a Dir,
    child: Child,
}

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        for key in ["alpha/web", "alpha/api"] {
            let _ = run(self.dir, &["stop", key]);
        }
        #[cfg(unix)]
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.child.id() as i32, libc::SIGTERM);
        }
        #[cfg(not(unix))]
        let _ = self.child.kill();
        if !until(20, || matches!(self.child.try_wait(), Ok(Some(_)))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The helper services' PIDs, killed on drop if `porter stop` left them
/// running (the daemon died mid-run, a stop failed): a helper never exits
/// on its own. A PID is killed only while it is still this test binary.
struct Helpers(Vec<u32>);

impl Drop for Helpers {
    fn drop(&mut self) {
        let Ok(mut system) = System::new() else {
            return;
        };
        let pids: Vec<Pid> = self.0.iter().map(|p| Pid::from_u32(*p)).collect();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
        );
        let me = std::env::current_exe().ok();
        for pid in pids {
            let ours = system
                .process(pid)
                .is_some_and(|p| p.exe().is_some() && p.exe() == me.as_deref());
            if ours {
                #[cfg(unix)]
                // SAFETY: a signal to a helper this test started.
                unsafe {
                    libc::kill(pid.as_u32() as i32, libc::SIGKILL);
                }
            }
        }
    }
}

/// The PID of `key` in `porter status --json`.
fn pid_of(dir: &Dir, key: &str) -> Option<u32> {
    let out = run(dir, &["status", "--json"]);
    let snapshot: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    snapshot["services"]
        .as_array()?
        .iter()
        .find(|s| s["key"] == key)?["pid"]
        .as_u64()
        .map(|p| p as u32)
}

/// Load workers: each runs short shell loops back to back until dropped.
struct Load {
    stop: Arc<AtomicBool>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl Load {
    fn start(n: usize) -> Load {
        let stop = Arc::new(AtomicBool::new(false));
        let workers = (0..n)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let _ = Command::new("sh")
                            .args(["-c", "i=0; while [ $i -lt 2000 ]; do i=$((i+1)); done"])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                    }
                })
            })
            .collect();
        Load { stop, workers }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// One sample of the daemon: accumulated CPU time and resident memory.
struct Sample {
    at: Instant,
    cpu_ms: u64,
    rss: u64,
}

fn sample(system: &mut System, pid: Pid) -> Sample {
    let kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);
    let p = system.process(pid).expect("the daemon is alive");
    Sample {
        at: Instant::now(),
        cpu_ms: p.accumulated_cpu_time(),
        rss: p.memory(),
    }
}

fn process_count() -> usize {
    let mut system = System::new().expect("sysinfo");
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system.processes().len()
}

fn idle_budget() {
    let secs: u64 = std::env::var("PORTER_MEASURE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let load: usize = std::env::var("PORTER_MEASURE_LOAD")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    assert!(
        until(15, || TEST_PORTS.iter().all(|p| !is_listening(*p))),
        "the test ports are free before the run"
    );

    let dir = Dir::new();
    let container = Container::start();
    std::fs::create_dir_all(dir.home()).unwrap();
    std::fs::write(
        dir.home().join("registry.yaml"),
        registry(&dir, &container.0),
    )
    .unwrap();
    let check = run(&dir, &["check"]);
    assert_eq!(check.status.code(), Some(0), "porter check: {check:?}");
    let made_up: Vec<u16> = (29100..29140).collect();
    let answering = porter::net::listening_among(&made_up);
    assert!(
        answering.is_empty(),
        "the made-up registry ports must be closed, these answer: {answering:?}"
    );

    let child = porter(&dir, &["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = Pid::from_u32(child.id());
    // Declared before the daemon, so dropped after it: `porter stop` first,
    // the kill only for what it left.
    let mut helpers = Helpers(Vec::new());
    let daemon = Daemon { dir: &dir, child };
    assert!(
        until(15, || run(&dir, &["status", "--json"]).status.code()
            == Some(0)),
        "the daemon answers"
    );
    for key in ["alpha/web", "alpha/api"] {
        let out = run(&dir, &["start", key]);
        assert_eq!(out.status.code(), Some(0), "start {key}: {out:?}");
    }
    assert!(
        until(15, || is_listening(7722) && is_listening(7723)),
        "both helpers listen"
    );
    for key in ["alpha/web", "alpha/api"] {
        let found = until(15, || pid_of(&dir, key).is_some());
        assert!(found, "{key} has a PID");
        helpers.0.extend(pid_of(&dir, key));
    }

    let _load = (load > 0).then(|| Load::start(load));
    std::thread::sleep(WARM_UP);
    let processes = process_count();

    // From here until the end nothing talks to the daemon: the UI is closed.
    let mut system = System::new().expect("sysinfo");
    let mut samples = vec![sample(&mut system, pid)];
    let started = samples[0].at;
    let mut next = started;
    while started.elapsed() < Duration::from_secs(secs) {
        next += SAMPLE_EVERY;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        samples.push(sample(&mut system, pid));
    }
    drop(_load);

    let pct = |a: &Sample, b: &Sample| {
        (b.cpu_ms - a.cpu_ms) as f64 / b.at.duration_since(a.at).as_millis() as f64 * 100.0
    };
    let (first, last) = (&samples[0], &samples[samples.len() - 1]);
    let cpu_avg = pct(first, last);
    let cpu_peak = samples
        .windows(PEAK_WINDOW_SAMPLES + 1)
        .map(|w| pct(&w[0], &w[PEAK_WINDOW_SAMPLES]))
        .fold(0.0, f64::max);
    let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
    let rss_avg = mb(samples.iter().map(|s| s.rss).sum::<u64>() / samples.len() as u64);
    let rss_peak = mb(samples.iter().map(|s| s.rss).max().unwrap());

    // The daemon was doing its job the whole time: the snapshot still sees
    // both helpers and the container as running.
    let status = run(&dir, &["status", "--json"]);
    let snapshot: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap_or_default();
    let running = snapshot["services"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|s| s["status"] == "running")
                .filter_map(|s| s["key"].as_str())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    println!(
        "MEASURED idle_budget: os={} cpus={} processes={processes} load_workers={load} services=30 \
         wall_s={:.0} samples={} cpu_avg_pct_one_core={cpu_avg:.3} cpu_peak10s_pct_one_core={cpu_peak:.3} \
         rss_avg_mb={rss_avg:.1} rss_peak_mb={rss_peak:.1} running={running:?}",
        std::env::consts::OS,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        last.at.duration_since(first.at).as_secs_f64(),
        samples.len(),
    );
    drop(daemon);
    drop(container);

    for key in ["alpha/web", "alpha/api", "alpha/db"] {
        assert!(
            running.iter().any(|k| k == key),
            "{key} is running: {running:?}"
        );
    }
    assert!(
        cpu_avg <= BUDGET_CPU_PERCENT,
        "the daemon used {cpu_avg:.3} % of one core on average, budget {BUDGET_CPU_PERCENT} %"
    );
    assert!(
        rss_peak <= BUDGET_RSS_MB,
        "the daemon's resident memory peaked at {rss_peak:.1} MB, budget {BUDGET_RSS_MB} MB"
    );
}

/// The helper role: listens on the port (accepting and dropping every
/// connection, so a probe never waits in the accept queue) and writes a
/// line to its log every 10 s, until it is stopped.
fn helper(role: &str) {
    let port: u16 = role.strip_prefix("listen:").unwrap().parse().unwrap();
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    std::thread::spawn(move || {
        for connection in server.incoming() {
            drop(connection);
        }
    });
    let mut out = std::io::stdout();
    let mut n = 0u64;
    loop {
        let _ = writeln!(out, "tick {n}");
        let _ = out.flush();
        n += 1;
        std::thread::sleep(Duration::from_secs(10));
    }
}

fn main() {
    if let Ok(role) = std::env::var(HELPER_ENV) {
        helper(&role);
        return;
    }
    if std::env::args().any(|a| a == "--list") {
        println!("idle_budget: test");
        return;
    }
    println!("\nrunning 1 test");
    if !cfg!(unix) {
        skip("measured on macOS and Linux only (spec §7.9)");
    } else if std::env::var("PORTER_MEASURE").as_deref() != Ok("idle") {
        skip("set PORTER_MEASURE=idle to run the 5-minute measurement (release build)");
    } else if !docker(&["info", "--format", "{{.ServerVersion}}"])
        .is_some_and(|o| o.status.success())
    {
        skip("no Docker engine reachable; the budget is defined with Docker running");
    } else if cfg!(debug_assertions) {
        println!(
            "test idle_budget ... FAILED: the budget is measured on a release build, add --release"
        );
        std::process::exit(101);
    } else {
        let started = Instant::now();
        let ok = std::panic::catch_unwind(idle_budget).is_ok();
        println!(
            "test idle_budget ... {} ({:.1} s)",
            if ok { "ok" } else { "FAILED" },
            started.elapsed().as_secs_f32()
        );
        if !ok {
            std::process::exit(101);
        }
        println!("\ntest result: ok. 1 passed; 0 failed");
        return;
    }
    println!("test idle_budget ... ok (skipped)\n\ntest result: ok. 1 passed; 0 failed");
}
