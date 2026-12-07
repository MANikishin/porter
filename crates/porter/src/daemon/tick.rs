//! The daemon's loop (spec §7.1): one tick every 2 s, and one at once when
//! an own service exits or Docker reports a change. A tick reads the
//! registry if it changed, notices re-adopted services that ended, reads
//! the listening sockets, checks health, collects metrics while the panel
//! is connected, runs `reconcile`, rotates the logs of own services, and
//! publishes the snapshot when it changed.
//!
//! The daemon is also the API's [`Backend`]: it starts and stops services
//! through the supervisor (Docker services through the Docker Engine API),
//! and serves the logs of registry services only.
//!
//! Lock discipline (plan T11, "Wiring from T9"): the tick's state sits in
//! one mutex, the registry for the supervisor's lookup in another, and
//! neither is held while the supervisor stops, reaps or drops anything:
//! the supervisor's `on_child_exit` only wakes the loop.
//!
//! The registry watch has a mutex of its own (POR-31), so an action that
//! looks a key up (`start`, `stop`, the logs) polls the file without waiting
//! for a tick's discovery, health checks or metrics. Lock order: `core`,
//! then `watch`, then `registry`; the watch's lock is held only for a `stat`
//! (and a read when the file changed), never while `core` is taken.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, SystemTime};

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::Notify;

use super::api::{Backend, ForeignTarget, Hub, LogLines};
use super::discovery::{Discovery, Listener, ProcessTable};
use super::docker::{self, Container, ContainerList, Docker, LogStart, Stats};
use super::health::{Checked, Health};
use super::login_env::Env;
use super::logs::{self, Follower, FOLLOW_INTERVAL};
use super::metrics;
use super::reconcile::{self, Context, OwnExit, OwnService, OwnServices, OwnStatus};
use super::snapshot::Snapshot;
use super::state::Broken;
use super::supervisor::{
    Config, Launch, Scope, Spec, StartError, Status, StopError, Supervisor, Target,
};
use super::watch::RegistryWatch;
use crate::paths::{canonical, plain, PorterPaths};
use crate::registry::book::{self as booking, ReleaseError};
use crate::registry::model::{
    Activity, Allocation, DockerTarget, Registry, Service, ServiceKey, ServiceKind, Settings,
};
use crate::registry::rules::expand_home;
use crate::registry::writer;
use crate::strings::daemon as msg;
use crate::strings::registry as rmsg;

/// The steady tick (spec §7.1).
pub const TICK_EVERY: Duration = Duration::from_secs(2);

/// How long the first container list may take at start.
pub const FIRST_LIST_WAIT: Duration = Duration::from_secs(2);

/// How long reading a Docker log's tail may take, whatever the engine does.
const DOCKER_TAIL_DEADLINE: Duration = Duration::from_secs(5);

/// At most this many lines of a followed Docker log go out as one event.
const DOCKER_LOG_BATCH: usize = 512;

/// What the daemon is built from.
pub struct DaemonOptions {
    pub paths: PorterPaths,
    /// The user's home folder, for `~` in the registry.
    pub home: Option<PathBuf>,
    /// The login environment services start with.
    pub env: Env,
    pub docker: Docker,
    pub health: Health,
    /// The supervisor's start timeout (60 s; shorter in tests).
    pub start_timeout: Duration,
}

/// The tick's state.
struct Core {
    discovery: Discovery,
    health: Health,
    /// Present only while the panel is connected (spec §7.7).
    metrics: Option<metrics::Metrics>,
    last: Option<Snapshot>,
    procs: ProcessTable,
}

/// The always-on daemon, without its HTTP server and loop (`run`).
pub struct Daemon {
    hub: Arc<Hub>,
    supervisor: Arc<Supervisor>,
    docker: Docker,
    runtime: tokio::runtime::Handle,
    core: Mutex<Core>,
    /// The registry file; polled by the tick and before an action's lookup.
    watch: Mutex<RegistryWatch>,
    /// The registry the supervisor's lookup reads (a copy of the watch's).
    registry: Arc<RwLock<Option<Registry>>>,
    containers: Arc<Mutex<ContainerList>>,
    stats: Arc<Mutex<BTreeMap<String, Stats>>>,
    wake: Arc<Notify>,
    ticks: AtomicU64,
    home: PathBuf,
    env: Env,
    /// `<home>/logs`, where own services log.
    logs_root: PathBuf,
    /// The registry file and its lock, for the panel's edits.
    paths: PorterPaths,
}

