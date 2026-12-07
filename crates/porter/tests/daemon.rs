//! The daemon's tick on live processes (plan T11): the registry watch, own
//! services through the supervisor, logs, foreign stops, and what is
//! collected only while the panel is connected. Services are this test
//! binary started again in a helper role. Ports 7722–7725, one test at a
//! time; run under the machine-wide port lock.
//!
//! Its own runner (`harness = false`), like `tests/supervisor.rs`: a helper
//! must not print the standard harness's lines into its service log.

mod support;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use porter::daemon::api::{self, Backend, ForeignTarget, Options};
use porter::daemon::docker::Docker;
use porter::daemon::embed::Assets;
use porter::daemon::health::Health;
use porter::daemon::snapshot::{Snapshot, Status};
use porter::daemon::tick::{Daemon, DaemonOptions};
use porter::net::is_listening;
use porter::paths::PorterPaths;
use serde_json::Value;

const HELPER_ENV: &str = "PORTER_T11_HELPER";
const TEST_PORTS: [u16; 4] = [7722, 7723, 7724, 7725];

fn until(mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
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
            "porter daemon Анна-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The plain form, as the daemon hands it to a child: on Windows
        // `std::fs::canonicalize` would give `\\?\C:\…`.
        Dir(porter::paths::canonical(&dir))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exe() -> String {
    std::env::current_exe().unwrap().display().to_string()
}

/// A made-up registry: project `demo` in `<dir>/demo project`, with the
/// given services (YAML flow mappings).
fn registry(dir: &Path, services: &[String]) -> String {
    let project = dir.join("demo project");
    std::fs::create_dir_all(&project).unwrap();
    let mut text = format!(
        "version: 2\nallocation: {{ block_size: 10, first_block: 7720 }}\nprojects:\n  - id: demo\n    title: Demo\n    path: {:?}\n    blocks: [7720]\n    services:\n",
        project.display().to_string()
    );
    for s in services {
        text.push_str(&format!("      - {s}\n"));
    }
    text
}

/// A process service running this binary in `role`.
fn process(id: &str, port: u16, role: &str) -> String {
    format!(
        "{{ port: {port}, id: {id}, kind: process, cmd: [{:?}], cwd: ., env: {{ {HELPER_ENV}: {role:?} }} }}",
        exe()
    )
}

struct Setup {
    dir: Dir,
    runtime: tokio::runtime::Runtime,
    docker: Docker,
}

impl Setup {
    fn new() -> Setup {
        Setup::with_docker(Docker::with_endpoint(Err("no Docker in this test".into())))
    }

    fn with_docker(docker: Docker) -> Setup {
        let free = until(|| TEST_PORTS.iter().all(|p| !is_listening(*p)));
        assert!(free, "the test ports are free before the test");
        Setup {
            dir: Dir::new(),
            runtime: tokio::runtime::Runtime::new().unwrap(),
            docker,
        }
    }

    fn paths(&self) -> PorterPaths {
        let home = self.dir.0.join("porter home");
        let var = |key: &str| match key {
            "PORTER_HOME" => Some(home.clone().into_os_string()),
            _ => None,
        };
        PorterPaths::resolve(var, Some(self.dir.0.clone())).unwrap()
    }

    fn write_registry(&self, text: &str) {
        let paths = self.paths();
        std::fs::create_dir_all(paths.registry.parent().unwrap()).unwrap();
        std::fs::write(&paths.registry, text).unwrap();
    }

    fn daemon(&self) -> Arc<Daemon> {
        self.daemon_with(Health::with_fetch(|_, _| true))
    }

    fn daemon_with(&self, health: Health) -> Arc<Daemon> {
        let _guard = self.runtime.enter();
        Daemon::new(DaemonOptions {
            paths: self.paths(),
            home: Some(self.dir.0.clone()),
            env: std::env::vars().collect(),
            docker: self.docker.clone(),
            health,
            start_timeout: Duration::from_secs(60),
        })
        .expect("daemon")
    }

    /// The daemon's API on 7724, as `porter daemon run` serves it.
    fn serve(&self, daemon: &Arc<Daemon>) -> api::Server {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 7724)).unwrap();
        let _guard = self.runtime.enter();
        let backend: Arc<dyn Backend> = daemon.clone();
        api::serve(
            listener,
            backend,
            daemon.hub(),
            Assets::default(),
            Options {
                port: 7724,
                ping_every: api::PING_EVERY,
            },
        )
        .unwrap()
    }
}

/// Stops `key` when dropped, also when the test panics: a failed assertion
/// must not leave a service holding a test port for the next test. On
/// Windows a service outlives its daemon (its Job Object is not killed on
/// close), so without this one failure cascades (T11 full matrix, #94).
struct StopOnDrop(Arc<Daemon>, &'static str);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = self.0.stop(self.1);
    }
}

/// Waits until `key` is running; otherwise fails with what the daemon saw:
/// the service's row, who listens on its port, and its log.
fn wait_running(s: &Setup, daemon: &Daemon, key: &str) {
    let mut last = None;
    if until(|| {
        let snap = daemon.tick();
        let running = service(&snap, key).status == Status::Running;
        last = Some(snap);
        running
    }) {
        return;
    }
    let snap = last.unwrap();
    let row = service(&snap, key);
    let holders: Vec<_> = snap
        .foreign
        .iter()
        .chain(&snap.system)
        .filter(|f| f.ports.contains(&row.port))
        .collect();
    let (project, name) = key.split_once('/').unwrap();
    let log = std::fs::read_to_string(s.paths().logs.join(project).join(format!("{name}.log")))
        .unwrap_or_else(|e| format!("<no log: {e}>"));
    panic!(
        "{key} is not running.\nrow: {row:?}\nothers on port {}: {holders:?}\nport answers: {}\nlog:\n{log}",
        row.port,
        is_listening(row.port)
    );
}

fn service<'a>(s: &'a Snapshot, key: &str) -> &'a porter::daemon::snapshot::ServiceView {
    s.services
        .iter()
        .find(|v| v.key == key)
        .unwrap_or_else(|| panic!("{key} in {:?}", s.services))
}

/// An open `/api/events` stream and every byte read from it so far. Nothing
/// read is dropped: one read can hold the snapshot and the events after it,
/// and dropping that read lost the head of a log backlog (POR-34).
struct EventStream {
    stream: TcpStream,
    seen: Vec<u8>,
}

impl EventStream {
    /// Reads until `done` holds for everything read so far, or `limit`
    /// passes or the server closes the stream; returns whether `done` held.
    fn read_until(&mut self, limit: Duration, mut done: impl FnMut(&str) -> bool) -> bool {
        let deadline = Instant::now() + limit;
        let mut chunk = [0u8; 65536];
        loop {
            if done(&self.text()) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            match self.stream.read(&mut chunk) {
                Ok(0) => return done(&self.text()),
                Ok(n) => self.seen.extend_from_slice(&chunk[..n]),
                // The read timeout (WouldBlock on unix, TimedOut on
                // Windows): look at the deadline again.
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                // A reset or any other failure ends the stream: no spinning
                // until the deadline.
                Err(_) => return done(&self.text()),
            }
        }
    }

    /// Everything read so far, the response head included.
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen).into_owned()
    }
}

/// Opens an event stream on 7724 and reads until the first snapshot.
fn open_events(path: &str) -> EventStream {
    open_events_at(7724, path)
}

fn open_events_at(port: u16, path: &str) -> EventStream {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let mut events = EventStream {
        stream,
        seen: Vec::new(),
    };
    let opened = events.read_until(Duration::from_secs(10), |seen| {
        seen.contains("event: snapshot")
    });
    assert!(opened, "the first snapshot: {:.300}", events.text());
    events
}

// --- Tests --------------------------------------------------------------------

/// The free-port check before every test, and the supervisor's own port
/// check, connect to the port. A helper that never accepted kept every probe
/// in its accept queue until the queue was full; then a probe timed out and
/// a port still held by a leftover helper looked free (the cascade of the
/// T11 full matrix, #94). The helper accepts and drops connections.
fn helper_keeps_answering_probes() {
    let _s = Setup::new();
    let mut helper = std::process::Command::new(exe())
        .env(HELPER_ENV, "listen:7722")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let listening = until(|| is_listening(7722));
    let after: Vec<bool> = (0..300).map(|_| is_listening(7722)).collect();
    let _ = helper.kill();
    let _ = helper.wait();
    assert!(listening);
    assert!(
        after.iter().all(|l| *l),
        "{} of 300 probes missed it",
        after.iter().filter(|l| !**l).count()
    );
    assert!(until(|| !is_listening(7722)));
}

/// A slow reader gets the snapshot and the log backlog in one read when the
/// snapshot is short (a clean CI machine has few listeners). The helper that
/// waits for the snapshot must keep what came after it: dropping that read
/// lost the head of the backlog on Windows (POR-34).
fn event_stream_keeps_what_came_with_the_snapshot() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 7723)).unwrap();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = conn.read(&mut request);
        // Everything in one write, as a reader that was late finds it.
        conn.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n\
              event: snapshot\ndata: {}\n\n\
              event: log\ndata: {\"lines\":[\"line-0100\"]}\n\n",
        )
        .unwrap();
        // Holds the connection until the client has read and closed it.
        let _ = conn.read(&mut request);
    });
    let mut client = open_events_at(7723, "/api/events?log=demo/db");
    let kept = client.read_until(Duration::from_secs(2), |seen| {
        seen.contains("\"line-0100\"")
    });
    let seen = client.text();
    drop(client);
    server.join().unwrap();
    assert!(kept, "the log event is kept: {seen:?}");
}

