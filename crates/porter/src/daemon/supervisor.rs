//! Starting, stopping and holding Porter's own services (spec §7.3–7.5).
//!
//! - **Start.** The port must be free on 127.0.0.1 and ::1 (a connect
//!   probe, never discovery alone), else the start is refused and the
//!   holder named. Output goes to the service's log file, opened in append
//!   mode and handed to the child as stdout and stderr: no pipe, so a
//!   daemon restart cannot break it. The environment is the login
//!   environment plus the service's own variables.
//! - **Holding a tree.** On unix every service gets its own process group;
//!   on Windows it is created suspended, put into its own Job Object and
//!   only then resumed, so no grandchild escapes. The job does not kill on
//!   close: services outlive the daemon.
//! - **Stop.** The group (or job) gets a polite signal (`SIGTERM`, on
//!   Windows `CTRL_BREAK`), then up to 5 s, then a forced one (`SIGKILL`,
//!   `TerminateJobObject`). Success is the port being free.
//! - **Holding across restarts.** `state.json` keeps PID + start time; a
//!   restarted daemon re-adopts a service only when both match.
//! - **Exits** of own children are reported at once through
//!   `Config::on_child_exit`, from a waiter thread, with no wait for a tick.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use super::discovery::process::start_mark;
use super::discovery::{Discovery, ProcessInfo, UNKNOWN_OWNER};
use super::login_env::Env;
use super::logs::{open_for_child, tail};
use super::state::{Broken, Saved, State};
use crate::net::is_listening;
use crate::strings;

/// How to run one process service, mapped from the registry by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub port: u16,
    /// The program and its arguments; the program is looked up in the
    /// `PATH` of the service's environment.
    pub cmd: Vec<String>,
    /// Absolute working folder.
    pub cwd: PathBuf,
    /// Variables added to the daemon's login environment.
    pub env: Vec<(String, String)>,
}

/// What a registry key stands for, as far as the supervisor cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    Process(Launch),
    /// A booked port without a command: nothing to start or stop.
    Reserved,
    /// Started and stopped through the Docker Engine API (T7), not here.
    Docker,
}

/// Who holds a port, as discovery sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holder {
    pub pid: Option<u32>,
    pub name: Option<String>,
}

impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&crate::strings::holder(self.name.as_deref(), self.pid))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// No such service in the registry.
    Unknown(String),
    Reserved,
    /// A Docker service: started through the Docker Engine API instead.
    NotAProcess,
    NoCommand,
    /// Already running, or being started right now.
    AlreadyRunning,
    /// Something answers on the port (127.0.0.1 or ::1).
    PortTaken {
        port: u16,
        holder: Holder,
    },
    /// The log could not be opened.
    Log(String),
    /// The process could not be started (program not found, no such folder).
    Spawn(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopError {
    /// Not a service this daemon started or re-adopted.
    NotOurs,
    /// The target is the daemon itself or the process group it runs in.
    Daemon,
    /// The process ended, but its port is still taken.
    PortStillTaken {
        port: u16,
    },
    /// The PID now belongs to another process: nothing was signalled.
    NotTheSameProcess,
    /// The process did not end.
    StillRunning,
    Signal(String),
    Container(String),
}

/// A foreign stop target, after the user confirmed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A process and its start time from the snapshot, checked again just
    /// before the signal.
    Pid {
        pid: u32,
        start_time: u64,
    },
    Container(String),
}

/// What a foreign stop signalled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The process led its own group, so the group was signalled.
    Group,
    /// Only the process: its group is shared with its parent.
    Process,
    /// The process was already gone.
    AlreadyGone,
    Container,
}

/// How an own service ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: Option<i32>,
    /// The signal that ended it (unix).
    pub signal: Option<i32>,
    /// Ended by `stop`.
    pub by_us: bool,
    /// For a crash: the line of the log that most likely says why.
    pub problem: Option<String>,
}

/// The state of an own service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Started, the port does not answer yet.
    Starting,
    Running,
    /// The port did not answer within the start timeout, or stopped answering.
    Unhealthy,
    Exited(Exit),
}

