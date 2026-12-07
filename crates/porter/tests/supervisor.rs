//! The supervisor on live processes (plan T9, v0.1 §6.2): no mocks, ports
//! 7722–7725 only. Every service is this test binary started again in a
//! helper role (`helper` below), so the tests need no Node or shell on the
//! machine. The tests share four ports, so they run one at a time.
//!
//! This binary has its own small runner (`harness = false`): with the
//! standard harness, a helper would print the harness's own lines into the
//! service log, where they would pass for the service's output. `cargo test
//! --test supervisor -- <part of a name>` runs the matching tests only.
//!
//! Run under the machine-wide port lock (AGENTS.md):
//! `lockf -k ~/.cache/porter-test-ports.lock cargo test --test supervisor`.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use porter::daemon::login_env::Env;
use porter::daemon::state::{Saved, State};
use porter::daemon::supervisor::{
    ChildExit, Config, Launch, Scope, Spec, StartError, Status, StopError, Supervisor, Target,
};
use porter::net::is_listening;

const HELPER_ENV: &str = "PORTER_T9_HELPER";
/// For the `daemon` helper: the setup folder and the service's role.
const DIR_ENV: &str = "PORTER_T9_DIR";
const ROLE_ENV: &str = "PORTER_T9_ROLE";

/// One test at a time: they share the four test ports. Each starts with
/// the ports free; a helper left over from an earlier run (they end by
/// themselves within 30 s) would otherwise answer on a port and make a
/// test pass or fail for the wrong reason.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let deadline = Instant::now() + Duration::from_secs(35);
    while TEST_PORTS.iter().any(|p| is_listening(*p)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    let taken: Vec<u16> = TEST_PORTS
        .into_iter()
        .filter(|p| is_listening(*p))
        .collect();
    assert!(
        taken.is_empty(),
        "test ports {taken:?} are taken before the test started"
    );
    guard
}

const TEST_PORTS: [u16; 4] = [7722, 7723, 7724, 7725];

/// Waits up to 10 s for `cond`.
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

/// A temp folder with a space and Cyrillic in its name, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "porter sup Анна-{}-{}",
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

/// The command that runs this test binary as a helper; the role goes in
/// the service's environment.
fn helper_cmd() -> Vec<String> {
    vec![std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned()]
}

fn launch(port: u16, role: &str, cwd: &Path) -> Spec {
    Spec::Process(Launch {
        port,
        cmd: helper_cmd(),
        cwd: cwd.to_path_buf(),
        env: vec![(HELPER_ENV.into(), role.into())],
    })
}

/// A supervisor over a made-up registry of `(key, spec)` pairs.
struct Setup {
    dir: TempDir,
    specs: Arc<Mutex<Vec<(String, Spec)>>>,
    exits: Arc<Mutex<Vec<ChildExit>>>,
}

impl Setup {
    fn new() -> Setup {
        Setup {
            dir: TempDir::new(),
            specs: Arc::default(),
            exits: Arc::default(),
        }
    }

    fn add(&self, key: &str, spec: Spec) {
        self.specs.lock().unwrap().push((key.into(), spec));
    }

    fn role(&self, key: &str, port: u16, role: &str) {
        self.add(key, launch(port, role, &self.dir.0));
    }

    fn state(&self) -> PathBuf {
        self.dir.0.join("state.json")
    }

    fn config(&self) -> Config {
        let specs = self.specs.clone();
        let env: Env = std::env::vars().collect();
        let mut config = Config::new(self.dir.0.join("logs dir"), self.state(), env, move |key| {
            specs
                .lock()
                .unwrap()
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, s)| s.clone())
        });
        let exits = self.exits.clone();
        config.on_child_exit = Box::new(move |e| exits.lock().unwrap().push(e));
        config
    }

    fn supervisor(&self) -> Supervisor {
        Supervisor::new(self.config())
    }

    fn log(&self, key: &str) -> PathBuf {
        let (project, service) = key.split_once('/').unwrap();
        self.dir
            .0
            .join("logs dir")
            .join(project)
            .join(format!("{service}.log"))
    }
}

/// Stops the listed services when a test ends, even on a failed assert.
struct StopOnDrop<'a>(&'a Supervisor, Vec<&'static str>);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        for key in &self.1 {
            let _ = self.0.stop(key);
        }
    }
}

/// Kills a PID when a test ends, even on a failed assert: for a process
/// that left the service's group, which a stop does not reach.
#[cfg(unix)]
struct KillOnDrop(u32);

#[cfg(unix)]
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if alive(self.0) {
            kill_pid(self.0);
        }
    }
}

/// A helper process the test itself starts (not through the supervisor).
struct Own(Child);