/// The background tasks of [`Daemon::run`]; dropping it stops them.
pub struct Running {
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Aborts a task when dropped: the guard of a Docker log follower.
struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Daemon {
    /// Must be called inside a tokio runtime; the daemon keeps its handle
    /// for the Docker calls of blocking threads.
    pub fn new(options: DaemonOptions) -> std::io::Result<Arc<Daemon>> {
        let runtime = tokio::runtime::Handle::try_current().map_err(std::io::Error::other)?;
        let home = options.home.clone().unwrap_or_default();
        let registry: Arc<RwLock<Option<Registry>>> = Arc::default();
        let wake = Arc::new(Notify::new());

        let lookup_registry = registry.clone();
        let lookup_home = home.clone();
        let lookup = move |key: &str| {
            let registry = lookup_registry.read().unwrap_or_else(|e| e.into_inner());
            spec_for(registry.as_ref()?, key, &lookup_home)
        };
        let mut config = Config::new(
            options.paths.logs.clone(),
            options.paths.state.clone(),
            options.env.clone(),
            lookup,
        );
        config.start_timeout = options.start_timeout;
        // Only a wake-up: it takes no lock the tick or an action holds.
        let woken = wake.clone();
        config.on_child_exit = Box::new(move |_| woken.notify_one());
        let (docker, handle) = (options.docker.clone(), runtime.clone());
        // Called from the API's blocking threads, never from the runtime's.
        config.stop_container = Box::new(move |name| handle.block_on(docker.stop(name)));

        Ok(Arc::new(Daemon {
            hub: Arc::new(Hub::new()),
            supervisor: Arc::new(Supervisor::new(config)),
            docker: options.docker,
            runtime,
            core: Mutex::new(Core {
                discovery: Discovery::new()?,
                health: options.health,
                metrics: None,
                last: None,
                procs: ProcessTable::default(),
            }),
            watch: Mutex::new(RegistryWatch::new(
                options.paths.registry.clone(),
                options.home.clone(),
            )),
            registry,
            containers: Arc::new(Mutex::new(ContainerList {
                available: false,
                containers: Vec::new(),
            })),
            stats: Arc::default(),
            wake,
            ticks: AtomicU64::new(0),
            home,
            env: options.env,
            logs_root: options.paths.logs.clone(),
            paths: options.paths.clone(),
        }))
    }

    /// Re-adopts the services in `state.json` (spec §7.5). The registry is
    /// read first: it runs before the first tick, and the supervisor's
    /// lookup gives the port of a service whose `state.json` entry has none
    /// (POR-36).
    pub fn adopt(&self) -> (Vec<String>, Option<Broken>) {
        drop(self.poll_registry());
        self.supervisor.adopt()
    }

    /// Reads the container list once, before the first tick, so a running
    /// Docker is not shown as down until its event stream answers. Waits at
    /// most [`FIRST_LIST_WAIT`]: a silent engine does not hold the start up.
    pub fn load_containers(&self) {
        let docker = &self.docker;
        let listed = self
            .runtime
            .block_on(async { tokio::time::timeout(FIRST_LIST_WAIT, docker.containers()).await });
        if let Ok(containers) = listed {
            *self.containers.lock().unwrap_or_else(|e| e.into_inner()) = ContainerList {
                available: docker.state().is_available(),
                containers,
            };
        }
    }

    pub fn hub(&self) -> Arc<Hub> {
        self.hub.clone()
    }

    /// Ticks done so far.
    pub fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::SeqCst)
    }

    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts the loop on the current runtime: a tick every `every` and at
    /// once when woken (an own service exited, Docker changed), the Docker
    /// container list from its event stream, and Docker stats while the
    /// panel is connected.
    pub fn run(self: Arc<Self>, every: Duration) -> Running {
        let mut tasks = Vec::new();

        let daemon = self.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                let ticking = daemon.clone();
                let _ = tokio::task::spawn_blocking(move || ticking.tick()).await;
                tokio::select! {
                    _ = tokio::time::sleep(every) => {}
                    _ = daemon.wake.notified() => {}
                }
            }
        }));

        let daemon = self.clone();
        tasks.push(tokio::spawn(async move {
            let docker = daemon.docker.clone();
            let mut lists = std::pin::pin!(docker.watch());
            while let Some(list) = lists.next().await {
                *daemon.containers.lock().unwrap_or_else(|e| e.into_inner()) = list;
                daemon.wake.notify_one();
            }
        }));

        let daemon = self;
        tasks.push(tokio::spawn(async move {
            let mut open: BTreeMap<String, tokio::task::JoinHandle<()>> = BTreeMap::new();
            loop {
                tokio::time::sleep(every.min(TICK_EVERY)).await;
                // Stats are a stream: held only while somebody looks (spec §7.7).
                let wanted: BTreeSet<String> = if daemon.hub.clients() > 0 {
                    let list = daemon.containers.lock().unwrap_or_else(|e| e.into_inner());
                    list.containers.iter().map(|c| c.name.clone()).collect()
                } else {
                    BTreeSet::new()
                };
                open.retain(|name, task| {
                    let keep = wanted.contains(name) && !task.is_finished();
                    if !keep {
                        task.abort();
                        daemon
                            .stats
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(name);
                    }
                    keep
                });
                for name in wanted {
                    if open.contains_key(&name) {
                        continue;
                    }
                    let (docker, stats, key) =
                        (daemon.docker.clone(), daemon.stats.clone(), name.clone());
                    open.insert(
                        name,
                        tokio::spawn(async move {
                            let mut samples = std::pin::pin!(docker.stats(&key));
                            while let Some(sample) = samples.next().await {
                                if let Ok(sample) = sample {
                                    stats
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .insert(key.clone(), sample);
                                }
                            }
                        }),
                    );
                }
            }
        }));

        Running { tasks }
    }

    /// One tick on the calling (blocking) thread; returns the snapshot and
    /// publishes it when it changed.
    pub fn tick(&self) -> Snapshot {
        let mut core = self.core();
        let (registry, registry_state) = {
            let watch = self.poll_registry();
            let registry = watch.registry().cloned().unwrap_or_else(empty_registry);
            (registry, watch.state().clone())
        };
        // Re-adopted services that ended (our own children report at once).
        self.supervisor.reap();
        let (listeners, procs) = core.discovery.refresh();
        let (docker_ok, containers) = {
            let list = self.containers.lock().unwrap_or_else(|e| e.into_inner());
            (list.available, list.containers.clone())
        };
        let listening: BTreeSet<u16> = listeners
            .iter()
            .map(|l| l.port)
            .chain(containers.iter().flat_map(|c| c.ports.iter().copied()))
            .collect();

        let own = self.own_services(&listeners, &procs, &listening);
        let checked: Vec<Checked> = registry
            .services()
            .filter_map(|(key, s, _)| {
                s.health.as_ref().map(|h| Checked {
                    key: key.0,
                    port: s.port,
                    path: h.http.clone(),
                })
            })
            .collect();
        let now = now_ms();
        let unhealthy = core
            .health
            .check(now, &checked, &|p| listening.contains(&p))
            .clone();

        // CPU and RAM only while the panel is connected (spec §14).
        let metrics = if self.hub.clients() > 0 {
            if core.metrics.is_none() {
                core.metrics = metrics::Metrics::new().ok();
            }
            core.metrics.as_mut().map(|m| reconcile::Metrics {
                processes: m.refresh(),
                containers: self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            })
        } else {
            core.metrics = None;
            None
        };

        let home = canonical(&self.home);
        let project_paths: Vec<(String, PathBuf)> = registry
            .projects
            .iter()
            .filter_map(|p| {
                let path = expand_home(p.path.as_deref()?, Some(&self.home))?;
                Some((p.id.clone(), canonical(&path)))
            })
            .collect();
        let system_paths: Vec<PathBuf> = registry
            .settings
            .system_paths
            .iter()
            .filter_map(|p| expand_home(p, Some(&self.home)))
            .map(|p| canonical(&p))
            .collect();
        // Discovery sees every listener on Linux and Windows; on macOS it
        // misses other users' listeners, so registry ports it does not show
        // are probed (plan T8, "Platform scope"), in one batch per tick
        // without a thread per connect (plan T14).
        let probe: Option<reconcile::Probe> = if cfg!(target_os = "macos") {
            Some(&crate::net::listening_among)
        } else {
            None
        };
        let ctx = Context {
            now_ms: now,
            registry: registry_state,
            home,
            project_paths: &project_paths,
            system_paths: &system_paths,
            self_pid: Some(std::process::id()),
            probe,
            env: &|k| std::env::var_os(k),
            unhealthy: &unhealthy,
            metrics: metrics.as_ref(),
        };
        let snapshot = reconcile::reconcile(
            &registry,
            &listeners,
            &procs,
            &containers,
            &own,
            docker_ok,
            &ctx,
        );

        // Rotation of own services' logs runs on the tick (spec §7.6).
        for o in self.supervisor.owned().iter().filter(|o| o.running) {
            if let Err(e) = logs::rotate_if_needed(&o.log) {
                super::log::line(&msg::rotate_failed(
                    &o.log.display().to_string(),
                    &e.to_string(),
                ));
            }
        }
        core.last = Some(snapshot.clone());
        core.procs = procs;
        drop(core);
        self.publish(&snapshot);
        self.ticks.fetch_add(1, Ordering::SeqCst);
        snapshot
    }

    /// Publishes the snapshot when it changed, apart from its time.
    fn publish(&self, snapshot: &Snapshot) {
        let json = serde_json::to_string(snapshot).unwrap_or_default();
        let mut timeless = snapshot.clone();
        timeless.at = 0;
        let signature = serde_json::to_string(&timeless).unwrap_or_default();
        self.hub.publish(json, signature);
    }

    /// The supervisor's view of its own services, for reconcile.
    fn own_services(
        &self,
        listeners: &[Listener],
        procs: &ProcessTable,
        listening: &BTreeSet<u16>,
    ) -> OwnServices {
        let mut own = OwnServices::default();
        for o in self.supervisor.owned() {
            // Discovery sees our own listeners on every OS: no probe.
            let Some(status) = self
                .supervisor
                .status_with(&o.key, |p| listening.contains(&p))
            else {
                continue;
            };
            let status = match status {
                Status::Starting => OwnStatus::Starting,
                Status::Running => OwnStatus::Running,
                Status::Unhealthy => OwnStatus::Unhealthy,
                Status::Exited(e) => OwnStatus::Exited(OwnExit {
                    code: e.code,
                    signal: e.signal,
                    by_us: e.by_us,
                    problem: e.problem,
                }),
            };
            own.services.insert(
                o.key,
                OwnService {
                    pid: o.pid,
                    start_time: o.start_time,
                    status,
                },
            );
        }
        let mut seen = BTreeSet::new();
        for l in listeners {
            if !seen.insert(l.pid) {
                continue;
            }
            if let Some(key) = procs.get(l.pid).and_then(|p| self.supervisor.owner_of(p)) {
                own.listener_owners.insert(l.pid, key);
            }
        }
        own
    }

    /// Rereads the registry file if it changed, and hands the last valid
    /// registry to the supervisor's lookup; returns the watch, still locked.
    fn poll_registry(&self) -> MutexGuard<'_, RegistryWatch> {
        let mut watch = self.watch.lock().unwrap_or_else(|e| e.into_inner());
        if watch.poll() {
            *self.registry.write().unwrap_or_else(|e| e.into_inner()) = watch.registry().cloned();
        }
        watch
    }

    /// The registry's project and service for `key`, if it has one. The
    /// file is polled first: a service `porter add` wrote a moment ago is
    /// found before the next tick (POR-31). It takes only the watch's lock,
    /// never `core`: a lookup does not wait for a tick's health checks.
    fn find(&self, key: &str) -> Option<(crate::registry::model::Project, Service)> {
        let watch = self.poll_registry();
        let (project, service) = find(watch.registry()?, key)?;
        Some((project.clone(), service.clone()))
    }

    /// The running container a registry `docker` service owns.
    fn container_of(
        &self,
        project: &crate::registry::model::Project,
        target: &DockerTarget,
    ) -> Option<Container> {
        let target = docker_target(project, target, &self.home)?;
        let list = self.containers.lock().unwrap_or_else(|e| e.into_inner());
        list.containers
            .iter()
            .find(|c| docker::owns(&target, c))
            .cloned()
    }

    /// The last `n` lines of a container's log, with the engine's
    /// timestamps. Not followed, so the read ends; the deadline is for an
    /// engine that stopped answering, and what came before it is kept.
    fn docker_tail(&self, container: &str, n: usize) -> Vec<docker::LogLine> {
        let lines = self.runtime.block_on(async {
            let mut lines = Vec::new();
            let mut stream = std::pin::pin!(self.docker.log_tail_stamped(container, n));
            let deadline = tokio::time::Instant::now() + DOCKER_TAIL_DEADLINE;
            while let Ok(Some(item)) = tokio::time::timeout_at(deadline, stream.next()).await {
                lines.extend(item.ok());
            }
            lines
        });
        let skip = lines.len().saturating_sub(n);
        lines.into_iter().skip(skip).collect()
    }

    /// Follows a container's log into `lines` from `start` until the
    /// returned guard is dropped. A Docker log is read only while it is
    /// shown (spec §7.6).
    fn docker_follow(&self, container: String, start: LogStart, lines: LogLines) -> Box<dyn Send> {
        let docker = self.docker.clone();
        let task = self.runtime.spawn(async move {
            // In batches of what arrived together: a busy container is not
            // one event per line.
            let stream = docker
                .log_follow(&container, start)
                .ready_chunks(DOCKER_LOG_BATCH);
            let mut stream = std::pin::pin!(stream);
            while let Some(items) = stream.next().await {
                let batch: Vec<String> = items.into_iter().filter_map(Result::ok).collect();
                // Never blocks: a full stream drops lines.
                if !batch.is_empty() && lines.try_send(batch).is_err() && lines.is_closed() {
                    break;
                }
            }
        });
        Box::new(AbortOnDrop(task.abort_handle()))
    }

    /// `<logs>/<project>/<service>.log`, as the supervisor writes it; only
    /// for keys found in the registry.
    fn log_path(&self, key: &str) -> Option<PathBuf> {
        let (project, service) = key.split_once('/')?;
        Some(self.logs_root.join(project).join(format!("{service}.log")))
    }
}

