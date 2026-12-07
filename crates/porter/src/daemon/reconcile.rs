//! `reconcile`: the pure status function (spec §7.2, plan T8). Registry +
//! listeners + processes + containers + own services → [`Snapshot`].
//!
//! Ported from v0.1 `src/daemon/reconcile.ts` with its table of tests
//! (`crates/porter/tests/reconcile.rs`). Nothing here touches the system:
//! the connect probe for ports with no visible owner, the health checks, the
//! canonical project and system paths and the metrics all come in as data,
//! prepared by the tick (T11).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::classify::{classify_for, Class, Os};
use super::discovery::{Listener, ProcessInfo, ProcessTable, UNKNOWN_OWNER};
use super::docker::{self, Container, Stats};
use super::process_tree::{forest_usage, tree_usage};
use super::snapshot::{
    ActivityView, ForeignView, ProjectView, RegistryState, ServiceView, Snapshot, Status,
};
use crate::registry::model::{Activity, DockerTarget, Project, Registry, Service, ServiceKind};
use crate::registry::rules::expand_home;
use crate::strings::reconcile as msg;

/// The services this daemon started, as the supervisor (T9) reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnServices {
    /// By service key (`<project>/<service>`), as in `state.json`.
    pub services: BTreeMap<String, OwnService>,
    /// The own service each listener PID belongs to: `Supervisor::owner_of`
    /// for every listener's process (its process group on unix, its Job
    /// Object on Windows).
    pub listener_owners: BTreeMap<u32, String>,
}

/// One own service: the PID and start time from `state.json`, and the
/// supervisor's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnService {
    pub pid: u32,
    pub start_time: u64,
    pub status: OwnStatus,
}

/// The supervisor's `Status`: it decides `Starting` against its start
/// timeout, so reconcile needs no clock for that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnStatus {
    Starting,
    Running,
    Unhealthy,
    Exited(OwnExit),
}

/// How an own service ended (the supervisor's `Exit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnExit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// Ended by `stop`.
    pub by_us: bool,
    /// The log line that most likely says why it crashed.
    pub problem: Option<String>,
}

/// CPU and memory, collected only while the UI is connected (spec §7.7).
#[derive(Debug, Clone, Default)]
pub struct Metrics {
    /// Every process with `cpu` and `rss` (`metrics::Metrics::refresh`).
    pub processes: ProcessTable,
    /// Docker stats by container name.
    pub containers: BTreeMap<String, Stats>,
}

/// The connect probe: the ports among those given that answer.
pub type Probe<'a> = &'a dyn Fn(&[u16]) -> BTreeSet<u16>;

/// Everything else reconcile reads, prepared by the caller.
pub struct Context<'a> {
    /// The snapshot's `at`, milliseconds since the epoch.
    pub now_ms: u64,
    /// Whether the registry file is valid, passed through to the snapshot.
    pub registry: RegistryState,
    /// The user's home folder, for `~` in registry paths and in holders.
    pub home: PathBuf,
    /// (project id, canonical project path), for `classify`.
    pub project_paths: &'a [(String, PathBuf)],
    /// Canonical `settings.system_paths`, for `classify`.
    pub system_paths: &'a [PathBuf],
    /// The daemon's own PID: its ports are never offered to stop.
    pub self_pid: Option<u32>,
    /// macOS only: a connect probe (`net::listening_among`, 127.0.0.1 and
    /// ::1) for the registry ports that discovery shows no listener and no
    /// container on — discovery cannot see other users' listeners there
    /// (spec §14). It is called once per reconcile with exactly those ports,
    /// each once, and returns the ones that answered. `None` on Linux and
    /// Windows: discovery sees every listener there, and a refused connect
    /// on Windows costs about 0.8 s (T9 measurement).
    pub probe: Option<Probe<'a>>,
    /// Reads an environment variable for `classify` (Windows system folders
    /// come from `SystemRoot` and `ProgramFiles`), so reconcile itself reads
    /// no environment. The tick passes `std::env::var_os`.
    pub env: &'a dyn Fn(&str) -> Option<std::ffi::OsString>,
    /// Keys whose HTTP health check failed.
    pub unhealthy: &'a BTreeSet<String>,
    /// `None` while the UI is not connected.
    pub metrics: Option<&'a Metrics>,
}