impl Own {
    fn spawn(role: &str, configure: impl FnOnce(&mut Command)) -> (Own, String) {
        let mut cmd = Command::new(&helper_cmd()[0]);
        cmd.args(&helper_cmd()[1..])
            .env(HELPER_ENV, role)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure(&mut cmd);
        let mut child = cmd.spawn().expect("start helper");
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while out.read_line(&mut line).unwrap_or(0) > 0 {
            if let Some(at) = line.find("pid=") {
                let line = line[at..].trim().to_string();
                return (Own(child), line);
            }
            line.clear();
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("helper {role} printed no pid");
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start time mark of a live process, as discovery reads it.
fn start_time(pid: u32) -> u64 {
    porter::daemon::discovery::start_time_of(pid).expect("process alive")
}

fn alive(pid: u32) -> bool {
    let mut sys = sysinfo::System::new().unwrap();
    let pid = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    sys.process(pid).is_some_and(|p| {
        !matches!(
            p.status(),
            sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
        )
    })
}

fn stop_frees_port_held_by_grandchild() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "wrapper:7722");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/web"]);
    sup.start("demo/web").expect("start");
    assert!(until(|| is_listening(7722)), "the grandchild listens");
    assert_eq!(sup.stop("demo/web"), Ok(()));
    assert!(!is_listening(7722), "the grandchild is gone with the group");
    assert!(matches!(sup.status("demo/web"), Some(Status::Exited(e)) if e.by_us));
}

fn owner_of_recognises_the_grandchild() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "wrapper:7722");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/web"]);
    sup.start("demo/web").unwrap();
    let mut discovery = porter::daemon::discovery::Discovery::new().unwrap();
    let mut found = None;
    assert!(until(|| {
        let (listeners, table) = discovery.refresh();
        found = listeners
            .iter()
            .find(|l| l.port == 7722)
            .and_then(|l| table.get(l.pid).cloned());
        found.is_some()
    }));
    let grandchild = found.unwrap();
    assert_eq!(sup.owner_of(&grandchild).as_deref(), Some("demo/web"));
    let me = porter::daemon::discovery::ProcessInfo {
        pid: std::process::id(),
        ..grandchild.clone()
    };
    #[cfg(unix)]
    let me = porter::daemon::discovery::ProcessInfo {
        pgid: Some(unsafe { libc::getpgid(0) } as u32),
        ..me
    };
    assert_eq!(sup.owner_of(&me), None, "the test process is not a service");
}

/// `serial()` and the supervisor's port check connect to the port. A
/// helper that never accepted kept every probe in its accept queue until it
/// was full; then a probe timed out and a port held by a leftover looked
/// free, so one failed test cascaded into the next (T11, full matrix on
/// Windows). The helper accepts and drops connections.
fn helper_keeps_answering_probes() {
    let _serial = serial();
    let (helper, _) = Own::spawn("listen:7722", |_| {});
    let listening = until(|| is_listening(7722));
    let missed = (0..300).filter(|_| !is_listening(7722)).count();
    drop(helper);
    assert!(listening);
    assert_eq!(missed, 0, "{missed} of 300 probes missed a live helper");
    assert!(until(|| !is_listening(7722)));
}

fn daemon_restart_readopts_running_service_and_log_keeps_growing() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/api", 7722, "chatty:7722");
    let first = s.supervisor();
    let first_stop = StopOnDrop(&first, vec!["demo/api"]);
    first.start("demo/api").unwrap();
    assert!(until(|| is_listening(7722)));
    // The daemon goes away; the service keeps running (no stop on this drop).
    std::mem::forget(first_stop);
    drop(first);
    let second = s.supervisor();
    let _stop = StopOnDrop(&second, vec!["demo/api"]);
    let (adopted, broken) = second.adopt();
    assert_eq!(adopted, vec!["demo/api".to_string()]);
    assert_eq!(broken, None);
    let log = s.log("demo/api");
    let before = std::fs::metadata(&log).unwrap().len();
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        std::fs::metadata(&log).unwrap().len() > before,
        "the log keeps growing (no EPIPE)"
    );
    assert_eq!(second.status("demo/api"), Some(Status::Running));
    assert_eq!(second.stop("demo/api"), Ok(()));
    assert!(!is_listening(7722));
}

fn foreign_start_time_not_adopted() {
    let _serial = serial();
    let s = Setup::new();
    // A live process that leads its own group, like a service Porter would
    // have started, now under a PID that state.json saved with another
    // start time: the PID was reused.
    let (stranger, _) = Own::spawn("listen:7723", |c| {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        let _ = c;
    });
    let pid = stranger.pid();
    assert!(until(|| is_listening(7723)));
    let mut state = State::default();
    state.services.insert(
        "demo/x".into(),
        Saved {
            pid,
            start_time: start_time(pid) - 100,
            log: s.dir.0.join("x.log"),
            port: None,
            job: None,
        },
    );
    state.save(&s.state()).unwrap();
    s.role("demo/x", 7723, "listen:7723");
    let sup = s.supervisor();
    assert_eq!(sup.adopt(), (Vec::new(), None));
    assert!(
        State::load(&s.state()).0.services.is_empty(),
        "the stale entry is dropped"
    );
    assert_eq!(
        sup.stop("demo/x"),
        Err(StopError::NotOurs),
        "never signalled"
    );
    assert!(alive(pid) && is_listening(7723), "the stranger runs on");
}

fn broken_state_is_set_aside_and_the_daemon_starts_empty() {
    let _serial = serial();
    let s = Setup::new();
    std::fs::write(s.state(), "{ half a file").unwrap();
    let (adopted, broken) = s.supervisor().adopt();
    assert!(adopted.is_empty());
    assert!(broken.is_some(), "reported");
    assert!(s.dir.0.join("state.json.bad").exists());
}

#[cfg(unix)]
fn stop_foreign_in_parent_group_kills_only_it() {
    use std::os::unix::process::CommandExt;
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    // A group leader (an agent, a shell) starts the foreign server inside
    // its own group: the server's pgid is not its pid.
    let (parent, line) = Own::spawn("parent-of:7723", |c| {
        c.process_group(0);
    });
    let child: u32 = line.split("child=").nth(1).unwrap().trim().parse().unwrap();
    assert!(until(|| is_listening(7723)));
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid: child,
            start_time: start_time(child)
        }),
        Ok(Scope::Process)
    );
    assert!(until(|| !alive(child)), "the server is gone");
    assert!(alive(parent.pid()), "its parent's group was not signalled");
}