/// One own service as [`Supervisor::owned`] lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    pub key: String,
    pub pid: u32,
    pub start_time: u64,
    pub log: PathBuf,
    /// Not ended yet.
    pub running: bool,
}

/// Reported through [`Config::on_child_exit`] as soon as an own child ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildExit {
    pub key: String,
    pub exit: Exit,
    /// `state.json` could not be written after the exit.
    pub state_error: Option<String>,
}

type Lookup = Box<dyn Fn(&str) -> Option<Spec> + Send + Sync>;
type StopContainer = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;
type OnExit = Box<dyn Fn(ChildExit) + Send + Sync>;

/// What the supervisor needs from the daemon.
pub struct Config {
    /// `<home>/logs`; a service logs to `<logs>/<project>/<service>.log`.
    pub logs: PathBuf,
    /// `state.json`.
    pub state: PathBuf,
    /// The login environment (`login_env::login_env`).
    pub env: Env,
    pub lookup: Lookup,
    pub stop_container: StopContainer,
    pub on_child_exit: OnExit,
    /// `starting` turns `unhealthy` after this (60 s).
    pub start_timeout: Duration,
    /// How long `stop` waits after the polite signal (5 s).
    pub stop_grace: Duration,
}

impl Config {
    pub fn new(
        logs: PathBuf,
        state: PathBuf,
        env: Env,
        lookup: impl Fn(&str) -> Option<Spec> + Send + Sync + 'static,
    ) -> Config {
        Config {
            logs,
            state,
            env,
            lookup: Box::new(lookup),
            stop_container: Box::new(|_| Err(crate::strings::NO_DOCKER_STOP.to_string())),
            on_child_exit: Box::new(|_| {}),
            start_timeout: Duration::from_secs(60),
            stop_grace: Duration::from_secs(5),
        }
    }
}

/// An own service, started by this daemon or re-adopted from `state.json`.
struct Own {
    pid: u32,
    start_time: u64,
    log: PathBuf,
    port: u16,
    started: Instant,
    /// The port answered at least once.
    listened: bool,
    /// A child of this process, whose exit a waiter thread reports.
    /// Re-adopted services are not, and [`Supervisor::reap`] notices them.
    watched: bool,
    stopping: bool,
    exit: Option<Exit>,
    group: os::Group,
}

struct Shared {
    config: Config,
    owned: Mutex<BTreeMap<String, Own>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Own>> {
        // A panic while holding the lock must not stop every later call.
        self.owned.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the running services to `state.json`.
    fn save(&self, owned: &BTreeMap<String, Own>) -> Result<(), String> {
        let state = State {
            services: owned
                .iter()
                .filter(|(_, o)| o.exit.is_none())
                .map(|(key, o)| {
                    let saved = Saved {
                        pid: o.pid,
                        start_time: o.start_time,
                        log: o.log.clone(),
                        port: (o.port != 0).then_some(o.port),
                        job: os::job_name(&o.group),
                    };
                    (key.clone(), saved)
                })
                .collect(),
        };
        state
            .save(&self.config.state)
            .map_err(|e| format!("{}: {e}", self.config.state.display()))
    }

    /// Records that the process `pid` of `key` ended, and reports it.
    fn ended(self: &Arc<Self>, key: &str, pid: u32, code: Option<i32>, signal: Option<i32>) {
        let (exit, state_error) = {
            let mut owned = self.lock();
            let Some(own) = owned
                .get_mut(key)
                .filter(|o| o.pid == pid && o.exit.is_none())
            else {
                return;
            };
            let by_us = own.stopping;
            let problem = (!by_us).then(|| problem_line(&own.log, code, signal));
            let exit = Exit {
                code,
                signal,
                by_us,
                problem,
            };
            own.exit = Some(exit.clone());
            let state_error = self.save(&owned).err();
            (exit, state_error)
        };
        self.report(ChildExit {
            key: key.to_string(),
            exit,
            state_error,
        });
    }
}

impl Shared {
    /// Calls `on_child_exit` on a thread of its own, always: never on the
    /// caller's thread (a waiter thread, `stop`, `reap`), so the callback
    /// may take any lock and call back into the supervisor.
    fn report(self: &Arc<Self>, exit: ChildExit) {
        let shared = self.clone();
        let spawned = std::thread::Builder::new()
            .name("porter-child-exit".into())
            .spawn(move || {
                let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    (shared.config.on_child_exit)(exit)
                }));
            });
        // Without a thread the report is lost; the status still shows it.
        drop(spawned);
    }
}