fn daemon_without_registry_serves_error_snapshot() {
    let s = Setup::new();
    let daemon = s.daemon();
    let snap = daemon.tick();
    assert!(!snap.registry.ok);
    assert_eq!(snap.registry.errors[0].code, "no-file");
    assert!(snap.registry.errors[0].message.contains("porter adopt"));
    assert!(snap.services.is_empty());
    let published: Value = serde_json::from_str(&daemon.hub().current().unwrap()).unwrap();
    assert_eq!(
        published["registry"]["ok"], false,
        "published like any snapshot"
    );
}

fn invalid_edit_keeps_last_valid_and_reports_line() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("web", 7722, "listen:7722")]));
    let daemon = s.daemon();
    assert!(daemon.tick().registry.ok);
    s.write_registry("version: 2\nprojects: [unclosed\n");
    let snap = daemon.tick();
    assert!(!snap.registry.ok);
    assert!(
        snap.registry.errors[0].line.is_some(),
        "{:?}",
        snap.registry.errors
    );
    assert_eq!(snap.services.len(), 1, "the last valid registry stays");
}

/// `porter add` and then `porter start` at once (POR-31): start and stop
/// read the registry file as it is now, not as the last tick saw it. An
/// invalid edit in between is still not taken: the last valid one stays.
fn start_and_stop_see_a_service_added_a_moment_ago() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("api", 7723, "listen:7723")]));
    let daemon = s.daemon();
    daemon.tick();
    // Written after the tick and before the next one, as the CLI writes it.
    let both = registry(
        &s.dir.0,
        &[
            process("api", 7723, "listen:7723"),
            process("web", 7722, "listen:7722"),
        ],
    );
    s.write_registry(&both);
    let _stop = StopOnDrop(daemon.clone(), "demo/web");
    let started = daemon.start("demo/web");
    assert_eq!(started["ok"], true, "{started}");
    wait_running(&s, &daemon, "demo/web");

    // An invalid edit: start and stop go on with the last valid registry.
    s.write_registry("version: 2\nprojects: [unclosed\n");
    let stopped = daemon.stop("demo/web");
    assert_eq!(stopped["ok"], true, "{stopped}");
    assert!(until(|| !is_listening(7722)));

    // A service removed a moment ago is gone for start at once too.
    s.write_registry(&registry(&s.dir.0, &[process("api", 7723, "listen:7723")]));
    let refused = daemon.start("demo/web");
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(!is_listening(7722));
}

/// A child process killed and reaped when dropped, also on panic.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Looking a key up never waits behind a tick (POR-31 review): the tick
/// holds its state for its whole run, health checks included, which take up
/// to 3 s each against a port that accepts and never answers. Reading the
/// registry for `start`, `stop` and the logs takes only the watch's lock.
fn a_lookup_does_not_wait_for_a_slow_tick() {
    let s = Setup::new();
    s.write_registry(&registry(
        &s.dir.0,
        &[format!(
            "{{ port: 7722, id: web, kind: process, cmd: [{:?}], health: {{ http: /health }} }}",
            exe()
        )],
    ));
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = entered.clone();
    let daemon = s.daemon_with(Health::with_fetch(move |_, _| {
        seen.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(3));
        true
    }));
    let log = s.paths().logs.join("demo").join("web.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "first\n").unwrap();
    // Something listens on the port, so the tick checks its health.
    let _helper = KillOnDrop(
        std::process::Command::new(exe())
            .env(HELPER_ENV, "listen:7722")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    assert!(until(|| is_listening(7722)));

    let ticking = {
        let daemon = daemon.clone();
        std::thread::spawn(move || daemon.tick())
    };
    assert!(
        until(|| entered.load(Ordering::SeqCst)),
        "the tick is in its health check"
    );
    let asked = Instant::now();
    let lines = daemon.log_tail("demo/web", 10);
    let took = asked.elapsed();
    ticking.join().unwrap();
    assert_eq!(lines, vec!["first"]);
    assert!(
        took < Duration::from_secs(1),
        "the log tail waited {took:?} for the tick"
    );
}

fn start_runs_in_the_project_folder_and_stop_frees_the_port() {
    let s = Setup::new();
    s.write_registry(&registry(
        &s.dir.0,
        &[process("web", 7722, "cwd-listen:7722")],
    ));
    let daemon = s.daemon();
    daemon.tick();
    let _stop = StopOnDrop(daemon.clone(), "demo/web");
    assert_eq!(daemon.start("demo/web")["ok"], true);
    wait_running(&s, &daemon, "demo/web");
    let log = s.paths().logs.join("demo").join("web.log");
    let text = std::fs::read_to_string(&log).unwrap();
    let cwd = text.split("cwd=").nth(1).unwrap().lines().next().unwrap();
    assert_eq!(
        Path::new(cwd),
        s.dir.0.join("demo project"),
        "cwd . is the project folder"
    );
    assert_eq!(daemon.stop("demo/web")["ok"], true);
    assert!(!is_listening(7722));
    assert_eq!(service(&daemon.tick(), "demo/web").status, Status::Stopped);
}

fn child_exit_reported_without_waiting_tick() {
    let s = Setup::new();
    // It crashes a second after it started, after the start's own tick.
    s.write_registry(&registry(
        &s.dir.0,
        &[process("boom", 7723, "crash-later:1000")],
    ));
    let daemon = s.daemon();
    let _loop = {
        let _guard = s.runtime.enter();
        daemon.clone().run(Duration::from_secs(60)) // no steady tick in the window
    };
    assert!(until(|| daemon.ticks() >= 1), "the first tick");
    let before = daemon.ticks();
    assert_eq!(daemon.start("demo/boom")["ok"], true);
    let started = Instant::now();
    let crashed = until(|| {
        daemon.hub().current().is_some_and(|s| {
            let v: Value = serde_json::from_str(&s).unwrap();
            v["services"][0]["status"] == "crashed"
        })
    });
    assert!(crashed, "published at once, not 60 s later");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "within moments of the exit"
    );
    assert!(daemon.ticks() > before, "an extra tick ran");
    let snap: Value = serde_json::from_str(&daemon.hub().current().unwrap()).unwrap();
    assert_eq!(snap["services"][0]["problem"], "Error: boom");
}

fn logs_only_registry_keys() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("web", 7722, "listen:7722")]));
    let daemon = s.daemon();
    daemon.tick();
    let log = s.paths().logs.join("demo").join("web.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "first\nsecond\n").unwrap();
    // A file next to the logs a crafted key would reach.
    std::fs::write(s.paths().logs.join("secret.log"), "SECRET\n").unwrap();
    assert_eq!(daemon.log_tail("demo/web", 10), vec!["first", "second"]);
    // `demo/../secret` would map onto `<logs>/secret.log` without the check.
    for key in [
        "demo/../secret",
        "../secret",
        "demo/../../secret",
        "demo/unknown",
        "nope",
        "",
    ] {
        assert!(daemon.log_tail(key, 10).is_empty(), "{key}");
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        assert!(daemon.follow_log(key, tx).is_none(), "{key}");
    }
}

fn stop_foreign_only_targets_from_the_snapshot() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[]));
    let daemon = s.daemon();
    daemon.tick(); // a snapshot without the stranger
    let mut stranger = std::process::Command::new(exe())
        .env(HELPER_ENV, "listen:7723")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(until(|| is_listening(7723)));
    // Not in the server's snapshot yet: refused, whatever the client says.
    assert_eq!(
        daemon.stop_foreign(ForeignTarget::Pid(stranger.id()))["ok"],
        false
    );
    assert!(until(|| daemon
        .tick()
        .foreign
        .iter()
        .any(|f| f.pid == Some(stranger.id()))));
    assert_eq!(
        daemon.stop_foreign(ForeignTarget::Pid(stranger.id()))["ok"],
        true
    );
    assert!(until(|| stranger.try_wait().unwrap().is_some()), "stopped");
    assert_eq!(
        daemon.stop_foreign(ForeignTarget::Pid(std::process::id()))["ok"],
        false
    );
    assert_eq!(
        daemon.stop_foreign(ForeignTarget::Container("nope".into()))["ok"],
        false
    );
}

fn slow_sse_client_does_not_block_the_tick() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("web", 7722, "listen:7722")]));
    let daemon = s.daemon();
    let _server = s.serve(&daemon);
    let _loop = {
        let _guard = s.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    // A client that opens a stream and never reads again.
    let _stalled = open_events("/api/events?log=demo/web");
    let log = s.paths().logs.join("demo").join("web.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap();
    let before = daemon.ticks();
    for i in 0..20_000 {
        writeln!(
            file,
            "a long log line that nobody reads {i:06} {}",
            "x".repeat(200)
        )
        .unwrap();
    }
    assert!(
        until(|| daemon.ticks() >= before + 10),
        "the tick keeps going"
    );
}

fn metrics_only_while_ui_connected() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("web", 7722, "listen:7722")]));
    let daemon = s.daemon();
    let _server = s.serve(&daemon);
    daemon.tick();
    let _stop = StopOnDrop(daemon.clone(), "demo/web");
    let started = daemon.start("demo/web");
    assert_eq!(started["ok"], true, "{started}");
    wait_running(&s, &daemon, "demo/web");
    assert_eq!(
        service(&daemon.tick(), "demo/web").rss,
        None,
        "nobody looks: no metrics"
    );
    let client = open_events("/api/events");
    assert!(until(|| daemon.hub().clients() == 1));
    assert!(
        until(|| service(&daemon.tick(), "demo/web")
            .rss
            .is_some_and(|r| r > 0)),
        "metrics while the panel is connected"
    );
    drop(client);
    assert!(until(|| daemon.hub().clients() == 0));
    assert!(
        until(|| service(&daemon.tick(), "demo/web").rss.is_none()),
        "and not after"
    );
    assert_eq!(daemon.stop("demo/web")["ok"], true);
}