#[cfg(unix)]
fn stop_foreign_group_when_leader() {
    use std::os::unix::process::CommandExt;
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    // A foreign wrapper leads its group; its child holds the port.
    let (leader, _) = Own::spawn("wrapper-print:7723", |c| {
        c.process_group(0);
    });
    assert!(until(|| is_listening(7723)));
    let pid = leader.pid();
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid,
            start_time: start_time(pid)
        }),
        Ok(Scope::Group)
    );
    assert!(until(|| !is_listening(7723)), "the whole group is gone");
}

fn stop_foreign_refuses_a_reused_pid() {
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    let (other, _) = Own::spawn("listen:7723", |_| {});
    let pid = other.pid();
    assert!(until(|| is_listening(7723)));
    // The snapshot's start time belongs to a process that had this PID before.
    let stale = start_time(pid) - 100;
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid,
            start_time: stale
        }),
        Err(StopError::NotTheSameProcess)
    );
    assert!(alive(pid), "nothing was signalled");
}

fn stop_foreign_of_a_gone_process_is_done() {
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    let (gone, _) = Own::spawn("listen:7723", |_| {});
    let (pid, start) = (gone.pid(), start_time(gone.pid()));
    drop(gone);
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid,
            start_time: start
        }),
        Ok(Scope::AlreadyGone)
    );
}

/// POR-38: Windows keeps an exited process in the process list, with its
/// creation time, while any handle to it is open, and `TerminateProcess`
/// on it fails with "access denied". The test holds the handle itself
/// (the `Child`), so the exited process stays listed for the whole stop
/// instead of for as long as some other process happens to hold one.
fn stop_foreign_of_an_exited_process_still_held_is_done() {
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    let (mut held, _) = Own::spawn("listen:7723", |_| {});
    let (pid, start) = (held.pid(), start_time(held.pid()));
    held.0.kill().expect("kill the helper");
    held.0.wait().expect("the helper exits");
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid,
            start_time: start
        }),
        Ok(Scope::AlreadyGone)
    );
}

fn stop_foreign_container_goes_through_the_docker_stop() {
    let _serial = serial();
    let s = Setup::new();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut config = s.config();
    let a = asked.clone();
    config.stop_container = Box::new(move |name| {
        a.lock().unwrap().push(name.to_string());
        if name == "missing" {
            Err("no such container: missing".into())
        } else {
            Ok(())
        }
    });
    let sup = Supervisor::new(config);
    assert_eq!(
        sup.stop_foreign(Target::Container("demo-db".into())),
        Ok(Scope::Container)
    );
    assert_eq!(
        sup.stop_foreign(Target::Container("missing".into())),
        Err(StopError::Container("no such container: missing".into()))
    );
    assert_eq!(*asked.lock().unwrap(), vec!["demo-db", "missing"]);
}

fn start_refuses_taken_port_and_names_holder() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7723, "listen:7723");
    s.role("demo/web6", 7724, "listen:7724");
    let sup = s.supervisor();
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 7723)).unwrap();
    let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 7724)).unwrap();
    let me = std::process::id();
    for (key, port) in [("demo/web", 7723), ("demo/web6", 7724)] {
        match sup.start(key) {
            Err(StartError::PortTaken { port: p, holder }) => {
                assert_eq!(p, port);
                assert_eq!(holder.pid, Some(me), "{key}: names this test process");
            }
            other => panic!("{key}: {other:?}"),
        }
        assert_eq!(sup.status(key), None, "{key}: nothing started");
    }
    drop((v4, v6));
}

fn status_with_takes_listening_from_the_caller() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/mute", 7724, "idle");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/mute"]);
    sup.start("demo/mute").unwrap();
    // The daemon passes discovery's answer; nothing is probed.
    let asked = std::cell::Cell::new(0);
    let says = |answer: bool| {
        let asked = &asked;
        move |port: u16| {
            assert_eq!(port, 7724);
            asked.set(asked.get() + 1);
            answer
        }
    };
    assert_eq!(
        sup.status_with("demo/mute", says(false)),
        Some(Status::Starting)
    );
    assert_eq!(
        sup.status_with("demo/mute", says(true)),
        Some(Status::Running)
    );
    assert_eq!(
        sup.status_with("demo/mute", says(false)),
        Some(Status::Unhealthy),
        "it listened before and stopped"
    );
    assert_eq!(asked.get(), 3, "the caller was asked every time");
}

fn starting_to_running_when_port_listens() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/slow", 7724, "late-listen:7724:1500");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/slow"]);
    sup.start("demo/slow").unwrap();
    assert_eq!(sup.status("demo/slow"), Some(Status::Starting));
    assert!(until(|| sup.status("demo/slow") == Some(Status::Running)));
}