/// Starts, stops and holds Porter's own services. Every method takes
/// `&self`; the daemon shares one supervisor between the tick and the API.
pub struct Supervisor {
    shared: Arc<Shared>,
}

impl Supervisor {
    pub fn new(config: Config) -> Supervisor {
        Supervisor {
            shared: Arc::new(Shared {
                config,
                owned: Mutex::new(BTreeMap::new()),
            }),
        }
    }

    /// Re-adopts the services in `state.json` whose PID and start time both
    /// still match, and writes back only those. Returns their keys, and the
    /// broken file if it had to be set aside (the daemon then starts empty).
    /// On Windows the service's Job Object is opened again by the name in
    /// `state.json`; if that fails, the process and its descendants are put
    /// into a new one.
    pub fn adopt(&self) -> (Vec<String>, Option<Broken>) {
        let (saved, broken) = State::load(&self.shared.config.state);
        let pids: Vec<u32> = saved.services.values().map(|s| s.pid).collect();
        let alive = live(&pids);
        let mut owned = self.shared.lock();
        let mut adopted = Vec::new();
        for (key, entry) in saved.services {
            // PID + start time: PIDs get reused, and one PID alone does not
            // prove the process is ours (v0.1).
            let same = alive.contains(&(entry.pid, entry.start_time));
            if !same || owned.get(&key).is_some_and(|o| o.exit.is_none()) {
                continue;
            }
            let Some(group) = os::adopt(entry.pid, entry.start_time, entry.job.as_deref()) else {
                continue;
            };
            // The port it was started on, saved with it (POR-36): the process
            // listens there whatever the registry says now. A file of an
            // earlier version has none, and the registry's is taken. With
            // neither the service keeps port 0: it is held and can be
            // stopped, but no port is checked.
            let port = entry
                .port
                .filter(|p| *p != 0)
                .or_else(|| match (self.shared.config.lookup)(&key) {
                    Some(Spec::Process(launch)) => Some(launch.port),
                    _ => None,
                })
                .unwrap_or(0);
            owned.insert(
                key.clone(),
                Own {
                    pid: entry.pid,
                    start_time: entry.start_time,
                    log: entry.log,
                    port,
                    started: Instant::now(),
                    listened: true,
                    watched: false,
                    stopping: false,
                    exit: None,
                    group,
                },
            );
            adopted.push(key);
        }
        let _ = self.shared.save(&owned);
        (adopted, broken)
    }