/// The status of every registry service, and the listeners and containers
/// outside the registry.
pub fn reconcile(
    reg: &Registry,
    listeners: &[Listener],
    procs: &ProcessTable,
    containers: &[Container],
    own: &OwnServices,
    docker_ok: bool,
    ctx: &Context,
) -> Snapshot {
    let class_of = |p: &ProcessInfo| {
        classify_for(
            Os::current(),
            ctx.env,
            p,
            ctx.project_paths,
            ctx.system_paths,
            &ctx.home,
        )
    };
    let is_self = |pid: u32| ctx.self_pid == Some(pid);

    // A container's published ports belong to the container, whoever
    // forwards the socket (Docker Desktop, docker-proxy, Podman's gvproxy, a
    // VM): such listeners are neither holders nor rows of their own.
    let container_ports: BTreeSet<u16> = containers
        .iter()
        .flat_map(|c| c.ports.iter().copied())
        .collect();
    let mut seen = BTreeSet::new();
    let listeners: Vec<&Listener> = listeners
        .iter()
        // One row per (port, process): IPv4 and IPv6 sockets of one port merge.
        .filter(|l| seen.insert((l.port, l.pid)))
        .collect();
    let mut by_port: BTreeMap<u16, Vec<&Listener>> = BTreeMap::new();
    for l in &listeners {
        by_port.entry(l.port).or_default().push(l);
    }
    let avoid: BTreeMap<u16, &str> = reg
        .avoid
        .iter()
        .flat_map(|a| a.ports.iter().map(move |p| (*p, a.reason.as_str())))
        .collect();

    // The probe is asked once, about every port it would be asked about
    // service by service: connects in one batch instead of one at a time.
    let answering = match ctx.probe {
        Some(probe) => {
            let unseen_ports: BTreeSet<u16> = reg
                .projects
                .iter()
                .flat_map(|p| declared(p).map(move |(s, _)| (p, s)))
                .filter(|(p, s)| unseen(p, s, &by_port, containers, own, docker_ok))
                .map(|(_, s)| s.port)
                .collect();
            if unseen_ports.is_empty() {
                BTreeSet::new()
            } else {
                probe(&unseen_ports.into_iter().collect::<Vec<_>>())
            }
        }
        None => BTreeSet::new(),
    };

    let mut services = Vec::new();
    let mut registered = BTreeSet::new();
    let mut projects = Vec::new();
    let mut activities = Vec::new();

    for project in &reg.projects {
        let project_path = project
            .path
            .as_deref()
            .and_then(|p| expand_home(p, Some(&ctx.home)));
        let mut roots = BTreeSet::new();
        let mut own_containers = BTreeSet::new();
        for (service, activity) in declared(project) {
            registered.insert(service.port);
            let (view, source) = service_view(
                project,
                project_path.as_deref(),
                service,
                activity.map(|a| a.id.clone()),
                &ServiceInputs {
                    by_port: &by_port,
                    procs,
                    containers,
                    own,
                    docker_ok,
                    ctx,
                    answering: &answering,
                    class_of: &class_of,
                    is_self: &is_self,
                },
            );
            match source {
                Some(Source::Tree(pid)) => {
                    roots.insert(pid);
                }
                Some(Source::Container(name)) => {
                    own_containers.insert(name);
                }
                None => {}
            }
            services.push(view);
        }
        for a in &project.activities {
            activities.push(ActivityView {
                project: project.id.clone(),
                id: a.id.clone(),
                title: a.title.clone(),
                opened: a.opened.clone(),
                services: a
                    .services
                    .iter()
                    .map(|s| format!("{}/{}", project.id, s.id))
                    .collect(),
            });
        }
        // A process shared by two services, or a tree inside another, counts
        // once: the sum is over the union of the trees' processes.
        let usage = ctx.metrics.map(|m| {
            let trees = forest_usage(&m.processes, roots.iter().copied());
            own_containers
                .iter()
                .filter_map(|name| m.containers.get(name))
                .fold((trees.cpu, trees.rss), |(cpu, rss), s| {
                    (cpu + s.cpu, rss + s.rss)
                })
        });
        projects.push(ProjectView {
            id: project.id.clone(),
            blocks: project.blocks.clone(),
            cpu: usage.map(|u| u.0),
            rss: usage.map(|u| u.1),
        });
    }

    let mut foreign = Vec::new();
    let mut system = Vec::new();
    for c in containers {
        let ports: Vec<u16> = c
            .ports
            .iter()
            .copied()
            .filter(|p| !registered.contains(p))
            .collect();
        let Some(&first) = ports.first() else {
            continue;
        };
        let guess = c.compose_working_dir.as_ref().and_then(|dir| {
            let probe = ProcessInfo {
                pid: 0,
                ppid: None,
                pgid: None,
                start_time: 0,
                cwd: Some(dir.clone()),
                name: String::new(),
                cpu: 0.0,
                rss: 0,
            };
            guess_of(&class_of(&probe))
        });
        let stats = ctx.metrics.and_then(|m| m.containers.get(&c.name));
        foreign.push(ForeignView {
            port: first,
            avoid: ports
                .iter()
                .find_map(|p| avoid.get(p))
                .map(|r| r.to_string()),
            ports,
            pid: None,
            pgid: None,
            container: Some(c.name.clone()),
            command: c.image.clone(),
            cwd: c
                .compose_working_dir
                .as_ref()
                .map(|d| d.display().to_string()),
            guess,
            can_stop: true,
            start_time: None,
            cpu: stats.map(|s| s.cpu),
            rss: stats.map(|s| s.rss),
        });
    }
    for l in &listeners {
        if registered.contains(&l.port) || container_ports.contains(&l.port) {
            continue;
        }
        // Without process info there is no start time to guard a stop
        // against PID reuse: the row is shown like an unseen owner.
        let proc = (l.pid != UNKNOWN_OWNER).then(|| procs.get(l.pid)).flatten();
        let class = proc.map(class_of);
        let usage = match (ctx.metrics, proc) {
            (Some(m), Some(p)) => Some(tree_usage(&m.processes, p.pid)),
            _ => None,
        };
        let view = ForeignView {
            port: l.port,
            ports: vec![l.port],
            pid: proc.map(|p| p.pid),
            pgid: proc.and_then(|p| p.pgid),
            container: None,
            command: proc
                .map(|p| p.name.clone())
                .unwrap_or_else(|| msg::UNKNOWN_HOLDER.to_string()),
            cwd: proc
                .and_then(|p| p.cwd.as_ref())
                .map(|c| c.display().to_string()),
            guess: class.as_ref().and_then(guess_of),
            avoid: avoid.get(&l.port).map(|r| r.to_string()),
            can_stop: false,
            start_time: proc.map(|p| p.start_time),
            cpu: usage.map(|u| u.cpu),
            rss: usage.map(|u| u.rss),
        };
        if is_self(l.pid) || class == Some(Class::System) {
            system.push(view);
        } else {
            // Stoppable only when the process is known and placed: an owner
            // nobody can see, or a process whose folder cannot be read (a
            // Windows service, another user's process), stays without a button.
            let can_stop = proc.is_some_and(|p| p.cwd.is_some());
            foreign.push(ForeignView { can_stop, ..view });
        }
    }
    foreign.sort_by_key(|f| f.port);
    system.sort_by_key(|f| f.port);

    let crashed = services
        .iter()
        .filter(|s| s.status == Status::Crashed)
        .count();
    Snapshot {
        at: ctx.now_ms,
        registry: ctx.registry.clone(),
        docker_ok,
        services,
        foreign,
        system,
        crashed,
        activities,
        projects,
        block_size: reg.allocation.block_size,
    }
}