fn unhealthy_after_60s_without_port() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/mute", 7724, "idle");
    let timeout = Duration::from_secs(3); // stands for 60 s
    let mut config = s.config();
    config.start_timeout = timeout;
    let sup = Supervisor::new(config);
    let _stop = StopOnDrop(&sup, vec!["demo/mute"]);
    // The status is computed when asked, from the time of the start: there
    // is no timer. One status read costs a probe of both loopbacks, which
    // on Windows takes up to 0.8 s for a port nobody listens on.
    let started = Instant::now();
    sup.start("demo/mute").unwrap();
    let first = sup.status("demo/mute");
    assert!(
        started.elapsed() < timeout,
        "the first read came before the deadline"
    );
    assert_eq!(
        first,
        Some(Status::Starting),
        "starting before the deadline"
    );
    // Then unhealthy: reached for sure, and never before the deadline.
    let limit = timeout + Duration::from_secs(15);
    let unhealthy_at = loop {
        let status = sup.status("demo/mute");
        let at = started.elapsed();
        if status == Some(Status::Unhealthy) {
            break Some(at);
        }
        assert_eq!(status, Some(Status::Starting), "only starting until then");
        if at > limit {
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let at = unhealthy_at.expect("unhealthy within the timeout and 15 s");
    assert!(
        at >= timeout,
        "unhealthy after {at:?}, before the {timeout:?} timeout"
    );
}

fn start_in_path_with_spaces_and_unicode() {
    let _serial = serial();
    let s = Setup::new();
    let cwd = s.dir.0.join("my project").join("Анна");
    std::fs::create_dir_all(&cwd).unwrap();
    s.add("my project/web", launch(7725, "cwd-listen:7725", &cwd));
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["my project/web"]);
    sup.start("my project/web")
        .expect("start in a folder with a space and Cyrillic");
    assert!(until(|| is_listening(7725)));
    let log = s.log("my project/web");
    assert!(until(|| std::fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("cwd=")));
    let text = std::fs::read_to_string(&log).unwrap();
    let printed = text.split("cwd=").nth(1).unwrap().lines().next().unwrap();
    assert_eq!(
        std::fs::canonicalize(printed).unwrap(),
        std::fs::canonicalize(&cwd).unwrap()
    );
    assert!(
        text.contains("force_color=1"),
        "services colour their output (v0.1)"
    );
    assert_eq!(sup.stop("my project/web"), Ok(()));
    // A re-adoption from a state.json holding these paths works too.
    assert!(State::load(&s.state()).1.is_none());
}

fn crash_before_the_port_opens_is_reported_at_once_with_its_problem_line() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/boom", 7724, "crash");
    let sup = s.supervisor();
    sup.start("demo/boom").unwrap();
    assert!(
        until(|| !s.exits.lock().unwrap().is_empty()),
        "on_child_exit, no tick needed"
    );
    let exit = s.exits.lock().unwrap()[0].clone();
    assert_eq!(exit.key, "demo/boom");
    assert_eq!(exit.exit.code, Some(3));
    assert!(!exit.exit.by_us);
    assert_eq!(exit.exit.problem.as_deref(), Some("Error: boom"));
    assert_eq!(sup.status("demo/boom"), Some(Status::Exited(exit.exit)));
    assert!(
        State::load(&s.state()).0.services.is_empty(),
        "an ended service is not saved"
    );
}

fn problem_comes_from_the_current_run_without_ansi() {
    let _serial = serial();
    let s = Setup::new();
    let log = s.log("demo/p");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(
        &log,
        "\n── porter 2026-01-01T00:00:00Z · demo old ──\nError: an old failure\n",
    )
    .unwrap();
    s.role("demo/p", 7724, "exit:4");
    let sup = s.supervisor();
    sup.start("demo/p").unwrap();
    assert!(until(|| s.exits.lock().unwrap().len() == 1));
    assert_eq!(
        s.exits.lock().unwrap()[0].exit.problem.as_deref(),
        Some("exit code 4")
    );

    s.specs.lock().unwrap().clear();
    s.role("demo/p", 7724, "ansi-crash");
    sup.start("demo/p").unwrap();
    assert!(until(|| s.exits.lock().unwrap().len() == 2));
    assert_eq!(
        s.exits.lock().unwrap()[1].exit.problem.as_deref(),
        Some("Error: red")
    );
}

fn double_start_starts_one_process() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "listen:7722");
    let sup = Arc::new(s.supervisor());
    let _stop = StopOnDrop(&sup, vec!["demo/web"]);
    let results: Vec<_> = (0..2)
        .map(|_| {
            let sup = sup.clone();
            std::thread::spawn(move || sup.start("demo/web"))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert!(results.contains(&Err(StartError::AlreadyRunning)));
    assert!(until(|| is_listening(7722)));
    std::thread::sleep(Duration::from_millis(500)); // a second one would have crashed by now
    assert!(
        s.exits.lock().unwrap().is_empty(),
        "no second process crashed on the port"
    );
    assert_eq!(sup.stop("demo/web"), Ok(()));
    assert!(!is_listening(7722));
}

fn second_start_of_a_live_service_not_listening_yet_is_refused() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/mute", 7724, "idle");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/mute"]);
    sup.start("demo/mute").unwrap();
    assert_eq!(sup.start("demo/mute"), Err(StartError::AlreadyRunning));
}