fn docker_stats_and_logs_only_while_ui_connected() {
    use support::fake_docker::{container_json, fresh_address, serve, FakeEngine};
    let address = fresh_address("t11");
    let engine = FakeEngine::new(serde_json::json!([container_json("c1", "demo-db", 7725)]));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _fake = {
        let _guard = runtime.enter();
        serve(engine.clone(), &address)
    };
    let host = address.host.clone();
    let docker = Docker::from_env(
        move |k| (k == "DOCKER_HOST").then(|| host.clone().into()),
        None,
    );
    let s = Setup::with_docker(docker);
    s.write_registry(&registry(
        &s.dir.0,
        &["{ port: 7725, id: db, kind: docker, container: demo-db }".to_string()],
    ));
    let daemon = s.daemon();
    let _server = s.serve(&daemon);
    let _loop = {
        let _guard = s.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    let asked = |part: &str| {
        engine
            .requested_paths()
            .iter()
            .filter(|p| p.contains(part))
            .count()
    };
    assert!(until(|| daemon.ticks() >= 5));
    assert_eq!(asked("/stats"), 0, "no stats while nobody looks");
    assert_eq!(asked("/logs"), 0, "no logs while nobody looks");
    let stats_client = open_events("/api/events");
    assert!(
        until(|| asked("/stats") > 0),
        "stats while the panel is connected"
    );
    assert_eq!(asked("/logs"), 0, "logs only for the log on screen");
    let log_client = open_events("/api/events?log=demo/db");
    assert!(
        until(|| asked("/logs") > 0),
        "the container's log while it is shown"
    );
    drop((stats_client, log_client));
    assert!(until(|| daemon.hub().clients() == 0));
    std::thread::sleep(Duration::from_millis(500));
    let (stats, logs) = (asked("/stats"), asked("/logs"));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        (asked("/stats"), asked("/logs")),
        (stats, logs),
        "nothing new once nobody looks"
    );
}

fn docker_services_start_through_docker() {
    use support::fake_docker::{fresh_address, serve, FakeEngine};
    let address = fresh_address("t11s");
    let engine = FakeEngine::new(serde_json::json!([]));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _fake = {
        let _guard = runtime.enter();
        serve(engine.clone(), &address)
    };
    let host = address.host.clone();
    let docker = Docker::from_env(
        move |k| (k == "DOCKER_HOST").then(|| host.clone().into()),
        None,
    );
    let s = Setup::with_docker(docker);
    s.write_registry(&registry(
        &s.dir.0,
        &["{ port: 7725, id: db, kind: docker, container: demo-db }".to_string()],
    ));
    let daemon = s.daemon();
    daemon.tick();
    let _ = daemon.start("demo/db");
    assert!(
        engine
            .requested_paths()
            .iter()
            .any(|p| p.contains("/containers/demo-db/start")),
        "{:?}",
        engine.requested_paths()
    );
}

/// A daemon over a fake engine with one container, `demo-db` (service
/// `demo/db`), whose log backlog is `lines` lines `line-0000`, `line-0001`…
struct FakeDocker {
    engine: support::fake_docker::FakeEngine,
    _server: support::fake_docker::FakeServer,
    _runtime: tokio::runtime::Runtime,
    /// Removes the socket when dropped: kept for the test's length.
    _address: support::fake_docker::FakeAddress,
    setup: Setup,
}

fn fake_docker(tag: &str, lines: usize) -> FakeDocker {
    use support::fake_docker::{container_json, fresh_address, serve, FakeEngine};
    let address = fresh_address(tag);
    let engine = FakeEngine::new(serde_json::json!([container_json("c1", "demo-db", 7725)]));
    let backlog: Vec<Vec<u8>> = (0..lines)
        .map(|i| format!("line-{i:04}\n").into_bytes())
        .collect();
    engine.set_logs(
        "demo-db",
        backlog.iter().map(|b| (1u8, b.as_slice())).collect(),
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = {
        let _guard = runtime.enter();
        serve(engine.clone(), &address)
    };
    let host = address.host.clone();
    let docker = Docker::from_env(
        move |k| (k == "DOCKER_HOST").then(|| host.clone().into()),
        None,
    );
    let setup = Setup::with_docker(docker);
    setup.write_registry(&registry(
        &setup.dir.0,
        &["{ port: 7725, id: db, kind: docker, container: demo-db }".to_string()],
    ));
    FakeDocker {
        engine,
        _server: server,
        _runtime: runtime,
        _address: address,
        setup,
    }
}

/// `daemon.log_tail(key, n)` on another thread, waited for at most `limit`.
fn tail_within(daemon: &Arc<Daemon>, key: &str, n: usize, limit: Duration) -> Option<Vec<String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (d, key) = (daemon.clone(), key.to_string());
    std::thread::spawn(move || {
        let _ = tx.send(d.log_tail(&key, n));
    });
    rx.recv_timeout(limit).ok()
}

/// The tick fills the container list from the fake engine.
fn wait_for_container(daemon: &Arc<Daemon>, f: &FakeDocker) {
    let mut last = None;
    let found = until(|| {
        let snap = daemon.tick();
        last = snap
            .services
            .iter()
            .find(|v| v.key == "demo/db")
            .map(|v| v.status);
        last == Some(Status::Running)
    });
    assert!(
        found,
        "demo/db runs: {last:?} {:?}",
        f.engine.requested_paths()
    );
}

fn first_tick_knows_the_containers() {
    let f = fake_docker("t11l", 0);
    let daemon = f.setup.daemon();
    daemon.load_containers();
    let snap = daemon.tick();
    assert!(snap.docker_ok, "Docker is up from the first snapshot");
    assert_eq!(service(&snap, "demo/db").status, Status::Running);
    // A silent engine: the start goes on after a short wait.
    f.engine.freeze(true);
    let other = f.setup.daemon();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        other.load_containers();
        let _ = tx.send(());
    });
    let waited = rx.recv_timeout(Duration::from_secs(5));
    f.engine.freeze(false);
    assert!(waited.is_ok(), "a silent engine does not hold the start up");
}

fn docker_log_tail_ends_for_a_chatty_container() {
    let f = fake_docker("t11c", 20);
    f.engine.set_chatty("demo-db");
    let daemon = f.setup.daemon();
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, &f);
    let lines = tail_within(&daemon, "demo/db", 3, Duration::from_secs(10))
        .expect("the tail ends although the container never pauses");
    assert_eq!(lines, ["line-0017", "line-0018", "line-0019"]);
    let _server = f.setup.serve(&daemon);
    let mut client = open_events("/api/events?log=demo/db");
    client.read_until(Duration::from_secs(10), |seen| seen.contains("chatter"));
    let seen = client.text();
    assert!(
        seen.contains("event: log"),
        "the backlog is sent: {seen:.300}"
    );
    assert!(seen.contains("line-0019"), "{seen:.300}");
    assert!(seen.contains("chatter"), "then new lines as they come");
}

fn docker_log_stream_has_no_duplicate_lines() {
    let f = fake_docker("t11d", 600);
    // A container that keeps printing. The fake engine sends a followed
    // log's backlog before its new lines, so once a new line has arrived,
    // any old line the follower sent again has arrived too: the test waits
    // for that, not for a fixed window (POR-34).
    f.engine.set_chatty("demo-db");
    let daemon = f.setup.daemon();
    let _server = f.setup.serve(&daemon);
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, &f);
    let mut client = open_events("/api/events?log=demo/db");
    let live = client.read_until(Duration::from_secs(30), |seen| {
        seen.contains("\"line-0599\"") && seen.contains("\"chatter ")
    });
    let seen = client.text();
    assert!(live, "the backlog, then new lines: {seen:.600}");
    // How many times each backlog line came, in one pass over the stream.
    let mut counts = [0usize; 600];
    for after in seen.split("\"line-").skip(1) {
        if let Some(i) = after
            .get(..5)
            .and_then(|s| s.strip_suffix('"'))
            .and_then(|n| n.parse::<usize>().ok())
        {
            counts[i] += 1;
        }
    }
    let wrong: Vec<String> = (100..600)
        .filter(|&i| counts[i] != 1)
        .map(|i| format!("line-{i:04} x{}", counts[i]))
        .collect();
    assert!(
        wrong.is_empty(),
        "each of the last 500 lines exactly once; wrong: {wrong:?}"
    );
    assert!(
        counts[..100].iter().all(|&c| c == 0),
        "older lines are not sent"
    );
}

fn docker_log_tail_up_to_5000_lines() {
    let f = fake_docker("t11n", 6000);
    let daemon = f.setup.daemon();
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, &f);
    let lines = tail_within(&daemon, "demo/db", 5000, Duration::from_secs(30)).unwrap();
    assert_eq!(lines.len(), 5000);
    assert_eq!(lines.first().map(String::as_str), Some("line-1000"));
    assert_eq!(lines.last().map(String::as_str), Some("line-5999"));
    assert!(
        f.engine
            .log_queries()
            .iter()
            .any(|q| q.contains("tail=5000")),
        "only the lines asked for are read: {:?}",
        f.engine.log_queries()
    );
}