/// Statuses whose usage is the project's own: not the holder of a conflict.
fn counts_for_project(status: Status) -> bool {
    matches!(
        status,
        Status::Running | Status::Starting | Status::Unhealthy | Status::RunningForeign
    )
}

fn guess_of(class: &Class) -> Option<String> {
    match class {
        Class::Project(id) => Some(id.clone()),
        Class::Foreign { guess } => guess.clone(),
        Class::System => None,
    }
}

struct ServiceInputs<'a> {
    by_port: &'a BTreeMap<u16, Vec<&'a Listener>>,
    procs: &'a ProcessTable,
    containers: &'a [Container],
    own: &'a OwnServices,
    docker_ok: bool,
    ctx: &'a Context<'a>,
    /// Ports the probe found answering (empty without a probe).
    answering: &'a BTreeSet<u16>,
    class_of: &'a dyn Fn(&ProcessInfo) -> Class,
    is_self: &'a dyn Fn(u32) -> bool,
}

/// How a registry `docker` service names its container, with the compose
/// file made absolute against the project folder.
fn docker_target(
    target: &DockerTarget,
    project_path: Option<&Path>,
    home: &Path,
) -> Option<docker::Target> {
    match target {
        DockerTarget::Container(name) => Some(docker::Target::Name(name.clone())),
        DockerTarget::Compose { file, service } => {
            let expanded = expand_home(file, Some(home))?;
            let file = if expanded.is_absolute() {
                expanded
            } else {
                project_path?.join(expanded)
            };
            Some(docker::Target::Compose {
                file,
                service: service.clone(),
            })
        }
    }
}