fn services_that_cannot_start_are_refused_without_a_process() {
    let _serial = serial();
    let s = Setup::new();
    s.add("demo/booked", Spec::Reserved);
    s.add("demo/db", Spec::Docker);
    s.add(
        "demo/nocmd",
        Spec::Process(Launch {
            port: 7724,
            cmd: vec![],
            cwd: s.dir.0.clone(),
            env: vec![],
        }),
    );
    s.add(
        "demo/missing",
        Spec::Process(Launch {
            port: 7724,
            cmd: vec!["porter-no-such-program-demo".into()],
            cwd: s.dir.0.clone(),
            env: vec![],
        }),
    );
    let sup = s.supervisor();
    assert_eq!(sup.start("demo/booked"), Err(StartError::Reserved));
    assert_eq!(sup.start("demo/db"), Err(StartError::NotAProcess));
    assert_eq!(sup.start("demo/nocmd"), Err(StartError::NoCommand));
    assert_eq!(
        sup.start("demo/unknown"),
        Err(StartError::Unknown("demo/unknown".into()))
    );
    assert!(matches!(
        sup.start("demo/missing"),
        Err(StartError::Spawn(_))
    ));
    for key in ["demo/booked", "demo/db", "demo/nocmd", "demo/missing"] {
        assert_eq!(sup.status(key), None);
    }
    assert_eq!(sup.stop("demo/booked"), Err(StopError::NotOurs));
}

fn state_write_error_on_exit_is_reported_not_fatal() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/boom", 7724, "crash");
    let mut config = s.config();
    std::fs::write(s.dir.0.join("a file"), "").unwrap();
    config.state = s.dir.0.join("a file").join("state.json"); // not a folder
    let sup = Supervisor::new(config);
    // The start itself cannot save either; it still runs the service.
    let _ = sup.start("demo/boom");
    assert!(until(|| !s.exits.lock().unwrap().is_empty()));
    assert!(s.exits.lock().unwrap()[0].state_error.is_some());
}

#[cfg(windows)]
fn readopted_windows_process_put_in_job() {
    // A real restart: npm → node across it, the grandchild in the job.
    real_daemon_restart_readopts_the_service_and_its_grandchild();
}

/// The first daemon is a helper process that starts the service and exits,
/// so the service is reparented, as after a real daemon restart.
fn start_in_a_daemon_that_exits(s: &Setup, role: &str) {
    let (mut daemon, _) = Own::spawn("daemon", |c| {
        c.env(DIR_ENV, &s.dir.0).env(ROLE_ENV, role);
    });
    let status = daemon.0.wait().unwrap();
    assert!(status.success(), "the first daemon exited cleanly");
}

/// The PID and process of whoever listens on `port`, through discovery.
fn listener_on(port: u16) -> Option<porter::daemon::discovery::ProcessInfo> {
    let mut d = porter::daemon::discovery::Discovery::new().unwrap();
    let mut found = None;
    until(|| {
        let (listeners, table) = d.refresh();
        found = listeners
            .iter()
            .find(|l| l.port == port)
            .and_then(|l| table.get(l.pid).cloned());
        found.is_some()
    });
    found
}

fn kill_pid(pid: u32) {
    #[cfg(unix)]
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

fn real_daemon_restart_readopts_the_service_and_its_grandchild() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "wrapper:7722");
    start_in_a_daemon_that_exits(&s, "wrapper:7722");
    assert!(
        until(|| is_listening(7722)),
        "the service outlived its daemon"
    );
    let second = s.supervisor();
    let _stop = StopOnDrop(&second, vec!["demo/web"]);
    assert_eq!(second.adopt().0, vec!["demo/web".to_string()]);
    let grandchild = listener_on(7722).expect("the grandchild listens");
    assert_eq!(
        second.owner_of(&grandchild).as_deref(),
        Some("demo/web"),
        "the grandchild is the service's after the restart"
    );
    assert_eq!(second.stop("demo/web"), Ok(()));
    assert!(!is_listening(7722), "the grandchild went with the service");
}

/// `state.json` as a daemon before POR-36 wrote it: no `port` in its entries.
fn forget_saved_ports(state: &Path) {
    let text = std::fs::read_to_string(state).unwrap();
    let mut root: serde_json::Value = serde_json::from_str(&text).unwrap();
    for entry in root.as_object_mut().unwrap().values_mut() {
        entry.as_object_mut().unwrap().remove("port");
    }
    std::fs::write(state, root.to_string()).unwrap();
}

/// POR-36: the port a service was started on is saved with it, so a
/// restarted daemon knows it even when the registry has no valid version
/// (a broken edit, the file gone). `status` sees the port listen only when
/// the adopted entry carries it.
fn readopted_service_keeps_its_saved_port_without_a_registry() {
    let _serial = serial();
    let s = Setup::new();
    start_in_a_daemon_that_exits(&s, "listen:7722");
    assert!(until(|| is_listening(7722)));
    // No `s.role`: the lookup finds nothing, as with an invalid registry.
    let second = s.supervisor();
    let _stop = StopOnDrop(&second, vec!["demo/web"]);
    assert_eq!(second.adopt().0, vec!["demo/web".to_string()]);
    assert_eq!(
        second.status("demo/web"),
        Some(Status::Running),
        "the adopted entry carries port 7722 from state.json"
    );
    assert_eq!(second.stop("demo/web"), Ok(()));
    assert!(!is_listening(7722));
}

/// A `state.json` written before POR-36 has no port: the registry's is taken.
fn readopted_service_from_an_older_state_takes_the_registry_port() {
    let _serial = serial();
    let s = Setup::new();
    start_in_a_daemon_that_exits(&s, "listen:7722");
    assert!(until(|| is_listening(7722)));
    forget_saved_ports(&s.state());
    s.role("demo/web", 7722, "listen:7722");
    let second = s.supervisor();
    let _stop = StopOnDrop(&second, vec!["demo/web"]);
    assert_eq!(second.adopt().0, vec!["demo/web".to_string()]);
    assert_eq!(second.status("demo/web"), Some(Status::Running));
    assert_eq!(second.stop("demo/web"), Ok(()));
    assert!(!is_listening(7722));
}