    /// Starts the service `key`. Refused while it runs or is being
    /// started, and when its port answers on 127.0.0.1 or ::1, whoever
    /// holds it. Its output goes to its log file, opened in append mode and
    /// handed to it as stdout and stderr.
    pub fn start(&self, key: &str) -> Result<(), StartError> {
        let launch = match (self.shared.config.lookup)(key) {
            None => return Err(StartError::Unknown(key.to_string())),
            Some(Spec::Reserved) => return Err(StartError::Reserved),
            Some(Spec::Docker) => return Err(StartError::NotAProcess),
            Some(Spec::Process(launch)) => launch,
        };
        if launch.cmd.is_empty() {
            return Err(StartError::NoCommand);
        }
        // The lock is held through the spawn: a double click must not pass
        // the port check twice and start two processes (v0.1).
        let mut owned = self.shared.lock();
        if owned.get(key).is_some_and(|o| o.exit.is_none()) {
            return Err(StartError::AlreadyRunning);
        }
        if is_listening(launch.port) {
            drop(owned);
            // Discovery takes a moment: not under the lock.
            return Err(StartError::PortTaken {
                port: launch.port,
                holder: holder_of(launch.port),
            });
        }
        let log = log_path(&self.shared.config.logs, key);
        let mut out =
            open_for_child(&log).map_err(|e| StartError::Log(format!("{}: {e}", log.display())))?;
        let header = strings::log_header(&now_utc(), &launch.cmd);
        out.write_all(header.as_bytes())
            .map_err(|e| StartError::Log(format!("{}: {e}", log.display())))?;
        let err = out
            .try_clone()
            .map_err(|e| StartError::Log(format!("{}: {e}", log.display())))?;

        let mut command = Command::new(&launch.cmd[0]);
        command
            .args(&launch.cmd[1..])
            .current_dir(&launch.cwd)
            .env_clear()
            .envs(&self.shared.config.env)
            // Services colour their output as on a terminal (v0.1); the
            // problem line is stripped of the colours.
            .env("FORCE_COLOR", "1")
            .envs(launch.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        os::prepare(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| StartError::Spawn(format!("{}: {e}", launch.cmd[0])))?;
        let pid = child.id();
        let start_time = live(&[pid]).first().map_or(0, |(_, t)| *t);
        let group = match os::contain(&child, pid, start_time) {
            Ok(group) => group,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(StartError::Spawn(format!("{}: {e}", launch.cmd[0])));
            }
        };
        owned.insert(
            key.to_string(),
            Own {
                pid,
                start_time,
                log,
                port: launch.port,
                started: Instant::now(),
                listened: false,
                watched: true,
                stopping: false,
                exit: None,
                group,
            },
        );
        // A failed write is reported with the exit; the service runs anyway.
        let _ = self.shared.save(&owned);
        drop(owned);

        // The exit is reported the moment it happens, without waiting for
        // the tick.
        let shared = self.shared.clone();
        let key_ref = key;
        let key = key.to_string();
        let waiter = std::thread::Builder::new()
            .name(format!("porter-wait-{pid}"))
            .spawn(move || {
                let status = child.wait();
                let (code, signal) = match &status {
                    Ok(status) => (status.code(), os::signal_of(status)),
                    Err(_) => (None, None),
                };
                shared.ended(&key, pid, code, signal);
            });
        if let Err(e) = waiter {
            // Unwatched, its exit would go unseen: do not keep it.
            let mut owned = self.shared.lock();
            if let Some(own) = owned.remove(key_ref) {
                os::force_stop(&own.group);
            }
            let _ = self.shared.save(&owned);
            return Err(StartError::Spawn(format!("cannot watch the process: {e}")));
        }
        Ok(())
    }

    /// Stops the own service `key`: its whole process group (unix) or Job
    /// Object (Windows), politely first, then by force after the grace
    /// period. Success means the port is free and the service's process
    /// ended, not that a signal was sent.
    ///
    /// No signal goes to a service that has already ended: a re-adopted
    /// leader that is gone (or a child whose exit the waiter recorded) may
    /// have left its group id free for another process.
    pub fn stop(&self, key: &str) -> Result<(), StopError> {
        let (pid, start_time, port, group, watched) = {
            let mut owned = self.shared.lock();
            let own = owned
                .get_mut(key)
                .filter(|o| o.exit.is_none())
                .ok_or(StopError::NotOurs)?;
            own.stopping = true;
            (
                own.pid,
                own.start_time,
                own.port,
                own.group.clone(),
                own.watched,
            )
        };
        // Still the same live service, checked again before every signal.
        let live_service = || {
            if watched {
                self.shared
                    .lock()
                    .get(key)
                    .is_some_and(|o| o.exit.is_none())
            } else {
                running(pid, start_time)
            }
        };
        // Ended means the leader is gone and the port is free. A zombie
        // does not count: in a container without an init that reaps, an
        // orphaned grandchild stays a zombie in the group for good.
        let gone = || !running(pid, start_time) && (port == 0 || !is_listening(port));
        let mut signalled = false;
        if live_service() {
            os::polite_stop(&group, pid);
            signalled = true;
            if !wait_until(self.shared.config.stop_grace, gone) && live_service() {
                os::force_stop(&group);
                wait_until(FORCE_WAIT, gone);
            }
        }
        // What is left of a group we signalled in this call (a worker that
        // ignored the polite signal) gets the forced one. A unix group id is
        // not reused while any process is in the group, and a job handle is
        // ours, so this cannot hit a stranger.
        if signalled && os::group_alive(&group) {
            os::force_stop(&group);
        }
        let leader_gone = !running(pid, start_time);
        if leader_gone {
            if watched {
                // The waiter thread records the exit; give it a moment.
                wait_until(FORCE_WAIT, || {
                    self.shared
                        .lock()
                        .get(key)
                        .is_some_and(|o| o.exit.is_some())
                });
            } else {
                // A re-adopted process is not our child: nothing else sees it end.
                self.shared.ended(key, pid, None, None);
            }
        } else if let Some(own) = self.shared.lock().get_mut(key) {
            // It is still running and stays ours; a later exit is a crash.
            own.stopping = false;
        }
        if port != 0 && is_listening(port) {
            return Err(StopError::PortStillTaken { port });
        }
        if !leader_gone {
            return Err(StopError::StillRunning);
        }
        Ok(())
    }