fn docker_log_tail_gives_up_on_a_silent_engine() {
    let f = fake_docker("t11f", 20);
    let daemon = f.setup.daemon();
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, &f);
    f.engine.freeze(true);
    let started = Instant::now();
    let lines = tail_within(&daemon, "demo/db", 3, Duration::from_secs(15))
        .expect("an overall deadline ends the read");
    assert!(lines.is_empty(), "{lines:?}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    f.engine.freeze(false);
}

/// Every line of every `log` event, in the order the stream sent them.
fn log_lines(seen: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut is_log = false;
    for line in seen.lines() {
        if let Some(name) = line.strip_prefix("event: ") {
            is_log = name == "log";
        } else if let Some(data) = line.strip_prefix("data: ") {
            if is_log {
                let v: serde_json::Value = serde_json::from_str(data).unwrap();
                for l in v["lines"].as_array().unwrap() {
                    out.push(l.as_str().unwrap().to_string());
                }
            }
        }
    }
    out
}

/// Opens the log of `demo/db` and returns its lines up to the first
/// `chatter` line: the fake engine sends a followed log's backlog before its
/// new lines, so once a `chatter` line has arrived, every line the follower
/// would have sent (again or for the first time) has arrived too (POR-34).
fn log_until_chatter(f: &FakeDocker) -> Vec<String> {
    f.engine.set_chatty("demo-db");
    let daemon = f.setup.daemon();
    let _server = f.setup.serve(&daemon);
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, f);
    let mut client = open_events("/api/events?log=demo/db");
    let live = client.read_until(Duration::from_secs(30), |seen| {
        log_lines(seen).iter().any(|l| l.starts_with("chatter "))
    });
    let lines = log_lines(&client.text());
    assert!(live, "new lines come: {lines:?}");
    lines
        .into_iter()
        .take_while(|l| !l.starts_with("chatter "))
        .collect()
}

fn docker_log_lines_printed_between_tail_and_follow_arrive_once() {
    use support::fake_docker::LOG_EPOCH_NS;
    let f = fake_docker("t35g", 20);
    // Printed after the tail was read, before the follow was opened; in the
    // same second as the backlog, so a `since` of whole seconds sends the
    // backlog again too.
    f.engine.print_after_tail(
        "demo-db",
        vec![
            (1, b"gap-0\n" as &[u8], LOG_EPOCH_NS + 20_000),
            (2, b"gap-1\n", LOG_EPOCH_NS + 21_000),
            (1, b"gap-2\n", LOG_EPOCH_NS + 22_000),
        ],
    );
    let lines = log_until_chatter(&f);
    let mut want: Vec<String> = (0..20).map(|i| format!("line-{i:04}")).collect();
    want.extend((0..3).map(|i| format!("gap-{i}")));
    assert_eq!(lines, want, "none lost, none twice, in order");
    assert!(
        f.engine
            .log_queries()
            .iter()
            .any(|q| q.contains("follow=true") && q.contains("since=1767225600")),
        "the follow starts at the tail's last second: {:?}",
        f.engine.log_queries()
    );
}

fn docker_log_lines_stamped_like_the_last_tail_line_arrive_once() {
    use support::fake_docker::LOG_EPOCH_NS;
    let f = fake_docker("t35t", 0);
    let t = LOG_EPOCH_NS + 500_000_000;
    f.engine.set_logs_at(
        "demo-db",
        vec![
            (1, b"older\n" as &[u8], t - 1),
            (1, b"same\n", t),
            (2, b"tick\n", t),
        ],
    );
    // A coarse clock: the next lines share the tail's last timestamp, one of
    // them with the same text as a tail line.
    f.engine.print_after_tail(
        "demo-db",
        vec![
            (2, b"tick\n" as &[u8], t),
            (1, b"other\n", t),
            (1, b"after\n", t + 1),
        ],
    );
    let lines = log_until_chatter(&f);
    assert_eq!(
        lines,
        ["older", "same", "tick", "tick", "other", "after"],
        "a line stamped like the tail's last one is dropped only as often as the tail had it"
    );
}

fn docker_log_lines_printed_after_an_empty_tail_arrive() {
    use support::fake_docker::LOG_EPOCH_NS;
    let f = fake_docker("t35e", 0);
    f.engine.print_after_tail(
        "demo-db",
        vec![
            (1, b"first\n" as &[u8], LOG_EPOCH_NS),
            (1, b"second\n", LOG_EPOCH_NS + 1),
        ],
    );
    let lines = log_until_chatter(&f);
    assert_eq!(lines, ["first", "second"]);
}

fn docker_log_backlog_cut_by_the_tail_deadline_comes_through_the_follow() {
    let f = fake_docker("t35s", 20);
    // 20 lines 300 ms apart outlive the tail's 5 s deadline.
    f.engine
        .set_slow_tail("demo-db", Duration::from_millis(300));
    let lines = log_until_chatter(&f);
    let want: Vec<String> = (0..20).map(|i| format!("line-{i:04}")).collect();
    assert_eq!(lines, want, "the newest backlog lines are not lost");
}

fn docker_follow_log_alone_has_no_gap_either() {
    // `Backend::follow_log` without a tail before it: new lines only, and
    // still none printed while the follow opens is lost (POR-35 review N2).
    use support::fake_docker::LOG_EPOCH_NS;
    let f = fake_docker("t35f", 20);
    f.engine.set_chatty("demo-db");
    f.engine.print_after_tail(
        "demo-db",
        vec![(1, b"gap-0\n" as &[u8], LOG_EPOCH_NS + 20_000)],
    );
    let daemon = f.setup.daemon();
    let _loop = {
        let _guard = f.setup.runtime.enter();
        daemon.clone().run(Duration::from_millis(100))
    };
    wait_for_container(&daemon, &f);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<String>>(256);
    let _guard = daemon
        .follow_log("demo/db", tx)
        .expect("a Docker log follows");
    let mut lines = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !lines.iter().any(|l: &String| l.starts_with("chatter ")) {
        assert!(Instant::now() < deadline, "new lines come: {lines:?}");
        match rx.try_recv() {
            Ok(batch) => lines.extend(batch),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let before: Vec<&String> = lines
        .iter()
        .take_while(|l| !l.starts_with("chatter "))
        .collect();
    assert_eq!(
        before,
        ["gap-0"],
        "the line printed while it opened, and no backlog"
    );
}

// --- Runner and helper ----------------------------------------------------------

// --- `porter daemon run` ------------------------------------------------------

/// `porter daemon run` with its home in `dir` and its port on `port`.
fn porter_daemon(dir: &Path, port: u16) -> std::process::Command {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_porter"));
    c.args(["daemon", "run"])
        .env("PORTER_HOME", dir.join("porter home"))
        .env("PORTER_PORT", port.to_string())
        .env_remove("PORTER_REGISTRY")
        // No real engine: the daemon must not depend on one.
        .env("DOCKER_HOST", "tcp://127.0.0.1:1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    c
}

/// Waits for `child` to exit, at most `limit`.
fn wait_exit(child: &mut std::process::Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// One GET with `Connection: close`: (status, body).
fn get(port: u16, path: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    let status = text.split_whitespace().nth(1)?.parse().ok()?;
    let body = text.split_once("\r\n\r\n")?.1.to_string();
    Some((status, body))
}

/// Ends a daemon the way a service manager does: SIGTERM (a kill elsewhere).
fn terminate(child: &mut std::process::Child) {
    #[cfg(unix)]
    // SAFETY: a signal to our own child.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = child.kill();
}

fn daemon_refuses_taken_port_with_holder() {
    let s = Setup::new();
    let _taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 7725)).unwrap();
    let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    let status = wait_exit(&mut child, Duration::from_secs(20));
    if status.is_none() {
        // Killed before its stderr is read: the read waits for the end.
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    let Some(status) = status else {
        panic!("it must give up at once, not retry: {stderr}");
    };
    assert_eq!(
        status.code(),
        Some(4),
        "4: the port is taken, which a service manager must not restart on: {status:?}"
    );
    assert!(stderr.contains("port 7725 is held by"), "{stderr}");
    assert!(
        stderr.contains(&format!("PID {}", std::process::id())),
        "the holder is this test: {stderr}"
    );
}

/// The signal handlers are in place before the port is bound, so a
/// SIGTERM sent the moment the port first accepts a connection (well before
/// the panel is served) still ends the daemon cleanly: a service manager can
/// signal at any time. Unix only: Windows has no SIGTERM for a child.
#[cfg(unix)]
fn daemon_handles_sigterm_as_soon_as_its_port_accepts() {
    let s = Setup::new();
    let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut accepted = false;
    while Instant::now() < deadline && child.try_wait().unwrap().is_none() {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, 7725)).is_ok() {
            accepted = true;
            break;
        }
    }
    terminate(&mut child);
    let status = wait_exit(&mut child, Duration::from_secs(20));
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(accepted, "the port accepted");
    assert!(
        status.is_some_and(|s| s.success()),
        "SIGTERM right after the port opened ends it cleanly: {status:?}"
    );
    assert!(until(|| !is_listening(7725)), "the port is released");
}

/// Under a service manager nobody reads the daemon's stderr: everything it
/// says also goes to `<home>/daemon.log`, timestamped, rotated like a
/// service log (5 MB × 3).
fn daemon_writes_its_messages_to_daemon_log() {
    let s = Setup::new();
    let home = s.dir.0.join("porter home");
    std::fs::create_dir_all(&home).unwrap();
    let log = home.join("daemon.log");
    // A log at its limit: the next message rotates it.
    std::fs::write(&log, vec![b'x'; 5 * 1024 * 1024]).unwrap();
    {
        let _taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 7725)).unwrap();
        let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
        let status = wait_exit(&mut child, Duration::from_secs(20));
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(status.and_then(|s| s.code()), Some(4));
    }
    let rotated = home.join("daemon.log.1");
    assert_eq!(
        std::fs::metadata(&rotated).map(|m| m.len()).ok(),
        Some(5 * 1024 * 1024),
        "the full log moved to daemon.log.1"
    );
    let text = std::fs::read_to_string(&log).unwrap();
    let line = text
        .lines()
        .find(|l| l.contains("port 7725 is held by"))
        .expect(&text);
    // `2026-11-30T12:00:00Z port 7725 is held by …`
    let stamp = line.split(' ').next().unwrap();
    assert!(
        stamp.len() == 20 && stamp.ends_with('Z') && stamp.as_bytes()[10] == b'T',
        "{line}"
    );

    // A full run says when it started and when it stopped.
    let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    assert!(until(|| get(7725, "/api/snapshot").is_some()));
    terminate(&mut child);
    let status = wait_exit(&mut child, Duration::from_secs(20));
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("started on 127.0.0.1:7725"), "{text}");
    #[cfg(unix)]
    assert!(text.contains("stopped"), "{text}");
}