/// Neither a saved port nor a registry: the service is still adopted, so it
/// stays ours and can be stopped; only its port is unknown (port 0).
fn readopted_service_without_any_port_is_still_ours() {
    let _serial = serial();
    let s = Setup::new();
    start_in_a_daemon_that_exits(&s, "listen:7722");
    assert!(until(|| is_listening(7722)));
    forget_saved_ports(&s.state());
    let second = s.supervisor();
    let _stop = StopOnDrop(&second, vec!["demo/web"]);
    assert_eq!(second.adopt().0, vec!["demo/web".to_string()]);
    assert_eq!(
        second.status("demo/web"),
        Some(Status::Unhealthy),
        "no port to see listen"
    );
    assert_eq!(second.stop("demo/web"), Ok(()));
    assert!(until(|| !is_listening(7722)), "the group went with it");
}

fn readopted_service_whose_leader_died_is_not_signalled() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "wrapper:7722");
    start_in_a_daemon_that_exits(&s, "wrapper:7722");
    assert!(until(|| is_listening(7722)));
    let second = s.supervisor();
    assert_eq!(second.adopt().0, vec!["demo/web".to_string()]);
    let grandchild = listener_on(7722).expect("the grandchild listens");
    // The wrapper dies on its own; its child keeps the port.
    let leader = State::load(&s.state()).0.services["demo/web"].pid;
    kill_pid(leader);
    assert!(until(|| !alive(leader)));
    assert_eq!(
        second.owner_of(&grandchild),
        None,
        "a re-adopted service whose leader is gone owns nothing"
    );
    assert_eq!(
        second.stop("demo/web"),
        Err(StopError::PortStillTaken { port: 7722 }),
        "no signal to a group whose leader is gone"
    );
    assert!(alive(grandchild.pid), "nothing was signalled");
    assert!(matches!(second.status("demo/web"), Some(Status::Exited(_))));
    assert_eq!(
        second.owner_of(&grandchild),
        None,
        "an ended service owns nothing"
    );
    kill_pid(grandchild.pid);
    assert!(until(|| !is_listening(7722)));
}

fn child_exit_is_reported_from_another_thread() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7722, "listen:7722");
    start_in_a_daemon_that_exits(&s, "listen:7722");
    assert!(until(|| is_listening(7722)));
    let threads: Arc<Mutex<Vec<std::thread::ThreadId>>> = Arc::default();
    let mut config = s.config();
    let t = threads.clone();
    config.on_child_exit = Box::new(move |_| t.lock().unwrap().push(std::thread::current().id()));
    let sup = Supervisor::new(config);
    assert_eq!(sup.adopt().0.len(), 1);
    // A re-adopted service's exit is seen by stop itself.
    assert_eq!(sup.stop("demo/web"), Ok(()));
    assert!(until(|| !threads.lock().unwrap().is_empty()));
    assert_ne!(
        threads.lock().unwrap()[0],
        std::thread::current().id(),
        "never on the caller's thread"
    );
}

fn stop_foreign_never_stops_the_daemon_itself() {
    let _serial = serial();
    let s = Setup::new();
    let sup = s.supervisor();
    let me = std::process::id();
    assert_eq!(
        sup.stop_foreign(Target::Pid {
            pid: me,
            start_time: start_time(me)
        }),
        Err(StopError::Daemon)
    );
}

#[cfg(unix)]
fn grandchild_that_left_the_group_keeps_the_port_and_stop_says_so() {
    let _serial = serial();
    let s = Setup::new();
    s.role("demo/web", 7723, "wrapper-setsid:7723");
    let sup = s.supervisor();
    let _stop = StopOnDrop(&sup, vec!["demo/web"]);
    sup.start("demo/web").unwrap();
    assert!(until(|| is_listening(7723)));
    let log = s.log("demo/web");
    // The grandchild binds, then prints its PID: the port can listen a
    // moment before the line is in the log (seen on a loaded container).
    let read = || -> Option<u32> {
        std::fs::read_to_string(&log)
            .ok()?
            .split("escaped=")
            .nth(1)?
            .lines()
            .next()?
            .trim()
            .parse()
            .ok()
    };
    assert!(until(|| read().is_some()), "the grandchild printed its PID");
    let escaped = read().unwrap();
    // The group stop cannot reach it: killed by PID even if an assert fails.
    let _escaped = KillOnDrop(escaped);
    assert_eq!(
        sup.stop("demo/web"),
        Err(StopError::PortStillTaken { port: 7723 })
    );
    assert!(alive(escaped), "setsid() took it out of the group");
    kill_pid(escaped);
    assert!(until(|| !is_listening(7723)));
}