    /// Stops a process or container that is not Porter's, after the user
    /// confirmed it in the UI. The PID's start time is checked again just
    /// before the signal: the snapshot may be old and the PID reused. On
    /// unix the group is signalled only when the process leads it; a
    /// process in its parent's group (an agent's, a shell's) is signalled
    /// alone (v0.1). On Windows the one process is terminated.
    pub fn stop_foreign(&self, target: Target) -> Result<Scope, StopError> {
        let (pid, start_time) = match target {
            Target::Container(name) => {
                return (self.shared.config.stop_container)(&name)
                    .map(|()| Scope::Container)
                    .map_err(StopError::Container);
            }
            Target::Pid { pid, start_time } => (pid, start_time),
        };
        if pid == std::process::id() {
            return Err(StopError::Daemon);
        }
        let same = |pid: u32| live(&[pid]).first().map(|(_, t)| *t == start_time);
        match same(pid) {
            None => return Ok(Scope::AlreadyGone),
            Some(false) => return Err(StopError::NotTheSameProcess),
            Some(true) => {}
        }
        let scope = os::foreign_scope(pid)?;
        os::signal_foreign(pid, start_time, scope, false)?;
        let ended = || same(pid) != Some(true);
        if !wait_until(self.shared.config.stop_grace, ended) {
            os::signal_foreign(pid, start_time, scope, true)?;
            if !wait_until(FORCE_WAIT, ended) {
                return Err(StopError::StillRunning);
            }
        }
        Ok(scope)
    }

    /// The state of the own service `key`, or `None` if this daemon never
    /// started or adopted it. Whether its port listens is probed with
    /// `net::is_listening()`; the tick uses [`Supervisor::status_with`].
    pub fn status(&self, key: &str) -> Option<Status> {
        self.status_with(key, is_listening)
    }

    /// [`Supervisor::status`] with the answer to "does this port listen"
    /// from the caller. The tick passes discovery's listeners on Linux and
    /// Windows, where discovery sees every listener, and probes only on
    /// macOS, where it does not (spec §14) and a refused loopback connect
    /// returns at once. The status is computed when asked, from the time of
    /// the start: there is no timer.
    pub fn status_with(&self, key: &str, listening: impl Fn(u16) -> bool) -> Option<Status> {
        let (port, started, listened) = {
            let owned = self.shared.lock();
            let own = owned.get(key)?;
            if let Some(exit) = &own.exit {
                return Some(Status::Exited(exit.clone()));
            }
            (own.port, own.started, own.listened)
        };
        // Asked outside the lock: a probe may take a moment.
        if port != 0 && listening(port) {
            if let Some(own) = self.shared.lock().get_mut(key) {
                own.listened = true;
            }
            return Some(Status::Running);
        }
        if listened || started.elapsed() >= self.shared.config.start_timeout {
            Some(Status::Unhealthy)
        } else {
            Some(Status::Starting)
        }
    }