/// "started" is in daemon.log before the daemon answers anything: a
/// daemon killed hard (TerminateProcess on Windows, SIGKILL here) the moment
/// its first answer arrives has still logged its start. Repeated, since the
/// gap it guards is short.
fn daemon_logs_its_start_before_it_answers() {
    let s = Setup::new();
    let log = s.dir.0.join("porter home").join("daemon.log");
    for round in 0..40 {
        let _ = std::fs::remove_file(&log);
        let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut answered = false;
        while Instant::now() < deadline && !answered {
            answered = get(7725, "/api/snapshot").is_some();
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(answered, "round {round}: the daemon answered");
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            text.contains("started on 127.0.0.1:7725"),
            "round {round}: answered before logging its start: {text:?}"
        );
        assert!(until(|| !is_listening(7725)));
    }
}

/// Windows helper roles whose argument is a path or a PID (a path holds
/// `:`). Returns whether `role` was one of them.
#[cfg(windows)]
fn windows_helper(role: &str) -> bool {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Console::{
        AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT,
    };
    use windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;
    if let Some(file) = role.strip_prefix("console-host:") {
        // In a console of its own: a keeper that stays on it, and the
        // daemon in a group of its own (so Ctrl+Break can be aimed at it);
        // then it exits, so the daemon's parent is gone. Neither is waited
        // for: both outlive the host on purpose, and the test ends them.
        #[allow(clippy::zombie_processes)]
        let keeper = std::process::Command::new(exe())
            .env(HELPER_ENV, "keeper")
            .spawn()
            .unwrap();
        #[allow(clippy::zombie_processes)]
        let daemon = std::process::Command::new(env!("CARGO_BIN_EXE_porter"))
            .args(["daemon", "run"])
            .env_remove(HELPER_ENV)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write(file, format!("{} {}", daemon.id(), keeper.id())).unwrap();
        return true;
    }
    if let Some(rest) = role.strip_prefix("send-break:") {
        // `send-break:<pid>:<report file>`: what it saw goes to the file.
        let (pid, file) = rest.split_once(':').unwrap();
        let pid: u32 = pid.parse().unwrap();
        // SAFETY: console calls on this process; `pid` leads its group.
        let (attached, attach_error, sent, send_error) = unsafe {
            use windows_sys::Win32::Foundation::GetLastError;
            FreeConsole();
            let attached = AttachConsole(pid) != 0;
            let attach_error = GetLastError();
            let sent = attached && GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0;
            let send_error = GetLastError();
            (attached, attach_error, sent, send_error)
        };
        let _ = std::fs::write(
            file,
            format!("attach={attached} (error {attach_error}) send={sent} (error {send_error})"),
        );
        std::process::exit(if sent { 0 } else { 1 });
    }
    if let Some(rest) = role.strip_prefix("ctrl-dance:") {
        // `ctrl-dance:<stay|switch>:<report file>`: a process with a tokio
        // Ctrl+Break listener on a console it shares with a keeper; with
        // `switch` it first leaves its console, attaches to a windowless
        // console of a child and back to the keeper's, as polite_stop did.
        // It then waits for Ctrl+Break: exit 0 when its listener got it.
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let (mode, file) = rest.split_once(':').unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let mut ctrl_break = tokio::signal::windows::ctrl_break().unwrap();
        let mut keeper = std::process::Command::new(exe())
            .env(HELPER_ENV, "keeper")
            .spawn()
            .unwrap();
        let mut report = format!("mode={mode}");
        if mode == "switch" {
            let mut other = std::process::Command::new(exe())
                .env(HELPER_ENV, "keeper")
                .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(500));
            // SAFETY: console calls on this process and its own children.
            let (left, there, back) = unsafe {
                let left = FreeConsole() != 0;
                let there = AttachConsole(other.id()) != 0;
                FreeConsole();
                (left, there, AttachConsole(keeper.id()) != 0)
            };
            report.push_str(&format!(" left={left} attached_other={there} back={back}"));
            let _ = other.kill();
            let _ = other.wait();
        }
        let _ = std::fs::write(file, format!("{report} ready\n"));
        let got = runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), ctrl_break.recv())
                .await
                .is_ok()
        });
        let _ = keeper.kill();
        let _ = keeper.wait();
        std::process::exit(if got { 0 } else { 2 });
    }
    if role == "keeper" {
        std::thread::sleep(Duration::from_secs(60));
        return true;
    }
    false
}

/// What one console-daemon scenario saw.
#[cfg(windows)]
struct ConsoleRun {
    answered: bool,
    service: Option<(bool, std::process::Output)>,
    sent: String,
    ended: bool,
    /// The daemon's exit code: 0 a clean stop, 0xC000013A (3221225786) the
    /// system's default handler for a console event, anything else a crash.
    exit_code: Option<u32>,
    log: String,
}

#[cfg(windows)]
impl ConsoleRun {
    fn facts(&self) -> String {
        format!(
            "answered={} service={:?} sent: {} | ended={} exit_code={:?} (0xC000013A = 3221225786: killed by the default ctrl handler)\ndaemon.log:\n{}",
            self.answered,
            self.service.as_ref().map(|(l, o)| (l, o.status.code())),
            self.sent,
            self.ended,
            self.exit_code,
            self.log
        )
    }
}

/// A daemon on a console of its own group, shared with a keeper, whose
/// parent (the host) has exited, as one started from a terminal that was
/// then closed. With `stop_a_service` it first starts and stops a service.
/// Then Ctrl+Break is sent into its console, aimed at its group.
#[cfg(windows)]
fn console_daemon_run(stop_a_service: bool) -> ConsoleRun {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, WaitForSingleObject, CREATE_NEW_CONSOLE, DETACHED_PROCESS,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    let s = Setup::new();
    s.write_registry(&registry(
        &s.dir.0,
        &[process("brk", 7723, "break-listen:7723")],
    ));
    let pids = s.dir.0.join("pids.txt");
    let host = std::process::Command::new(exe())
        .env(HELPER_ENV, format!("console-host:{}", pids.display()))
        .env("PORTER_HOME", s.dir.0.join("porter home"))
        .env("PORTER_PORT", "7725")
        .env("DOCKER_HOST", "tcp://127.0.0.1:1")
        .creation_flags(CREATE_NEW_CONSOLE)
        .status()
        .unwrap();
    assert!(host.success());
    let text = std::fs::read_to_string(&pids).unwrap();
    let ids: Vec<u32> = text.split(' ').map(|p| p.parse().unwrap()).collect();
    let (daemon, keeper) = (ids[0], ids[1]);
    // SAFETY: a handle to read the daemon's exit code later; closed below.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            daemon,
        )
    };
    let kill = |pid: u32| {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output();
    };
    let answered = until(|| get(7725, "/api/snapshot").is_some());
    let service = stop_a_service.then(|| {
        let _ = porter_cli(&s.dir.0, &["start", "demo/brk"]);
        let listening = until(|| is_listening(7723));
        (listening, porter_cli(&s.dir.0, &["stop", "demo/brk"]))
    });
    let report = s.dir.0.join("sent.txt");
    let _ = std::process::Command::new(exe())
        .env(
            HELPER_ENV,
            format!("send-break:{daemon}:{}", report.display()),
        )
        .creation_flags(DETACHED_PROCESS)
        .status()
        .unwrap();
    let sent = std::fs::read_to_string(&report).unwrap_or_else(|_| "no report".into());
    let ended = until(|| !is_listening(7725));
    let mut exit_code = None;
    if !handle.is_null() {
        // SAFETY: our handle; waited for at most 10 s, then closed.
        unsafe {
            if ended && WaitForSingleObject(handle, 10_000) == 0 {
                let mut code = 0u32;
                if GetExitCodeProcess(handle, &mut code) != 0 {
                    exit_code = Some(code);
                }
            }
            CloseHandle(handle);
        }
    }
    if !ended {
        kill(daemon);
    }
    kill(keeper);
    let log =
        std::fs::read_to_string(s.dir.0.join("porter home").join("daemon.log")).unwrap_or_default();
    ConsoleRun {
        answered,
        service,
        sent,
        ended,
        exit_code,
        log,
    }
}