/// The role of a helper process, from `PORTER_T9_HELPER`.
/// Every role ends by itself after 30 s at most.
fn helper(role: &str) {
    let linger = Duration::from_secs(30);
    let parts: Vec<&str> = role.split(':').collect();
    let port = |i: usize| parts[i].parse::<u16>().unwrap();
    // Accepts and drops every connection, as a real server does: probes
    // must not pile up in the accept queue (helper_keeps_answering_probes).
    let listen = |port: u16| {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
        let accepting = server.try_clone().unwrap();
        std::thread::spawn(move || {
            for connection in accepting.incoming() {
                drop(connection);
            }
        });
        server
    };
    let say = |text: String| {
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
    };
    match parts[0] {
        "listen" => {
            let _server = listen(port(1));
            say(format!("pid={}", std::process::id()));
            std::thread::sleep(linger);
        }
        "chatty" => {
            let _server = listen(port(1));
            say(format!("pid={}", std::process::id()));
            let start = Instant::now();
            while start.elapsed() < linger {
                say("tick".into());
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        "late-listen" => {
            std::thread::sleep(Duration::from_millis(parts[2].parse().unwrap()));
            let _server = listen(port(1));
            std::thread::sleep(linger);
        }
        "cwd-listen" => {
            say(format!(
                "cwd={}",
                std::env::current_dir().unwrap().display()
            ));
            say(format!(
                "force_color={}",
                std::env::var("FORCE_COLOR").unwrap_or_default()
            ));
            let _server = listen(port(1));
            std::thread::sleep(linger);
        }
        "idle" => std::thread::sleep(linger),
        "crash" => {
            eprintln!("Error: boom");
            std::process::exit(3);
        }
        "ansi-crash" => {
            eprintln!("\x1b[31mError: red\x1b[39m");
            std::process::exit(2);
        }
        "exit" => std::process::exit(parts[1].parse().unwrap()),
        // A wrapper (npm) whose child (node) holds the port.
        "wrapper" | "wrapper-print" => {
            let mut child = Command::new(&helper_cmd()[0])
                .args(&helper_cmd()[1..])
                .env(HELPER_ENV, format!("listen:{}", port(1)))
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            if parts[0] == "wrapper-print" {
                say(format!("pid={} child={}", std::process::id(), child.id()));
            }
            let _ = child.wait();
        }
        // A wrapper whose child leaves the group with setsid().
        "wrapper-setsid" => {
            let mut child = Command::new(&helper_cmd()[0])
                .args(&helper_cmd()[1..])
                .env(HELPER_ENV, format!("setsid-listen:{}", port(1)))
                .spawn()
                .unwrap();
            let _ = child.wait();
        }
        "setsid-listen" => {
            #[cfg(unix)]
            unsafe {
                libc::setsid();
            }
            let _server = listen(port(1));
            say(format!("escaped={}", std::process::id()));
            std::thread::sleep(linger);
        }
        // The first daemon: starts demo/web from the setup folder and exits.
        "daemon" => {
            let dir = PathBuf::from(std::env::var_os(DIR_ENV).unwrap());
            let role = std::env::var(ROLE_ENV).unwrap();
            let s = Setup {
                dir: TempDir(dir),
                specs: Arc::default(),
                exits: Arc::default(),
            };
            let port: u16 = role.rsplit(':').next().unwrap().parse().unwrap();
            s.role("demo/web", port, &role);
            let sup = s.supervisor();
            sup.start("demo/web").unwrap();
            say(format!("pid={}", std::process::id()));
            // Do not remove the folder: the test owns it.
            std::mem::forget(s);
            std::process::exit(0);
        }
        // A group leader that starts a server in its own group.
        "parent-of" => {
            let (child, line) = Own::spawn(&format!("listen:{}", port(1)), |_| {});
            say(format!("pid={} child={}", std::process::id(), child.pid()));
            let _ = line;
            std::thread::sleep(linger);
            drop(child);
        }
        other => panic!("unknown helper role {other}"),
    }
}

type TestFn = fn();

/// Every test, and on the platforms where it does not apply, why not.
fn tests() -> Vec<(&'static str, Result<TestFn, &'static str>)> {
    let mut list: Vec<(&'static str, Result<TestFn, &'static str>)> = vec![
        (
            "helper_keeps_answering_probes",
            Ok(helper_keeps_answering_probes),
        ),
        (
            "stop_frees_port_held_by_grandchild",
            Ok(stop_frees_port_held_by_grandchild),
        ),
        (
            "owner_of_recognises_the_grandchild",
            Ok(owner_of_recognises_the_grandchild),
        ),
        (
            "daemon_restart_readopts_running_service_and_log_keeps_growing",
            Ok(daemon_restart_readopts_running_service_and_log_keeps_growing),
        ),
        (
            "foreign_start_time_not_adopted",
            Ok(foreign_start_time_not_adopted),
        ),
        (
            "broken_state_is_set_aside_and_the_daemon_starts_empty",
            Ok(broken_state_is_set_aside_and_the_daemon_starts_empty),
        ),
        (
            "stop_foreign_refuses_a_reused_pid",
            Ok(stop_foreign_refuses_a_reused_pid),
        ),
        (
            "stop_foreign_of_a_gone_process_is_done",
            Ok(stop_foreign_of_a_gone_process_is_done),
        ),
        (
            "stop_foreign_of_an_exited_process_still_held_is_done",
            Ok(stop_foreign_of_an_exited_process_still_held_is_done),
        ),
        (
            "stop_foreign_container_goes_through_the_docker_stop",
            Ok(stop_foreign_container_goes_through_the_docker_stop),
        ),
        (
            "start_refuses_taken_port_and_names_holder",
            Ok(start_refuses_taken_port_and_names_holder),
        ),
        (
            "starting_to_running_when_port_listens",
            Ok(starting_to_running_when_port_listens),
        ),
        (
            "unhealthy_after_60s_without_port",
            Ok(unhealthy_after_60s_without_port),
        ),
        (
            "start_in_path_with_spaces_and_unicode",
            Ok(start_in_path_with_spaces_and_unicode),
        ),
        (
            "crash_before_the_port_opens_is_reported_at_once_with_its_problem_line",
            Ok(crash_before_the_port_opens_is_reported_at_once_with_its_problem_line),
        ),
        (
            "problem_comes_from_the_current_run_without_ansi",
            Ok(problem_comes_from_the_current_run_without_ansi),
        ),
        (
            "double_start_starts_one_process",
            Ok(double_start_starts_one_process),
        ),
        (
            "second_start_of_a_live_service_not_listening_yet_is_refused",
            Ok(second_start_of_a_live_service_not_listening_yet_is_refused),
        ),
        (
            "services_that_cannot_start_are_refused_without_a_process",
            Ok(services_that_cannot_start_are_refused_without_a_process),
        ),
        (
            "state_write_error_on_exit_is_reported_not_fatal",
            Ok(state_write_error_on_exit_is_reported_not_fatal),
        ),
    ];
    list.extend([
        (
            "real_daemon_restart_readopts_the_service_and_its_grandchild",
            Ok(real_daemon_restart_readopts_the_service_and_its_grandchild as TestFn),
        ),
        (
            "readopted_service_whose_leader_died_is_not_signalled",
            Ok(readopted_service_whose_leader_died_is_not_signalled as TestFn),
        ),
        (
            "readopted_service_keeps_its_saved_port_without_a_registry",
            Ok(readopted_service_keeps_its_saved_port_without_a_registry as TestFn),
        ),
        (
            "readopted_service_from_an_older_state_takes_the_registry_port",
            Ok(readopted_service_from_an_older_state_takes_the_registry_port as TestFn),
        ),
        (
            "readopted_service_without_any_port_is_still_ours",
            Ok(readopted_service_without_any_port_is_still_ours as TestFn),
        ),
        (
            "child_exit_is_reported_from_another_thread",
            Ok(child_exit_is_reported_from_another_thread as TestFn),
        ),
        (
            "stop_foreign_never_stops_the_daemon_itself",
            Ok(stop_foreign_never_stops_the_daemon_itself as TestFn),
        ),
        (
            "status_with_takes_listening_from_the_caller",
            Ok(status_with_takes_listening_from_the_caller as TestFn),
        ),
    ]);
    #[cfg(unix)]
    list.push((
        "grandchild_that_left_the_group_keeps_the_port_and_stop_says_so",
        Ok(grandchild_that_left_the_group_keeps_the_port_and_stop_says_so as TestFn),
    ));
    #[cfg(not(unix))]
    list.push((
        "grandchild_that_left_the_group_keeps_the_port_and_stop_says_so",
        Err("setsid() is unix; on Windows a child cannot leave its Job Object"),
    ));
    #[cfg(unix)]
    list.extend([
        (
            "stop_foreign_in_parent_group_kills_only_it",
            Ok(stop_foreign_in_parent_group_kills_only_it as TestFn),
        ),
        (
            "stop_foreign_group_when_leader",
            Ok(stop_foreign_group_when_leader as TestFn),
        ),
    ]);
    #[cfg(not(unix))]
    list.extend([
        (
            "stop_foreign_in_parent_group_kills_only_it",
            Err("process groups are unix; Windows stops the one process"),
        ),
        (
            "stop_foreign_group_when_leader",
            Err("process groups are unix; Windows stops the one process"),
        ),
    ]);
    #[cfg(windows)]
    list.push((
        "readopted_windows_process_put_in_job",
        Ok(readopted_windows_process_put_in_job as TestFn),
    ));
    #[cfg(not(windows))]
    list.push((
        "readopted_windows_process_put_in_job",
        Err("Job Objects exist on Windows only; unix re-adopts by process group"),
    ));
    list
}

fn main() {
    if let Ok(role) = std::env::var(HELPER_ENV) {
        helper(&role);
        return;
    }
    // Like the standard harness: bare words filter by name, `--skip <word>`
    // leaves matching tests out, `--list` prints the names; other flags
    // (`--quiet`, …) are accepted and ignored.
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
    let selected: Vec<_> = tests()
        .into_iter()
        .filter(|(name, _)| filters.is_empty() || filters.iter().any(|f| name.contains(f.as_str())))
        .filter(|(name, _)| !skips.iter().any(|s| name.contains(s.as_str())))
        .collect();
    if list {
        for (name, _) in &selected {
            println!("{name}: test");
        }
        return;
    }
    println!("\nrunning {} tests", selected.len());
    let mut failed = Vec::new();
    let (mut passed, mut skipped) = (0, 0);
    for (name, test) in selected {
        match test {
            Err(reason) => {
                skipped += 1;
                println!("test {name} ... SKIPPED: {reason}");
            }
            Ok(test) => {
                let started = Instant::now();
                let outcome = std::panic::catch_unwind(test);
                let took = started.elapsed().as_secs_f32();
                if outcome.is_ok() {
                    passed += 1;
                    println!("test {name} ... ok ({took:.1} s)");
                } else {
                    println!("test {name} ... FAILED ({took:.1} s)");
                    failed.push(name);
                }
            }
        }
    }
    let result = if failed.is_empty() { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {result}. {passed} passed; {} failed; {skipped} skipped",
        failed.len()
    );
    if !failed.is_empty() {
        println!("failures:\n    {}", failed.join("\n    "));
        std::process::exit(101);
    }
}