/// The registry service `key` (a project service or one of an open
/// activity), with its project.
fn find<'a>(
    registry: &'a Registry,
    key: &str,
) -> Option<(&'a crate::registry::model::Project, &'a Service)> {
    let (project_id, service_id) = key.split_once('/')?;
    let project = registry.projects.iter().find(|p| p.id == project_id)?;
    let service = project
        .services
        .iter()
        .chain(project.activities.iter().flat_map(|a| a.services.iter()))
        .find(|s| s.id == service_id)?;
    Some((project, service))
}

/// What the supervisor needs to know about `key` (plan T11, "Wiring from
/// T9"): a process gets its command, its folder (`cwd` against the
/// project's `path`) and its variables.
fn spec_for(registry: &Registry, key: &str, home: &Path) -> Option<Spec> {
    let (project, service) = find(registry, key)?;
    Some(match &service.kind {
        ServiceKind::Reserved => Spec::Reserved,
        ServiceKind::Docker(_) => Spec::Docker,
        ServiceKind::Process { cmd, cwd } => Spec::Process(Launch {
            port: service.port,
            cmd: cmd.clone(),
            cwd: service_folder(project, cwd.as_deref(), home)?,
            env: service
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }),
    })
}

/// A service's folder: `cwd` as written when absolute or `~`, else against
/// the project's `path`; the project's `path` when there is no `cwd`.
fn service_folder(
    project: &crate::registry::model::Project,
    cwd: Option<&str>,
    home: &Path,
) -> Option<PathBuf> {
    let base = project
        .path
        .as_deref()
        .and_then(|p| expand_home(p, Some(home)))
        .map(|p| plain(&p));
    let folder = match cwd {
        Some(c) if c.starts_with('~') || Path::new(c).is_absolute() => expand_home(c, Some(home)),
        Some(c) => Some(base?.join(c)),
        None => base,
    };
    // The child gets the plain form: a verbatim `\\?\` cwd breaks npm and
    // cmd, and `.` components are left out.
    folder.map(|f| plain(&f))
}