    /// Every own service: started by this daemon or re-adopted, ended ones
    /// included until started again. The tick reads statuses and logs
    /// from it.
    pub fn owned(&self) -> Vec<Owned> {
        self.shared
            .lock()
            .iter()
            .map(|(key, o)| Owned {
                key: key.clone(),
                pid: o.pid,
                start_time: o.start_time,
                log: o.log.clone(),
                running: o.exit.is_none(),
            })
            .collect()
    }

    /// The key of the own service `proc` belongs to: on unix its process
    /// group is the service's, on Windows it is in the service's Job Object.
    /// The supervisor decides from what it created, not from a process tree.
    pub fn owner_of(&self, proc: &ProcessInfo) -> Option<String> {
        let candidates: Vec<(String, u32, u64, bool, os::Group)> = self
            .shared
            .lock()
            .iter()
            .filter(|(_, o)| o.exit.is_none())
            .map(|(k, o)| (k.clone(), o.pid, o.start_time, o.watched, o.group.clone()))
            .collect();
        // A re-adopted service whose leader is gone owns nothing: its group
        // id may already belong to another process.
        candidates
            .into_iter()
            .find(|(_, pid, start_time, watched, group)| {
                (*watched || running(*pid, *start_time)) && os::owns(group, *pid, proc)
            })
            .map(|(key, ..)| key)
    }

    /// Notices re-adopted services that ended: they are not our children,
    /// so nothing else reports their exit. The tick calls it.
    pub fn reap(&self) {
        let candidates: Vec<(String, u32, u64)> = self
            .shared
            .lock()
            .iter()
            .filter(|(_, o)| !o.watched && o.exit.is_none())
            .map(|(key, o)| (key.clone(), o.pid, o.start_time))
            .collect();
        if candidates.is_empty() {
            return;
        }
        let pids: Vec<u32> = candidates.iter().map(|c| c.1).collect();
        let alive = live(&pids);
        for (key, pid, start_time) in candidates {
            if !alive.contains(&(pid, start_time)) {
                self.shared.ended(&key, pid, None, None);
            }
        }
    }
}

/// After the force signal, how long to wait for the end.
const FORCE_WAIT: Duration = Duration::from_secs(2);

/// Polls `done` every 50 ms until it holds or `limit` passes.
fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The (PID, start time) of those of `pids` that are running. A zombie
/// is not: it has ended and only waits for its parent to collect it. Nor is
/// an exited Windows process that stays listed while some handle to it is
/// open (`os::has_exited`, POR-38).
fn live(pids: &[u32]) -> Vec<(u32, u64)> {
    if pids.is_empty() {
        return Vec::new();
    }
    let Ok(mut sys) = sysinfo::System::new() else {
        return Vec::new();
    };
    let wanted: Vec<sysinfo::Pid> = pids.iter().map(|p| sysinfo::Pid::from_u32(*p)).collect();
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&wanted),
        true,
        sysinfo::ProcessRefreshKind::nothing().without_tasks(),
    );
    wanted
        .iter()
        .filter_map(|pid| sys.process(*pid))
        .filter(|p| {
            !matches!(
                p.status(),
                sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
            )
        })
        .filter(|p| !os::has_exited(p.pid().as_u32()))
        .map(|p| (p.pid().as_u32(), start_mark(p)))
        .collect()
}

/// Whether `pid` still runs as the process started at `start_time`.
fn running(pid: u32, start_time: u64) -> bool {
    live(&[pid]).iter().any(|(_, t)| *t == start_time)
}

/// `<logs>/<project>/<service>.log`.
pub fn log_path(logs: &Path, key: &str) -> PathBuf {
    let (project, service) = key.split_once('/').unwrap_or(("_", key));
    logs.join(project).join(format!("{service}.log"))
}