/// Review of T12, item 3: a daemon started from a terminal whose shell has
/// exited still ends cleanly on Ctrl+Break after it stopped a service.
/// On 1015cd0 the break reached it but it died without its handler logging
/// the stop (Checks #122); since then a daemon with a console never leaves
/// it (`supervisor::windows::polite_stop`).
#[cfg(windows)]
fn windows_daemon_keeps_its_console_after_a_stop() {
    let run = console_daemon_run(true);
    let facts = run.facts();
    assert!(run.answered, "{facts}");
    let (listening, stopped) = run.service.as_ref().unwrap();
    assert!(*listening, "{facts}");
    assert_eq!(stopped.status.code(), Some(0), "{stopped:?}\n{facts}");
    assert!(
        run.sent.contains("send=true"),
        "Ctrl+Break reached the daemon's console: {facts}"
    );
    assert!(run.ended, "the daemon ended on Ctrl+Break: {facts}");
    assert!(
        run.log.contains("stopped"),
        "a clean stop, not a kill: {facts}"
    );
    assert_eq!(run.exit_code, Some(0), "{facts}");
}

/// The control for the test above: the same daemon, no service stopped.
/// If this one fails too, Ctrl+Break handling itself is at fault, not what
/// a stop does to the console.
#[cfg(windows)]
fn windows_daemon_ends_cleanly_on_ctrl_break() {
    let run = console_daemon_run(false);
    let facts = run.facts();
    assert!(run.answered, "{facts}");
    assert!(run.sent.contains("send=true"), "{facts}");
    assert!(run.ended, "{facts}");
    assert!(run.log.contains("Ctrl+Break received: stopping"), "{facts}");
    assert!(run.log.contains("stopped"), "{facts}");
    assert_eq!(run.exit_code, Some(0), "{facts}");
}

/// Measurement for the root cause of Checks #122, printed as MEASURED
/// lines: does a tokio Ctrl+Break listener still get the event after its
/// process left its console, attached to another and came back (what
/// `polite_stop` did on 1015cd0)? `stay` is the control. Exit 0: the
/// listener got it; 0xC000013A: the default handler ended the process; 2:
/// nothing arrived in 20 s. It asserts nothing: the tests above hold the
/// daemon's behaviour.
#[cfg(windows)]
fn windows_ctrl_break_after_a_console_switch_measurement() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_CONSOLE, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };
    let dir = Dir::new();
    for mode in ["stay", "switch"] {
        let file = dir.0.join(format!("{mode}.txt"));
        let mut child = std::process::Command::new(exe())
            .env(HELPER_ENV, format!("ctrl-dance:{mode}:{}", file.display()))
            .creation_flags(CREATE_NEW_CONSOLE | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .unwrap();
        let ready = until(|| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("ready")));
        let report = dir.0.join(format!("{mode}-sent.txt"));
        let _ = std::process::Command::new(exe())
            .env(
                HELPER_ENV,
                format!("send-break:{}:{}", child.id(), report.display()),
            )
            .creation_flags(DETACHED_PROCESS)
            .status();
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut status = None;
        while Instant::now() < deadline {
            if let Ok(Some(s)) = child.try_wait() {
                status = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if status.is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        let _ = writeln!(
            std::io::stderr(),
            "MEASURED ctrl_break_after_console_switch: {} ready={ready} sent: {} | exit={:?}",
            std::fs::read_to_string(&file).unwrap_or_default().trim(),
            std::fs::read_to_string(&report).unwrap_or_default(),
            status.and_then(|s| s.code()).map(|c| c as u32),
        );
    }
}

/// `porter <args>` against the daemon of `dir` on 7725.
#[cfg(windows)]
fn porter_cli(dir: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_porter"))
        .args(args)
        .env("PORTER_HOME", dir.join("porter home"))
        .env("PORTER_PORT", "7725")
        .output()
        .unwrap()
}

/// Spec open question 4: a daemon with no console (a logon task's, once it
/// has left the console made for it) stops a service gracefully, and the
/// service has no console window. Before T12 the CTRL_BREAK failed, the
/// stop ended in TerminateJobObject after 5 s, and every service opened a
/// console window of its own (windows_console spike, Checks #116).
#[cfg(windows)]
fn windows_stop_is_graceful_and_windowless_without_a_console() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;
    let s = Setup::new();
    s.write_registry(&registry(
        &s.dir.0,
        &[process("brk", 7723, "break-listen:7723")],
    ));
    let mut daemon = porter_daemon(&s.dir.0, 7725)
        .creation_flags(DETACHED_PROCESS)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let answered = until(|| get(7725, "/api/snapshot").is_some());
    let started = porter_cli(&s.dir.0, &["start", "demo/brk"]);
    let listening = until(|| is_listening(7723));
    let begun = Instant::now();
    let stopped = porter_cli(&s.dir.0, &["stop", "demo/brk"]);
    let took = begun.elapsed();
    let _ = daemon.kill();
    let _ = daemon.wait();
    let log =
        std::fs::read_to_string(s.paths().logs.join("demo").join("brk.log")).unwrap_or_default();
    assert!(answered && listening, "{started:?}\n{log}");
    assert_eq!(stopped.status.code(), Some(0), "{stopped:?}");
    assert!(log.contains("console_window=false"), "no window: {log}");
    assert!(log.contains("graceful"), "CTRL_BREAK reached it: {log}");
    assert!(
        took < Duration::from_secs(3),
        "no 5 s forced stop: {took:?}"
    );
}

/// A logon task gives the daemon a console of its own, with a window on
/// the user's desktop (spike: console_window=true under InteractiveToken).
/// A daemon that is the only process on its console leaves it.
#[cfg(windows)]
fn windows_daemon_leaves_a_console_made_for_it() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;
    let s = Setup::new();
    let mut daemon = porter_daemon(&s.dir.0, 7725)
        .creation_flags(CREATE_NEW_CONSOLE)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let answered = until(|| get(7725, "/api/snapshot").is_some());
    let _ = daemon.kill();
    let _ = daemon.wait();
    let log =
        std::fs::read_to_string(s.dir.0.join("porter home").join("daemon.log")).unwrap_or_default();
    assert!(answered, "{log}");
    assert!(
        log.contains("left the console window it was started with"),
        "{log}"
    );
}

fn daemon_run_without_registry_serves_error_snapshot() {
    let s = Setup::new();
    let mut child = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    let mut snapshot = None;
    let found = until(|| {
        snapshot = get(7725, "/api/snapshot").filter(|(status, _)| *status == 200);
        snapshot.is_some()
    });
    let alive = child.try_wait().unwrap().is_none();
    terminate(&mut child);
    let status = wait_exit(&mut child, Duration::from_secs(20));
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(found, "it serves without a registry");
    assert!(alive, "and does not exit");
    let (_, body) = snapshot.unwrap();
    let snap: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(snap["registry"]["ok"], false, "{body}");
    let message = snap["registry"]["errors"][0]["message"].as_str().unwrap();
    assert!(message.contains("porter adopt"), "{message}");
    assert!(message.contains("porter migrate"), "{message}");
    #[cfg(unix)]
    assert!(
        status.is_some_and(|s| s.success()),
        "SIGTERM ends it cleanly: {status:?}"
    );
    assert!(until(|| !is_listening(7725)), "the port is released");
}

/// One POST from the panel (with `X-Porter: 1`): (status, body).
fn post_to(port: u16, path: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .ok()?;
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Porter: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    let status = text.split_whitespace().nth(1)?.parse().ok()?;
    let body = text.split_once("\r\n\r\n")?.1.to_string();
    Some((status, body))
}