/// A registry `docker` target with its compose file made absolute against
/// the project's `path`.
fn docker_target(
    project: &crate::registry::model::Project,
    target: &DockerTarget,
    home: &Path,
) -> Option<docker::Target> {
    Some(match target {
        DockerTarget::Container(name) => docker::Target::Name(name.clone()),
        DockerTarget::Compose { file, service } => docker::Target::Compose {
            file: service_folder(project, Some(file), home)?,
            service: service.clone(),
        },
    })
}

fn empty_registry() -> Registry {
    Registry {
        version: 2,
        settings: Settings::default(),
        allocation: Allocation {
            block_size: 10,
            first_block: 7720,
        },
        avoid: Vec::new(),
        projects: Vec::new(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn ok() -> Value {
    json!({ "ok": true })
}

fn err(error: String) -> Value {
    json!({ "ok": false, "error": error })
}

fn start_error(key: &str, e: StartError) -> String {
    match e {
        StartError::Unknown(k) => msg::no_service(&k),
        StartError::Reserved => msg::RESERVED.to_string(),
        StartError::NotAProcess => msg::not_a_process(key),
        StartError::NoCommand => msg::no_command(key),
        StartError::AlreadyRunning => msg::ALREADY_RUNNING.to_string(),
        StartError::PortTaken { port, holder } => msg::port_taken(port, &holder.to_string()),
        StartError::Log(e) => msg::cannot_log(&e),
        StartError::Spawn(e) => msg::did_not_start(&e),
    }
}

fn stop_error(e: StopError) -> String {
    match e {
        StopError::NotOurs => msg::NOT_OURS.to_string(),
        StopError::Daemon => msg::NOT_ITSELF.to_string(),
        StopError::PortStillTaken { port } => msg::port_still_taken(port),
        StopError::NotTheSameProcess => msg::NOT_THE_SAME.to_string(),
        StopError::StillRunning => msg::STILL_RUNNING.to_string(),
        StopError::Signal(e) | StopError::Container(e) => e,
    }
}

/// One panel edit through the T3 writer; the caller checked the parameters.
fn apply_edit(
    paths: &PorterPaths,
    op: &str,
    params: &[(String, String)],
    today: &str,
) -> Result<(), String> {
    let get = |name: &str| {
        params
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let need = |name: &str| get(name).ok_or_else(|| crate::strings::api::need_param(name));
    let written = match op {
        "service" => {
            let key = ServiceKey(need("key")?.to_string());
            let title = get("title");
            let port = match get("port") {
                Some(p) => Some(
                    p.parse::<u16>()
                        .map_err(|_| crate::strings::api::BAD_PORT.to_string())?,
                ),
                None => None,
            };
            writer::edit(paths, |doc| doc.update_service_fields(&key, title, port))
        }
        "delete-service" => {
            let key = ServiceKey(need("key")?.to_string());
            writer::edit(paths, |doc| doc.delete_service(&key))
        }
        "delete-project" => {
            let project = need("project")?;
            writer::edit(paths, |doc| doc.delete_project(project))
        }
        "activity" => {
            let (project, id, title) = (need("project")?, need("id")?, need("title")?);
            writer::edit(paths, |doc| {
                doc.add_activity(
                    project,
                    Activity {
                        id: id.to_string(),
                        title: title.to_string(),
                        opened: today.to_string(),
                        released: None,
                        services: Vec::new(),
                    },
                )
            })
        }
        "release" => {
            // The CLI's release: refused while a port of the activity listens,
            // whoever holds it, so no running service leaves the panel (spec §5).
            let (project, activity) = (need("project")?, need("activity")?);
            let refused = writer::edit(paths, |doc| {
                match booking::release(doc, project, activity, today, &crate::net::is_listening) {
                    Ok(_) => Ok(None),
                    Err(ReleaseError::Edit(e)) => Err(e),
                    Err(refusal) => Ok(Some(refusal)),
                }
            })
            .map_err(|e| e.to_string())?;
            return match refused {
                None => Ok(()),
                Some(ReleaseError::NoProject(id)) => Err(rmsg::edit_no_project(&id)),
                Some(ReleaseError::NoActivity { project, activity }) => {
                    Err(rmsg::edit_no_activity(&project, &activity))
                }
                Some(ReleaseError::Listening(ports)) => {
                    Err(crate::strings::cli::release_listening(
                        &ports
                            .iter()
                            .map(u16::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                    ))
                }
                Some(ReleaseError::Edit(e)) => Err(e.to_string()),
            };
        }
        _ => return Err(crate::strings::api::NO_ACTION.to_string()),
    };
    written.map_err(|e| e.to_string())
}

/// What a foreign stop may signal, decided from the server's own snapshot:
/// a foreign row with `canStop`, or a service row that needs confirmation.
/// A PID goes with the start time the snapshot saw, from the first row that
/// has one, so a PID that changed hands is never signalled.
fn allowed_target(snapshot: &Snapshot, target: &ForeignTarget) -> Option<Target> {
    let foreign = snapshot.foreign.iter().filter(|f| f.can_stop);
    match target {
        ForeignTarget::Pid(pid) => foreign
            .filter(|f| f.pid == Some(*pid))
            .map(|f| f.start_time)
            .chain(
                snapshot
                    .services
                    .iter()
                    .filter(|s| s.can_stop && s.stop_needs_confirm && s.pid == Some(*pid))
                    .map(|s| s.start_time),
            )
            .flatten()
            .next()
            .map(|start_time| Target::Pid {
                pid: *pid,
                start_time,
            }),
        ForeignTarget::Container(name) => {
            let known = foreign
                .clone()
                .any(|f| f.container.as_deref() == Some(name))
                || snapshot.services.iter().any(|s| {
                    s.can_stop && s.stop_needs_confirm && s.container.as_deref() == Some(name)
                });
            known.then(|| Target::Container(name.clone()))
        }
    }
}

impl Backend for Daemon {
    fn edit(&self, op: &str, params: &[(String, String)]) -> Value {
        let result = apply_edit(&self.paths, op, params, &crate::clock::today());
        // The watch reads the new file on this tick: the panel sees it at once.
        self.tick();
        result.map_or_else(err, |()| ok())
    }

    fn start(&self, key: &str) -> Value {
        let Some((project, service)) = self.find(key) else {
            return err(msg::no_service(key));
        };
        let result = match &service.kind {
            ServiceKind::Docker(target) => {
                let started = match target {
                    DockerTarget::Container(name) => self.runtime.block_on(self.docker.start(name)),
                    DockerTarget::Compose { .. } => {
                        match docker_target(&project, target, &self.home) {
                            Some(docker::Target::Compose {
                                file,
                                service: name,
                            }) => {
                                let cwd = file.parent().map(Path::to_path_buf).unwrap_or_default();
                                self.runtime
                                    .block_on(self.docker.compose_up(&file, &name, &cwd, &self.env))
                            }
                            _ => Err(msg::no_path(&project.id)),
                        }
                    }
                };
                started.map_or_else(err, |()| ok())
            }
            ServiceKind::Process { cwd, .. }
                if service_folder(&project, cwd.as_deref(), &self.home).is_none() =>
            {
                err(msg::no_path(&project.id))
            }
            _ => self
                .supervisor
                .start(key)
                .map_or_else(|e| err(start_error(key, e)), |()| ok()),
        };
        // The result goes out after a tick, so the panel sees the new state.
        self.tick();
        result
    }

    fn stop(&self, key: &str) -> Value {
        let Some((project, service)) = self.find(key) else {
            return err(msg::no_service(key));
        };
        let result = match &service.kind {
            ServiceKind::Docker(target) => match self.container_of(&project, target) {
                Some(c) => self
                    .runtime
                    .block_on(self.docker.stop(&c.name))
                    .map_or_else(err, |()| ok()),
                None => ok(), // nothing runs
            },
            _ => self
                .supervisor
                .stop(key)
                .map_or_else(|e| err(stop_error(e)), |()| ok()),
        };
        self.tick();
        result
    }

    fn stop_foreign(&self, target: ForeignTarget) -> Value {
        // The server decides from its own snapshot what may be stopped;
        // the client's word is not taken (v0.1).
        let allowed = {
            let core = self.core();
            let Some(snapshot) = &core.last else {
                return err(msg::NOT_STOPPABLE.to_string());
            };
            allowed_target(snapshot, &target)
        };
        let Some(target) = allowed else {
            return err(msg::NOT_STOPPABLE.to_string());
        };
        let result = match self.supervisor.stop_foreign(target) {
            Ok(Scope::Group) => json!({ "ok": true, "scope": "group" }),
            Ok(Scope::Process) => json!({ "ok": true, "scope": "process" }),
            Ok(Scope::AlreadyGone) => json!({ "ok": true, "detail": msg::ALREADY_GONE }),
            Ok(Scope::Container) => ok(),
            Err(e) => err(stop_error(e)),
        };
        self.tick();
        result
    }

    fn log_tail(&self, key: &str, n: usize) -> Vec<String> {
        // Only a key of the current registry: any other string would build
        // a path outside the log folder (v0.1).
        let Some((project, service)) = self.find(key) else {
            return Vec::new();
        };
        match &service.kind {
            ServiceKind::Docker(target) => {
                let Some(c) = self.container_of(&project, target) else {
                    return Vec::new();
                };
                self.docker_tail(&c.name, n)
                    .into_iter()
                    .map(|line| line.text)
                    .collect()
            }
            _ => self
                .log_path(key)
                .and_then(|path| logs::tail(&path, n).ok())
                .unwrap_or_default(),
        }
    }

    fn follow_log(&self, key: &str, lines: LogLines) -> Option<Box<dyn Send>> {
        let (_, service) = self.find(key)?;
        match &service.kind {
            // Through the same tail as an event stream, so the follow starts
            // where the log was when it was asked for, with no gap (POR-35):
            // one line of tail is only the place to start from, not sent.
            ServiceKind::Docker(_) => self.open_log(key, 1, lines).1,
            _ => {
                let path = self.log_path(key)?;
                let handle = Follower::spawn(
                    &path,
                    FOLLOW_INTERVAL,
                    // Never blocks: a full stream drops lines.
                    move |batch| {
                        let _ = lines.try_send(batch);
                    },
                    |e| super::log::line(&msg::follow_failed(&format!("{e:?}"))),
                )
                .ok()?;
                Some(Box::new(handle))
            }
        }
    }

    fn open_log(
        &self,
        key: &str,
        n: usize,
        lines: LogLines,
    ) -> (Vec<String>, Option<Box<dyn Send>>) {
        let docker = self
            .find(key)
            .and_then(|(project, service)| match &service.kind {
                ServiceKind::Docker(target) => Some(self.container_of(&project, target)),
                _ => None,
            });
        match docker {
            // A Docker log: the follow starts where the tail ended, so the
            // lines printed between the two requests are sent, once (POR-35).
            Some(Some(c)) => {
                let tail = self.docker_tail(&c.name, n);
                let start = LogStart::after_tail(&tail, n);
                let guard = self.docker_follow(c.name, start, lines);
                (
                    tail.into_iter().map(|line| line.text).collect(),
                    Some(guard),
                )
            }
            Some(None) => (Vec::new(), None),
            None => (self.log_tail(key, n), self.follow_log(key, lines)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::snapshot::{ForeignView, RegistryState};
    use crate::daemon::supervisor::Spec;

    fn row(pid: u32, start_time: Option<u64>) -> ForeignView {
        ForeignView {
            port: 41000,
            ports: vec![41000],
            pid: Some(pid),
            pgid: None,
            container: None,
            command: "example-server".into(),
            cwd: None,
            guess: None,
            avoid: None,
            can_stop: true,
            start_time,
            cpu: None,
            rss: None,
        }
    }

    fn snapshot(foreign: Vec<ForeignView>) -> Snapshot {
        Snapshot {
            at: 0,
            registry: RegistryState {
                ok: true,
                file: "registry.yaml".into(),
                errors: Vec::new(),
            },
            docker_ok: false,
            services: Vec::new(),
            foreign,
            system: Vec::new(),
            crashed: 0,
            activities: Vec::new(),
            projects: Vec::new(),
            block_size: 10,
        }
    }

    /// A registry with project `demo` at `path` and service `web` in `cwd`.
    fn registry_at(path: &str, cwd: &str) -> Registry {
        let text = format!(
            "version: 2\nallocation: {{ block_size: 10, first_block: 41000 }}\nprojects:\n  - id: demo\n    title: Demo\n    path: {path:?}\n    blocks: [41000]\n    services:\n      - {{ port: 41000, id: web, kind: process, cmd: [node, server.js], cwd: {cwd:?} }}\n"
        );
        crate::registry::parse::parse_all(&text).unwrap().0
    }

    fn launch_cwd(registry: &Registry) -> PathBuf {
        match spec_for(registry, "demo/web", Path::new("/home/demo")) {
            Some(Spec::Process(launch)) => launch.cwd,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn launch_cwd_has_no_dot_components() {
        let base = std::env::temp_dir().join("demo project");
        // As text: `Path` equality skips `.` components, the child does not.
        let cwd = launch_cwd(&registry_at(&base.display().to_string(), "."));
        assert_eq!(cwd.as_os_str(), base.as_os_str());
        let cwd = launch_cwd(&registry_at(&base.display().to_string(), "./web"));
        assert_eq!(cwd.as_os_str(), base.join("web").as_os_str());
    }

    /// A verbatim path from `std::fs::canonicalize` (or written so in the
    /// registry) reaches the child as the plain path a shell would give it:
    /// npm and cmd break on `\\?\`.
    #[cfg(windows)]
    #[test]
    fn launch_cwd_is_never_verbatim_on_windows() {
        let cwd = launch_cwd(&registry_at(r"\\?\C:\work\demo project", "."));
        assert_eq!(cwd.as_os_str(), r"C:\work\demo project");
        let cwd = launch_cwd(&registry_at(r"C:\work\demo", r"\\?\D:\other\web"));
        assert_eq!(cwd.as_os_str(), r"D:\other\web");
    }

    #[test]
    fn a_foreign_stop_takes_the_row_with_a_start_time() {
        // One process listening on two addresses: the first row has no start
        // time (the process table missed it), the second has one.
        let snap = snapshot(vec![row(4242, None), row(4242, Some(77))]);
        assert_eq!(
            allowed_target(&snap, &ForeignTarget::Pid(4242)),
            Some(Target::Pid {
                pid: 4242,
                start_time: 77
            })
        );
        assert_eq!(
            allowed_target(&snapshot(vec![row(4242, None)]), &ForeignTarget::Pid(4242)),
            None
        );
        assert_eq!(allowed_target(&snap, &ForeignTarget::Pid(4243)), None);
    }
}