/// Who listens on `port`, from a one-shot discovery. On macOS another
/// user's process is invisible, and the holder is then unknown.
pub fn holder_of(port: u16) -> Holder {
    let Ok(mut discovery) = Discovery::new() else {
        return Holder::default();
    };
    let (listeners, table) = discovery.refresh();
    listeners
        .iter()
        .find(|l| l.port == port && l.pid != UNKNOWN_OWNER)
        .map(|l| Holder {
            pid: Some(l.pid),
            name: table.get(l.pid).map(|p| p.name.clone()),
        })
        .unwrap_or_default()
}

/// Words that mark the line of a log saying why a service crashed (v0.1).
const PROBLEM_WORDS: [&str; 7] = [
    "error",
    "ошибка",
    "eaddrinuse",
    "econnrefused",
    "exception",
    "fatal",
    "not found",
];

/// The line of the current run's log that most likely says why it ended:
/// the last one naming an error, else the last line, else the exit code.
/// Lines before the last start header belong to an earlier run.
fn problem_line(log: &Path, code: Option<i32>, signal: Option<i32>) -> String {
    let lines = tail(log, 40).unwrap_or_default();
    let run = lines
        .iter()
        .rposition(|l| l.starts_with(strings::LOG_HEADER))
        .map_or(&lines[..], |at| &lines[at + 1..]);
    let clean: Vec<String> = run
        .iter()
        .map(|l| strip_ansi(l).trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    clean
        .iter()
        .rev()
        .find(|l| {
            let lower = l.to_lowercase();
            PROBLEM_WORDS.iter().any(|w| lower.contains(w))
        })
        .or(clean.last())
        .cloned()
        .unwrap_or_else(|| strings::exit_problem(code, signal))
}

/// Drops ANSI escape sequences: colours (`FORCE_COLOR` output paints its
/// lines) and OSC sequences such as terminal hyperlinks.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            // CSI: parameters and intermediates, then one final byte @..~.
            Some('[') => {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC (hyperlinks, titles): up to BEL or ESC \.
            Some(']') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\x07' {
                        break;
                    }
                    if c == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Now, in UTC, as `YYYY-MM-DDTHH:MM:SSZ`.
fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(unix)]
#[path = "supervisor/unix.rs"]
mod os;
#[cfg(windows)]
#[path = "supervisor/windows.rs"]
mod os;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_removes_colour_codes() {
        assert_eq!(strip_ansi("\x1b[31mError: red\x1b[39m"), "Error: red");
        assert_eq!(strip_ansi("\x1b[1;32mok\x1b[0m done"), "ok done");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn strip_ansi_removes_osc_8_links() {
        // ESC ] 8 ; ; url ST text ESC ] 8 ; ; ST, ended by ESC \ or BEL.
        let link = "\x1b]8;;https://example.test/docs\x1b\\Error: see docs\x1b]8;;\x1b\\";
        assert_eq!(strip_ansi(link), "Error: see docs");
        let bel = "\x1b]8;;https://example.test\x07link\x1b]8;;\x07 done";
        assert_eq!(strip_ansi(bel), "link done");
    }

    #[test]
    fn now_utc_is_an_iso_timestamp() {
        let now = now_utc();
        assert_eq!(now.len(), 20, "{now}");
        assert!(now.starts_with("20") && now.ends_with('Z') && &now[10..11] == "T");
    }

    #[test]
    fn log_path_is_project_then_service() {
        assert_eq!(
            log_path(Path::new("/logs"), "my project/web"),
            Path::new("/logs/my project/web.log")
        );
    }

    /// A process that ends at once and needs no shell setup.
    fn short_lived() -> std::process::Command {
        if cfg!(windows) {
            let mut command = crate::daemon::spawn::quiet("cmd");
            command.args(["/C", "exit 0"]);
            command
        } else {
            crate::daemon::spawn::quiet("true")
        }
    }

    /// POR-38: on Windows an exited process stays in the process list, with
    /// its creation time, while any handle to it is open; the `Child` held
    /// here is one. It has ended all the same: on unix `wait` reaped it.
    #[test]
    fn live_leaves_out_an_exited_process_still_held() {
        let mut held = short_lived().spawn().expect("start a short process");
        held.wait().expect("it exits");
        assert_eq!(live(&[held.id()]), Vec::new());
    }
}