/// `~/code/x` for a folder under the home folder, `?` when it is unknown.
fn short_cwd(cwd: Option<&Path>, home: &Path) -> String {
    let Some(cwd) = cwd else {
        return "?".into();
    };
    if cwd == home {
        return "~".into();
    }
    match cwd.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => cwd.display().to_string(),
    }
}

/// A project's services, then the services of its activities.
fn declared(project: &Project) -> impl Iterator<Item = (&Service, Option<&Activity>)> {
    project.services.iter().map(|s| (s, None)).chain(
        project
            .activities
            .iter()
            .flat_map(|a| a.services.iter().map(move |s| (s, Some(a)))),
    )
}

/// Whether the probe is asked about this service's port: only a port nobody
/// visible holds, and never one of a docker service while Docker is down or
/// of a live own service.
fn unseen(
    project: &Project,
    service: &Service,
    by_port: &BTreeMap<u16, Vec<&Listener>>,
    containers: &[Container],
    own: &OwnServices,
    docker_ok: bool,
) -> bool {
    let port = service.port;
    let is_docker = matches!(service.kind, ServiceKind::Docker(_));
    let key = format!("{}/{}", project.id, service.id);
    let own_alive_now = own
        .services
        .get(&key)
        .is_some_and(|o| !matches!(o.status, OwnStatus::Exited(_)));
    by_port.get(&port).is_none_or(Vec::is_empty)
        && !containers.iter().any(|c| c.ports.contains(&port))
        && !own_alive_now
        && !(is_docker && !docker_ok)
}