fn daemon_run_says_which_services_it_re_adopted() {
    let s = Setup::new();
    s.write_registry(&registry(&s.dir.0, &[process("web", 7722, "listen:7722")]));
    let stop_all = |child: &mut std::process::Child| {
        terminate(child);
        if wait_exit(child, Duration::from_secs(20)).is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
    };
    let mut first = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    assert!(
        until(|| get(7725, "/api/snapshot").is_some()),
        "the first daemon serves"
    );
    let started = post_to(7725, "/api/start?key=demo/web");
    assert!(
        started
            .as_ref()
            .is_some_and(|(_, b)| b.contains(r#""ok":true"#)),
        "{started:?}"
    );
    stop_all(&mut first);
    assert!(is_listening(7722), "the service outlives the daemon");

    let err_file = s.dir.0.join("second.err");
    let mut second = porter_daemon(&s.dir.0, 7725)
        .stderr(std::fs::File::create(&err_file).unwrap())
        .spawn()
        .unwrap();
    let served = until(|| get(7725, "/api/snapshot").is_some());
    let stopped = post_to(7725, "/api/stop?key=demo/web");
    stop_all(&mut second);
    assert!(served, "the second daemon serves");
    let stderr = std::fs::read_to_string(&err_file).unwrap();
    assert!(stderr.contains("re-adopted demo/web"), "{stderr}");
    assert!(
        stopped
            .as_ref()
            .is_some_and(|(_, b)| b.contains(r#""ok":true"#)),
        "a re-adopted service is its own again: {stopped:?}"
    );
    assert!(until(|| !is_listening(7722)), "and it stopped");
}

/// Kills the `graceful-listen` grandchild when a test ends, also on a
/// panic before its stop: it holds 7722 for up to 30 s, longer than the next
/// test waits for the port. Only a process that listens on 7722 right now
/// under the PID the grandchild printed is killed, so a reused PID is never
/// hit.
struct GrandchildOnDrop(PathBuf);

impl Drop for GrandchildOnDrop {
    fn drop(&mut self) {
        let Some(pid) = std::fs::read_to_string(&self.0).ok().and_then(|log| {
            log.split("grandchild=")
                .nth(1)?
                .lines()
                .next()?
                .trim()
                .parse::<u32>()
                .ok()
        }) else {
            return;
        };
        let Ok(mut discovery) = porter::daemon::discovery::Discovery::new() else {
            return;
        };
        let (listeners, _) = discovery.refresh();
        if !listeners.iter().any(|l| l.port == 7722 && l.pid == pid) {
            return;
        }
        #[cfg(unix)]
        // SAFETY: a signal to a process of this test, checked just above.
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .output();
        }
        until(|| !is_listening(7722));
    }
}

/// What the second daemon finds at its start (POR-36).
#[derive(Clone, Copy, PartialEq)]
enum AtRestart {
    /// `state.json` with the saved port, the registry valid.
    Saved,
    /// `state.json` without the port, as a daemon before POR-36 wrote it:
    /// the port comes from the registry, read before the daemon adopts.
    OlderState,
    /// `state.json` with the saved port, the registry broken by an edit:
    /// only the saved port is known at re-adoption. The edit is undone once
    /// the daemon serves, so `stop` finds the key.
    InvalidRegistry,
}

/// POR-36: a service re-adopted by a restarted `porter daemon run` keeps its
/// port, so `stop` waits until the port is free, not only until the PID is
/// gone. The service's wrapper dies at once on the polite stop; its child
/// holds the port 1.5 s more and then closes it. A daemon that lost the
/// port returned as soon as the wrapper died and killed the child by force
/// in the middle of its graceful close.
///
/// Two oracles. On every OS `stop` takes at least the child's 1.5 s: with
/// the port known it waits for the child's graceful close, or for the 5 s
/// grace and a forced stop when the polite one does not reach the child;
/// without it, it returns at once. A free port after `stop` proves nothing:
/// the forced stop frees it as well. On unix the child's log line also
/// proves it closed gracefully; whether a Ctrl+Break reaches the grandchild
/// on Windows is printed as a MEASURED line.
fn readopted_stop_waits_for_the_port(at_restart: AtRestart) {
    let s = Setup::new();
    let valid = registry(
        &s.dir.0,
        &[process("web", 7722, "graceful-group:7722:1500")],
    );
    s.write_registry(&valid);
    let log = s.paths().logs.join("demo").join("web.log");
    let _grandchild = GrandchildOnDrop(log.clone());
    let stop_daemon = |child: &mut std::process::Child| {
        terminate(child);
        if wait_exit(child, Duration::from_secs(20)).is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
    };
    let mut first = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    assert!(until(|| get(7725, "/api/snapshot").is_some()));
    let started = post_to(7725, "/api/start?key=demo/web");
    stop_daemon(&mut first);
    assert!(
        started
            .as_ref()
            .is_some_and(|(_, b)| b.contains(r#""ok":true"#)),
        "{started:?}"
    );
    assert!(
        until(|| is_listening(7722)),
        "the service outlives the daemon"
    );
    let state = s.paths().state;
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(
        saved["demo/web"]["port"], 7722,
        "the port is saved: {saved}"
    );
    match at_restart {
        AtRestart::Saved => {}
        AtRestart::OlderState => {
            let mut root = saved.clone();
            for entry in root.as_object_mut().unwrap().values_mut() {
                entry.as_object_mut().unwrap().remove("port");
            }
            std::fs::write(&state, root.to_string()).unwrap();
        }
        // A broken edit: a flow sequence never closed.
        AtRestart::InvalidRegistry => s.write_registry(&format!("{valid}broken: [\n")),
    }

    let mut second = porter_daemon(&s.dir.0, 7725).spawn().unwrap();
    let served = until(|| get(7725, "/api/snapshot").is_some());
    if at_restart == AtRestart::InvalidRegistry {
        let snapshot = get(7725, "/api/snapshot").map(|(_, body)| body);
        assert!(
            snapshot
                .as_deref()
                .is_some_and(|b| b.contains(r#""ok":false"#)),
            "the daemon started on the broken registry: {snapshot:?}"
        );
        s.write_registry(&valid);
    }
    let asked_at = Instant::now();
    let stopped = post_to(7725, "/api/stop?key=demo/web");
    let took = asked_at.elapsed();
    let free_at_once = !is_listening(7722);
    stop_daemon(&mut second);
    // Whatever happened above, nothing is left on the port for the next test.
    let freed = until(|| !is_listening(7722));
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = writeln!(
        std::io::stderr(),
        "MEASURED the polite stop ({}) reaches a re-adopted service's grandchild: {}",
        if cfg!(windows) {
            "ctrl-break"
        } else {
            "SIGTERM"
        },
        if text.contains("\nasked") {
            "yes"
        } else {
            "no"
        }
    );
    assert!(served, "the second daemon serves");
    assert!(
        stopped
            .as_ref()
            .is_some_and(|(_, b)| b.contains(r#""ok":true"#)),
        "{stopped:?}"
    );
    assert!(freed);
    assert!(free_at_once, "stop answered only once the port was free");
    assert!(
        took >= Duration::from_millis(1400),
        "stop waited for the child's 1.5 s close, took {took:?}:\n{text}"
    );
    // On unix the child's own line proves it closed gracefully.
    #[cfg(unix)]
    assert!(
        text.contains("closed gracefully"),
        "the child was not killed in its graceful close:\n{text}"
    );
}

fn readopted_service_is_stopped_once_its_port_is_free() {
    readopted_stop_waits_for_the_port(AtRestart::Saved);
}

fn readopted_service_from_an_older_state_is_stopped_once_its_port_is_free() {
    readopted_stop_waits_for_the_port(AtRestart::OlderState);
}

fn readopted_service_on_an_invalid_registry_is_stopped_once_its_port_is_free() {
    readopted_stop_waits_for_the_port(AtRestart::InvalidRegistry);
}

fn panel_edits_go_through_the_writer() {
    let s = Setup::new();
    s.write_registry(&registry(
        &s.dir.0,
        &["{ port: 7722, id: web, kind: reserved }".to_string()],
    ));
    let daemon = s.daemon();
    daemon.tick();
    let param = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let r = daemon.edit(
        "service",
        &param(&[("key", "demo/web"), ("title", "Front end")]),
    );
    assert_eq!(r["ok"], true, "{r}");
    let published: Value = serde_json::from_str(&daemon.hub().current().unwrap()).unwrap();
    let web = published["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["key"] == "demo/web")
        .unwrap();
    assert_eq!(
        web["title"], "Front end",
        "published before the answer, without waiting for a tick"
    );
    let r = daemon.edit(
        "activity",
        &param(&[
            ("project", "demo"),
            ("id", "demo-day"),
            ("title", "Demo day"),
        ]),
    );
    assert_eq!(r["ok"], true, "{r}");
    let text = std::fs::read_to_string(s.paths().registry).unwrap();
    assert!(text.contains("demo-day"), "{text}");
    assert!(
        text.contains(&porter::clock::today()),
        "opened today: {text}"
    );
    let r = daemon.edit("service", &param(&[("key", "demo/nope"), ("title", "x")]));
    assert_eq!(r["ok"], false, "an unknown service is refused: {r}");
    let r = daemon.edit("service", &param(&[("key", "demo/web"), ("port", "7799")]));
    assert_eq!(
        r["ok"], false,
        "a port outside the block breaks a rule: {r}"
    );
    let after = std::fs::read_to_string(s.paths().registry).unwrap();
    assert_eq!(after, text, "a refused edit leaves the file as it was");
}

/// The panel's release refuses while a port of the activity is listening,
/// with the CLI's words, and leaves the file as it was; once the port is
/// free it releases (spec §5, `porter release`; T15 review).
fn panel_release_refuses_while_a_port_listens() {
    let s = Setup::new();
    let mut text = registry(
        &s.dir.0,
        &["{ port: 7722, id: web, kind: reserved }".to_string()],
    );
    text.push_str(
        "    activities:\n      - id: stand\n        title: A stand\n        opened: \"2026-12-01\"\n        services:\n          - { port: 7723, id: stand-web, kind: reserved }\n",
    );
    s.write_registry(&text);
    let daemon = s.daemon();
    daemon.tick();
    let release = || {
        daemon.edit(
            "release",
            &[
                ("project".to_string(), "demo".to_string()),
                ("activity".to_string(), "stand".to_string()),
            ],
        )
    };
    // A listener that accepts, so a probe never waits in its queue.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 7723)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let accepting = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((conn, _)) => drop(conn),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        })
    };
    let r = release();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    accepting.join().unwrap();
    assert_eq!(r["ok"], false, "refused while 7723 listens: {r}");
    assert_eq!(
        r["error"],
        porter::strings::cli::release_listening("7723"),
        "the CLI's words: {r}"
    );
    let after = std::fs::read_to_string(s.paths().registry).unwrap();
    assert_eq!(after, text, "a refused release leaves the file as it was");
    assert!(until(|| !is_listening(7723)));
    let r = release();
    assert_eq!(r["ok"], true, "released once the port is free: {r}");
    let text = std::fs::read_to_string(s.paths().registry).unwrap();
    assert!(text.contains("archive"), "{text}");
}

/// The role of a helper process, from `PORTER_T11_HELPER`; ends within 30 s.
fn helper(role: &str) {
    #[cfg(windows)]
    if windows_helper(role) {
        return;
    }
    let parts: Vec<&str> = role.split(':').collect();
    let linger = Duration::from_secs(30);
    // Accepts and drops every connection, as a real server does: probes
    // must not pile up in the accept queue (helper_keeps_answering_probes).
    let listen = |p: &str| {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, p.parse::<u16>().unwrap())).unwrap();
        let accepting = server.try_clone().unwrap();
        std::thread::spawn(move || {
            for connection in accepting.incoming() {
                drop(connection);
            }
        });
        server
    };
    match parts[0] {
        "listen" => {
            let _server = listen(parts[1]);
            std::thread::sleep(linger);
        }
        // A service that stops gracefully on CTRL_BREAK and says whether it
        // has a console window (Windows; elsewhere it only listens).
        "break-listen" => {
            #[cfg(windows)]
            unsafe {
                use windows_sys::Win32::System::Console::{
                    GetConsoleWindow, SetConsoleCtrlHandler,
                };
                unsafe extern "system" fn on_ctrl(_kind: u32) -> windows_sys::core::BOOL {
                    println!("graceful");
                    let _ = std::io::stdout().flush();
                    std::process::exit(0);
                }
                SetConsoleCtrlHandler(Some(on_ctrl), 1);
                println!("console_window={}", !GetConsoleWindow().is_null());
            }
            let _server = listen(parts[1]);
            std::thread::sleep(linger);
        }
        "cwd-listen" => {
            println!("cwd={}", std::env::current_dir().unwrap().display());
            let _server = listen(parts[1]);
            std::thread::sleep(linger);
        }
        // A wrapper (npm) whose child (node) holds the port and closes it
        // gracefully: the wrapper dies at once on a polite stop, its child
        // keeps the port for `ms` more (POR-36).
        "graceful-group" => {
            let mut child = std::process::Command::new(exe())
                .env(
                    HELPER_ENV,
                    format!("graceful-listen:{}:{}", parts[1], parts[2]),
                )
                .spawn()
                .unwrap();
            let _ = child.wait();
        }
        "graceful-listen" => {
            static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            #[cfg(unix)]
            {
                extern "C" fn on_term(_: libc::c_int) {
                    ASKED.store(true, Ordering::SeqCst);
                }
                // SAFETY: the handler only stores to an atomic.
                unsafe {
                    libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t);
                }
            }
            #[cfg(windows)]
            {
                unsafe extern "system" fn on_ctrl(_kind: u32) -> windows_sys::core::BOOL {
                    ASKED.store(true, Ordering::SeqCst);
                    1
                }
                // SAFETY: the handler only stores to an atomic.
                unsafe {
                    windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
                }
            }
            let say = |text: String| {
                println!("{text}");
                let _ = std::io::stdout().flush();
            };
            let server = listen(parts[1]);
            // After the bind: a guard that finds this PID on the port kills it.
            say(format!("grandchild={}", std::process::id()));
            let started = Instant::now();
            while !ASKED.load(Ordering::SeqCst) && started.elapsed() < linger {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !ASKED.load(Ordering::SeqCst) {
                std::process::exit(0);
            }
            // The polite stop reached this process (the MEASURED line).
            say("asked".into());
            std::thread::sleep(Duration::from_millis(parts[2].parse().unwrap()));
            // Said before the port closes: whoever sees it free sees the line.
            say("closed gracefully".into());
            drop(server);
            std::process::exit(0);
        }
        "crash" => {
            eprintln!("Error: boom");
            std::process::exit(3);
        }
        "crash-later" => {
            std::thread::sleep(Duration::from_millis(parts[1].parse().unwrap()));
            eprintln!("Error: boom");
            std::process::exit(3);
        }
        other => panic!("unknown helper role {other}"),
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
            "helper_keeps_answering_probes",
            helper_keeps_answering_probes,
        ),
        (
            "event_stream_keeps_what_came_with_the_snapshot",
            event_stream_keeps_what_came_with_the_snapshot,
        ),
        (
            "daemon_without_registry_serves_error_snapshot",
            daemon_without_registry_serves_error_snapshot,
        ),
        (
            "invalid_edit_keeps_last_valid_and_reports_line",
            invalid_edit_keeps_last_valid_and_reports_line,
        ),
        (
            "start_and_stop_see_a_service_added_a_moment_ago",
            start_and_stop_see_a_service_added_a_moment_ago,
        ),
        (
            "a_lookup_does_not_wait_for_a_slow_tick",
            a_lookup_does_not_wait_for_a_slow_tick,
        ),
        (
            "start_runs_in_the_project_folder_and_stop_frees_the_port",
            start_runs_in_the_project_folder_and_stop_frees_the_port,
        ),
        (
            "child_exit_reported_without_waiting_tick",
            child_exit_reported_without_waiting_tick,
        ),
        ("logs_only_registry_keys", logs_only_registry_keys),
        (
            "stop_foreign_only_targets_from_the_snapshot",
            stop_foreign_only_targets_from_the_snapshot,
        ),
        (
            "slow_sse_client_does_not_block_the_tick",
            slow_sse_client_does_not_block_the_tick,
        ),
        (
            "metrics_only_while_ui_connected",
            metrics_only_while_ui_connected,
        ),
        (
            "docker_stats_and_logs_only_while_ui_connected",
            docker_stats_and_logs_only_while_ui_connected,
        ),
        (
            "docker_services_start_through_docker",
            docker_services_start_through_docker,
        ),
        (
            "first_tick_knows_the_containers",
            first_tick_knows_the_containers,
        ),
        (
            "docker_log_tail_ends_for_a_chatty_container",
            docker_log_tail_ends_for_a_chatty_container,
        ),
        (
            "docker_log_stream_has_no_duplicate_lines",
            docker_log_stream_has_no_duplicate_lines,
        ),
        (
            "docker_log_tail_up_to_5000_lines",
            docker_log_tail_up_to_5000_lines,
        ),
        (
            "docker_log_tail_gives_up_on_a_silent_engine",
            docker_log_tail_gives_up_on_a_silent_engine,
        ),
        (
            "docker_log_lines_printed_between_tail_and_follow_arrive_once",
            docker_log_lines_printed_between_tail_and_follow_arrive_once,
        ),
        (
            "docker_log_lines_stamped_like_the_last_tail_line_arrive_once",
            docker_log_lines_stamped_like_the_last_tail_line_arrive_once,
        ),
        (
            "docker_log_lines_printed_after_an_empty_tail_arrive",
            docker_log_lines_printed_after_an_empty_tail_arrive,
        ),
        (
            "docker_log_backlog_cut_by_the_tail_deadline_comes_through_the_follow",
            docker_log_backlog_cut_by_the_tail_deadline_comes_through_the_follow,
        ),
        (
            "docker_follow_log_alone_has_no_gap_either",
            docker_follow_log_alone_has_no_gap_either,
        ),
        (
            "daemon_refuses_taken_port_with_holder",
            daemon_refuses_taken_port_with_holder,
        ),
        #[cfg(unix)]
        (
            "daemon_handles_sigterm_as_soon_as_its_port_accepts",
            daemon_handles_sigterm_as_soon_as_its_port_accepts,
        ),
        (
            "daemon_writes_its_messages_to_daemon_log",
            daemon_writes_its_messages_to_daemon_log,
        ),
        #[cfg(windows)]
        (
            "windows_stop_is_graceful_and_windowless_without_a_console",
            windows_stop_is_graceful_and_windowless_without_a_console,
        ),
        #[cfg(windows)]
        (
            "windows_daemon_keeps_its_console_after_a_stop",
            windows_daemon_keeps_its_console_after_a_stop,
        ),
        #[cfg(windows)]
        (
            "windows_daemon_ends_cleanly_on_ctrl_break",
            windows_daemon_ends_cleanly_on_ctrl_break,
        ),
        #[cfg(windows)]
        (
            "windows_ctrl_break_after_a_console_switch_measurement",
            windows_ctrl_break_after_a_console_switch_measurement,
        ),
        #[cfg(windows)]
        (
            "windows_daemon_leaves_a_console_made_for_it",
            windows_daemon_leaves_a_console_made_for_it,
        ),
        (
            "daemon_logs_its_start_before_it_answers",
            daemon_logs_its_start_before_it_answers,
        ),
        (
            "daemon_run_without_registry_serves_error_snapshot",
            daemon_run_without_registry_serves_error_snapshot,
        ),
        (
            "daemon_run_says_which_services_it_re_adopted",
            daemon_run_says_which_services_it_re_adopted,
        ),
        (
            "readopted_service_is_stopped_once_its_port_is_free",
            readopted_service_is_stopped_once_its_port_is_free,
        ),
        (
            "readopted_service_from_an_older_state_is_stopped_once_its_port_is_free",
            readopted_service_from_an_older_state_is_stopped_once_its_port_is_free,
        ),
        (
            "readopted_service_on_an_invalid_registry_is_stopped_once_its_port_is_free",
            readopted_service_on_an_invalid_registry_is_stopped_once_its_port_is_free,
        ),
        (
            "panel_edits_go_through_the_writer",
            panel_edits_go_through_the_writer,
        ),
        (
            "panel_release_refuses_while_a_port_listens",
            panel_release_refuses_while_a_port_listens,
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
        println!(
            "test {name} ... {} ({:.1} s)",
            if ok { "ok" } else { "FAILED" },
            started.elapsed().as_secs_f32()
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