fn service_view(
    project: &Project,
    project_path: Option<&Path>,
    service: &Service,
    activity: Option<String>,
    i: &ServiceInputs,
) -> (ServiceView, Option<Source>) {
    let key = format!("{}/{}", project.id, service.id);
    let port = service.port;
    let is_docker = matches!(service.kind, ServiceKind::Docker(_));
    let is_reserved = matches!(service.kind, ServiceKind::Reserved);
    let here: &[&Listener] = i.by_port.get(&port).map(Vec::as_slice).unwrap_or(&[]);
    let on_port: Vec<&Container> = i
        .containers
        .iter()
        .filter(|c| c.ports.contains(&port))
        .collect();
    let own_container = match &service.kind {
        ServiceKind::Docker(target) => docker_target(target, project_path, &i.ctx.home)
            .and_then(|t| on_port.iter().copied().find(|c| docker::owns(&t, c))),
        _ => None,
    };
    let other_container = on_port.iter().copied().find(|c| Some(*c) != own_container);
    let unhealthy = i.ctx.unhealthy.contains(&key);
    let mine = i.own.services.get(&key);
    // Defence only: `answering` holds only unseen ports, but a port two
    // services share (a registry error the rules report) may be unseen for
    // one and held by the other, so the rule is asked again per service.
    let answering = i.answering.contains(&port)
        && unseen(
            project,
            service,
            i.by_port,
            i.containers,
            i.own,
            i.docker_ok,
        );

    let mut status = Status::Stopped;
    let mut pid = None;
    let mut start_time = None;
    let mut holder = None;
    let mut holder_container = None;
    let mut problem = None;
    let mut own_alive = false;
    let mut holder_unstoppable = false;

    if is_docker && !i.docker_ok {
        status = Status::DockerDown;
    } else if own_container.is_some() {
        status = if unhealthy {
            Status::Unhealthy
        } else {
            Status::Running
        };
    } else if let Some(own) = mine.filter(|o| !matches!(o.status, OwnStatus::Exited(_))) {
        own_alive = true;
        pid = Some(own.pid);
        let listening = here
            .iter()
            .any(|l| l.pid == own.pid || i.own.listener_owners.get(&l.pid) == Some(&key));
        status = if listening {
            if unhealthy {
                Status::Unhealthy
            } else {
                Status::Running
            }
        } else if own.status == OwnStatus::Starting {
            Status::Starting
        } else {
            problem = Some(msg::no_port(port));
            Status::Unhealthy
        };
    } else if let Some(OwnService {
        status: OwnStatus::Exited(exit),
        ..
    }) = mine
    {
        // Crashed stays crashed while the port is free; once someone holds
        // it, the holder decides below.
        if !exit.by_us && here.is_empty() && other_container.is_none() && !answering {
            status = Status::Crashed;
            problem = Some(
                exit.problem
                    .clone()
                    .unwrap_or_else(|| msg::exited(exit.code, exit.signal)),
            );
        }
    }

    if status == Status::Stopped {
        if let Some(own_port) = here.iter().find(|l| (i.is_self)(l.pid)) {
            // Porter listed in its own registry: running, never offered to stop.
            status = Status::Running;
            pid = Some(own_port.pid);
        } else if let Some(c) = other_container {
            // On a port a container publishes, the container is the holder,
            // whatever process forwards the socket (Docker's, Podman's
            // gvproxy, a VM's): stopping the forwarder would drop every port
            // it carries.
            status = Status::Conflict;
            holder_container = Some(c.name.clone());
            holder = Some(msg::docker_holder(&c.name));
        } else if let Some(l) = here.first() {
            status = Status::Conflict;
            // A holder is offered for stop only when its process is known:
            // its start time guards the stop against PID reuse.
            match (l.pid != UNKNOWN_OWNER)
                .then(|| i.procs.get(l.pid))
                .flatten()
            {
                Some(proc) => {
                    pid = Some(proc.pid);
                    start_time = Some(proc.start_time);
                    holder = Some(msg::process_holder(
                        &proc.name,
                        proc.pid,
                        &short_cwd(proc.cwd.as_deref(), &i.ctx.home),
                    ));
                    let class = (i.class_of)(proc);
                    if class == Class::Project(project.id.clone()) {
                        status = Status::RunningForeign;
                    }
                    // System, or a folder we cannot read: not ours to stop.
                    holder_unstoppable = class == Class::System || proc.cwd.is_none();
                }
                None => {
                    holder = Some(msg::UNKNOWN_HOLDER.to_string());
                    holder_unstoppable = true;
                }
            }
        } else if answering {
            // Answers a connect, yet discovery shows no owner (spec §14).
            status = Status::Conflict;
            holder = Some(msg::UNKNOWN_HOLDER.to_string());
            holder_unstoppable = true;
        }
    }
    if status == Status::Conflict {
        problem = holder.as_deref().map(msg::port_held_by);
    }

    let foreign_held = matches!(status, Status::RunningForeign | Status::Conflict);
    let runnable = !is_reserved && status != Status::DockerDown;
    let can_start = runnable && matches!(status, Status::Stopped | Status::Crashed);
    // A booking never gets buttons, even when somebody holds its port.
    let can_stop = !is_reserved
        && (own_alive
            || (own_container.is_some() && matches!(status, Status::Running | Status::Unhealthy))
            || (foreign_held && !holder_unstoppable));

    // One rule for every row: the numbers of whatever runs on the port — the
    // own container or process, or the holder (a container or a process).
    let source = match (own_container, holder_container.as_deref(), pid) {
        (Some(c), _, _) => Some(Source::Container(c.name.clone())),
        (None, Some(name), _) => Some(Source::Container(name.to_string())),
        (None, None, Some(p)) if !matches!(status, Status::Stopped | Status::Crashed) => {
            Some(Source::Tree(p))
        }
        _ => None,
    };
    let usage = i.ctx.metrics.and_then(|m| match &source {
        Some(Source::Container(name)) => m.containers.get(name).map(|s| (s.cpu, s.rss)),
        Some(Source::Tree(p)) => Some(tree_usage(&m.processes, *p)).map(|u| (u.cpu, u.rss)),
        None => None,
    });
    let own_source = source.filter(|_| counts_for_project(status));

    let view = ServiceView {
        key,
        project: project.id.clone(),
        project_title: project.title.clone(),
        service: service.id.clone(),
        title: service.title.clone().unwrap_or_else(|| service.id.clone()),
        port,
        kind: service.kind.name().to_string(),
        status,
        pid,
        holder,
        container: holder_container,
        problem,
        can_start,
        can_stop,
        stop_needs_confirm: foreign_held,
        activity,
        start_time,
        cpu: usage.map(|u| u.0),
        rss: usage.map(|u| u.1),
    };
    (view, own_source)
}

/// Where a service's numbers come from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Tree(u32),
    Container(String),
}
