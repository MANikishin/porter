//! `reconcile`, the pure status function (plan T8, spec §7.2).
//!
//! Every row of the v0.1 table `tests/daemon/reconcile.test.ts` is ported
//! here with made-up values (POR-6), plus the named T8 tests. The inputs are
//! plain data: no processes, sockets or Docker are touched.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use porter::daemon::discovery::{Listener, ProcessInfo, ProcessTable, UNKNOWN_OWNER};
use porter::daemon::docker::{Container, Stats};
use porter::daemon::reconcile::{
    reconcile, Context, Metrics, OwnExit, OwnService, OwnServices, OwnStatus,
};
use porter::daemon::snapshot::{RegistryState, ServiceView, Snapshot, Status};
use porter::registry::model::Registry;
use porter::registry::parse::parse;

const HOME: &str = "/made/up/home";
const SHOP: &str = "/made/up/home/code/shop";

/// A made-up v2 registry: one project with a process, a docker and a
/// reserved service, a compose service, and an open activity.
const REGISTRY: &str = r#"
version: 2
allocation:
  block_size: 10
  first_block: 7700
avoid:
  - ports: [7709]
    reason: a tool default
projects:
  - id: shop
    title: Example shop
    path: /made/up/home/code/shop
    blocks: [7700]
    services:
      - port: 7701
        id: web
        title: Dev server
        kind: process
        cmd: [npm, run, dev]
      - port: 7702
        id: db
        kind: docker
        container: shop-db
      - port: 7703
        id: cache
        kind: docker
        compose:
          file: compose.yaml
          service: cache
      - port: 7707
        id: tunnel
        kind: reserved
    activities:
      - id: preview
        title: A preview stand
        opened: "2026-11-20"
        services:
          - port: 7705
            id: preview-web
            kind: process
            cmd: [npm, run, preview]
"#;

fn registry() -> Registry {
    parse(REGISTRY).expect("the made-up registry parses")
}

fn proc(pid: u32, pgid: u32, name: &str, cwd: Option<&str>) -> ProcessInfo {
    ProcessInfo {
        pid,
        ppid: Some(1),
        pgid: Some(pgid),
        start_time: 1_000 + pid as u64,
        cwd: cwd.map(PathBuf::from),
        name: name.into(),
        cpu: 0.0,
        rss: 0,
    }
}

fn listener(port: u16, pid: u32) -> Listener {
    Listener {
        port,
        pid,
        addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
    }
}

fn container(id: &str, name: &str, ports: &[u16]) -> Container {
    Container {
        id: id.into(),
        name: name.into(),
        image: format!("example/{name}:1"),
        ports: ports.to_vec(),
        compose_project: None,
        compose_service: None,
        compose_working_dir: None,
        compose_config_files: vec![],
    }
}

/// Everything `reconcile` reads, with an empty world by default.
struct World {
    reg: Registry,
    listeners: Vec<Listener>,
    procs: Vec<ProcessInfo>,
    containers: Vec<Container>,
    own: OwnServices,
    docker_ok: bool,
    self_pid: Option<u32>,
    /// `Some` on macOS only: ports that answer a connect probe.
    answering: Option<BTreeSet<u16>>,
    /// Ports the probe was asked about.
    probed: RefCell<Vec<u16>>,
    unhealthy: BTreeSet<String>,
    system_paths: Vec<PathBuf>,
    metrics: Option<Metrics>,
}

impl World {
    fn new() -> World {
        World {
            reg: registry(),
            listeners: vec![],
            procs: vec![],
            containers: vec![],
            own: OwnServices::default(),
            docker_ok: true,
            self_pid: None,
            answering: None,
            probed: RefCell::new(vec![]),
            unhealthy: BTreeSet::new(),
            system_paths: vec![],
            metrics: None,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let procs: ProcessTable = self.procs.iter().cloned().collect();
        let project_paths = vec![("shop".to_string(), PathBuf::from(SHOP))];
        let probe = |ports: &[u16]| -> BTreeSet<u16> {
            self.probed.borrow_mut().extend_from_slice(ports);
            let answering = self.answering.clone().unwrap_or_default();
            ports
                .iter()
                .copied()
                .filter(|p| answering.contains(p))
                .collect()
        };
        let ctx = Context {
            now_ms: 1_700_000_000_000,
            registry: RegistryState {
                ok: true,
                file: format!("{HOME}/.porter/registry.yaml"),
                errors: vec![],
            },
            home: PathBuf::from(HOME),
            project_paths: &project_paths,
            system_paths: &self.system_paths,
            self_pid: self.self_pid,
            probe: self
                .answering
                .as_ref()
                .map(|_| &probe as porter::daemon::reconcile::Probe),
            env: &|_| None,
            unhealthy: &self.unhealthy,
            metrics: self.metrics.as_ref(),
        };
        reconcile(
            &self.reg,
            &self.listeners,
            &procs,
            &self.containers,
            &self.own,
            self.docker_ok,
            &ctx,
        )
    }
}

fn svc<'a>(s: &'a Snapshot, key: &str) -> &'a ServiceView {
    s.services
        .iter()
        .find(|v| v.key == key)
        .unwrap_or_else(|| panic!("no service {key}"))
}

fn own(status: OwnStatus) -> OwnService {
    OwnService {
        pid: 500,
        start_time: 1_500,
        status,
    }
}

fn crashed_web(world: &mut World) {
    world.own.services.insert(
        "shop/web".into(),
        own(OwnStatus::Exited(OwnExit {
            code: Some(1),
            signal: None,
            by_us: false,
            problem: Some("Error: listen EADDRINUSE :::7701".into()),
        })),
    );
}

// ── Statuses (v0.1 "reconcile — статусы") ───────────────────────────────────

#[test]
fn stopped_by_default() {
    let s = World::new().snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::Stopped);
    assert!(web.can_start && !web.can_stop && !web.stop_needs_confirm);
    assert_eq!(web.title, "Dev server");
    assert_eq!(
        svc(&s, "shop/db").title,
        "db",
        "a service without a title shows its id"
    );
    assert_eq!(s.crashed, 0);
}

#[test]
fn own_service_running_when_its_process_group_listens() {
    let mut w = World::new();
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Running));
    w.own.listener_owners.insert(501, "shop/web".into());
    w.procs = vec![
        proc(500, 500, "npm", Some(SHOP)),
        proc(501, 500, "node", Some(SHOP)),
    ];
    w.listeners = vec![listener(7701, 501)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Running);
    assert_eq!(web.pid, Some(500));
    assert!(web.can_stop && !web.stop_needs_confirm && !web.can_start);
    assert_eq!(web.holder, None);
}

#[test]
fn own_service_starting_then_unhealthy_with_problem() {
    let mut w = World::new();
    w.procs = vec![proc(500, 500, "npm", Some(SHOP))];
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Starting));
    assert_eq!(svc(&w.snapshot(), "shop/web").status, Status::Starting);

    // The supervisor's start timeout has passed and the port never answered.
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Unhealthy));
    let late = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(late.status, Status::Unhealthy);
    assert!(
        late.problem.as_deref().unwrap_or("").contains("7701"),
        "{late:?}"
    );
    assert!(late.can_stop, "an own live process can always be stopped");
}

#[test]
fn health_check_failure_makes_a_running_service_unhealthy() {
    let mut w = World::new();
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Running));
    w.own.listener_owners.insert(500, "shop/web".into());
    w.procs = vec![proc(500, 500, "node", Some(SHOP))];
    w.listeners = vec![listener(7701, 500)];
    w.unhealthy.insert("shop/web".into());
    assert_eq!(svc(&w.snapshot(), "shop/web").status, Status::Unhealthy);
}

#[test]
fn crashed_with_problem_while_the_port_is_free() {
    let mut w = World::new();
    crashed_web(&mut w);
    let s = w.snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::Crashed);
    assert!(web.can_start && !web.can_stop);
    assert_eq!(
        web.problem.as_deref(),
        Some("Error: listen EADDRINUSE :::7701")
    );
    assert_eq!(s.crashed, 1);
}

#[test]
fn crashed_without_a_problem_line_names_the_exit_code() {
    let mut w = World::new();
    w.own.services.insert(
        "shop/web".into(),
        own(OwnStatus::Exited(OwnExit {
            code: Some(3),
            signal: None,
            by_us: false,
            problem: None,
        })),
    );
    assert_eq!(
        svc(&w.snapshot(), "shop/web").problem.as_deref(),
        Some("exited with code 3")
    );
}

#[test]
fn stopped_by_us_is_stopped_not_crashed() {
    let mut w = World::new();
    w.own.services.insert(
        "shop/web".into(),
        own(OwnStatus::Exited(OwnExit {
            code: None,
            signal: Some(15),
            by_us: true,
            problem: None,
        })),
    );
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/web").status, Status::Stopped);
    assert_eq!(s.crashed, 0);
}

#[test]
fn crashed_then_port_held_from_the_project_folder_is_running_foreign() {
    let mut w = World::new();
    crashed_web(&mut w);
    w.procs = vec![proc(77, 77, "node", Some(SHOP))];
    w.listeners = vec![listener(7701, 77)];
    let s = w.snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::RunningForeign);
    assert_eq!(web.pid, Some(77));
    assert!(!web.can_start && web.can_stop && web.stop_needs_confirm);
    assert_eq!(web.problem, None);
    assert_eq!(s.crashed, 0);
}

#[test]
fn crashed_then_port_held_elsewhere_is_conflict_with_the_holder() {
    let mut w = World::new();
    crashed_web(&mut w);
    w.procs = vec![proc(77, 77, "node", Some("/made/up/home/code/other"))];
    w.listeners = vec![listener(7701, 77)];
    let s = w.snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.pid, Some(77));
    assert!(!web.can_start && web.can_stop && web.stop_needs_confirm);
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by node 77 · ~/code/other")
    );
    assert_eq!(s.crashed, 0);
}

#[test]
fn running_foreign_when_started_outside_porter() {
    let mut w = World::new();
    w.procs = vec![proc(7, 7, "node", Some("/made/up/home/code/shop/web"))];
    w.listeners = vec![listener(7701, 7)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::RunningForeign);
    assert!(web.can_stop && web.stop_needs_confirm);
    assert_eq!(
        web.start_time,
        Some(1_007),
        "the stop-foreign target carries its start time"
    );
}

#[test]
fn conflict_holder_in_a_system_path_cannot_be_stopped() {
    // v0.1 hardcoded an agent tool's folder; v2 takes it from settings.system_paths.
    let mut w = World::new();
    w.system_paths = vec![PathBuf::from("/made/up/home/.agent-tool")];
    w.procs = vec![proc(
        9311,
        9311,
        "node",
        Some("/made/up/home/.agent-tool/worktrees/a"),
    )];
    w.listeners = vec![listener(7701, 9311)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert!(!web.can_stop);
    assert!(web.holder.as_deref().unwrap_or("").contains("9311"));
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by node 9311 · ~/.agent-tool/worktrees/a")
    );
}

#[test]
fn docker_service_running_by_its_container() {
    let mut w = World::new();
    w.containers = vec![container("c1", "shop-db", &[7702])];
    let db = svc(&w.snapshot(), "shop/db").clone();
    assert_eq!(db.status, Status::Running);
    assert!(db.can_stop && !db.stop_needs_confirm && !db.can_start);
}

#[test]
fn docker_down() {
    let mut w = World::new();
    w.docker_ok = false;
    let s = w.snapshot();
    let db = svc(&s, "shop/db");
    assert_eq!(db.status, Status::DockerDown);
    assert!(!db.can_start && !db.can_stop);
    assert_eq!(
        svc(&s, "shop/web").status,
        Status::Stopped,
        "process services are not affected"
    );
    assert!(!s.docker_ok);
}

#[test]
fn port_held_by_container_is_conflict() {
    // A process service's port is published by somebody's container. The
    // docker backend process that holds the socket is not the holder.
    let mut w = World::new();
    w.containers = vec![container("c3", "example-api-1", &[7701])];
    w.procs = vec![proc(
        23189,
        23189,
        "com.docker.backend",
        Some("/made/up/home/Library/Containers/docker"),
    )];
    w.listeners = vec![listener(7701, 23189)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.container.as_deref(), Some("example-api-1"));
    assert!(!web.can_start && web.can_stop && web.stop_needs_confirm);
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by docker example-api-1")
    );
    assert!(!web.holder.as_deref().unwrap_or("").contains("com.docker"));
}

#[test]
fn foreign_container_on_docker_service_is_conflict() {
    let mut w = World::new();
    w.containers = vec![container("c4", "example-db-1", &[7702])];
    let db = svc(&w.snapshot(), "shop/db").clone();
    assert_eq!(db.status, Status::Conflict);
    assert_eq!(db.holder.as_deref(), Some("docker example-db-1"));
    assert_eq!(db.container.as_deref(), Some("example-db-1"));
    assert!(!db.can_start && db.can_stop && db.stop_needs_confirm);
}

#[test]
fn compose_service_owns_its_container_by_labels() {
    let at = |working_dir: &str, service: &str| {
        let mut w = World::new();
        let mut c = container("c5", "shop-cache-1", &[7703]);
        c.compose_service = Some(service.into());
        c.compose_working_dir = Some(PathBuf::from(working_dir));
        w.containers = vec![c];
        svc(&w.snapshot(), "shop/cache").clone()
    };
    let mine = at(SHOP, "cache");
    assert_eq!(mine.status, Status::Running);
    assert!(mine.can_stop && !mine.stop_needs_confirm);
    let other_folder = at("/made/up/home/code/other", "cache");
    assert_eq!(other_folder.status, Status::Conflict);
    assert_eq!(other_folder.container.as_deref(), Some("shop-cache-1"));
    assert_eq!(at(SHOP, "db").status, Status::Conflict);
}

#[test]
fn reserved_has_no_actions() {
    let by_proc = |cwd: &str| {
        let mut w = World::new();
        w.procs = vec![proc(40, 40, "cloudflared", Some(cwd))];
        w.listeners = vec![listener(7707, 40)];
        svc(&w.snapshot(), "shop/tunnel").clone()
    };
    let free = svc(&World::new().snapshot(), "shop/tunnel").clone();
    assert_eq!(free.status, Status::Stopped);
    assert!(!free.can_start && !free.can_stop);

    let elsewhere = by_proc("/made/up/home/code/other");
    assert_eq!(elsewhere.status, Status::Conflict);
    assert!(!elsewhere.can_start && !elsewhere.can_stop);

    let in_project = by_proc(SHOP);
    assert_eq!(in_project.status, Status::RunningForeign);
    assert!(!in_project.can_start && !in_project.can_stop);

    let mut w = World::new();
    w.containers = vec![container("c6", "example-x-1", &[7707])];
    let by_container = svc(&w.snapshot(), "shop/tunnel").clone();
    assert_eq!(by_container.status, Status::Conflict);
    assert_eq!(by_container.container.as_deref(), Some("example-x-1"));
    assert!(!by_container.can_start && !by_container.can_stop);
}

#[test]
fn crashed_with_a_container_on_the_port_is_conflict_naming_the_container() {
    let mut w = World::new();
    crashed_web(&mut w);
    w.containers = vec![container("c7", "example-x-1", &[7701])];
    w.procs = vec![proc(23189, 23189, "com.docker.backend", None)];
    w.listeners = vec![listener(7701, 23189)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.container.as_deref(), Some("example-x-1"));
    assert!(!web.can_start && web.can_stop);
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by docker example-x-1")
    );
}

#[test]
fn holder_shortens_the_home_folder_only_as_a_path_prefix() {
    let mut w = World::new();
    w.procs = vec![proc(9, 9, "node", Some("/made/up/homework/x"))];
    w.listeners = vec![listener(7701, 9)];
    assert_eq!(
        svc(&w.snapshot(), "shop/web").holder.as_deref(),
        Some("node 9 · /made/up/homework/x")
    );
}

#[test]
fn registry_port_answering_without_visible_owner_is_conflict() {
    // macOS cannot show the listeners of other users' processes (spec §14):
    // the connect probe answers, discovery shows nothing.
    let mut w = World::new();
    w.answering = Some([7701].into_iter().collect());
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.pid, None);
    assert_eq!(web.holder.as_deref(), Some("an unknown process"));
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by an unknown process")
    );
    assert!(!web.can_start && !web.can_stop, "there is nothing to stop");

    // A listener whose owner discovery cannot see is the same case.
    let mut w = World::new();
    w.listeners = vec![listener(7701, UNKNOWN_OWNER)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.holder.as_deref(), Some("an unknown process"));
    assert!(!web.can_stop);
}

#[test]
fn probe_asks_only_about_registry_ports_discovery_does_not_show() {
    let mut w = World::new();
    w.answering = Some(BTreeSet::new());
    w.procs = vec![proc(88, 88, "node", Some("/made/up/home/code/other"))];
    w.listeners = vec![listener(7701, 88)];
    w.containers = vec![container("c1", "shop-db", &[7702])];
    w.own
        .services
        .insert("shop/preview-web".into(), own(OwnStatus::Starting));
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/cache").status, Status::Stopped);
    let mut probed = w.probed.borrow().clone();
    probed.sort_unstable();
    // Not 7701 (a listener), 7702 (a container) or 7705 (an own live service).
    assert_eq!(probed, vec![7703, 7707]);
}

#[test]
fn docker_service_port_is_not_probed_while_docker_is_down() {
    // While Docker is down a docker service is `docker-down` whatever holds
    // its port: probing it would only cost a connect (T14 review).
    let mut w = World::new();
    w.docker_ok = false;
    w.answering = Some([7702].into_iter().collect());
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/db").status, Status::DockerDown);
    assert!(
        !w.probed.borrow().contains(&7702),
        "probed: {:?}",
        w.probed.borrow()
    );
    assert!(
        w.probed.borrow().contains(&7701),
        "the rest is still probed"
    );
}

#[test]
fn off_macos_an_unseen_port_is_stopped_without_a_probe() {
    // Linux and Windows discovery sees every listener; a refused connect on
    // Windows costs about 0.8 s, so the caller passes no probe there.
    let w = World::new();
    assert!(w.answering.is_none());
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/web").status, Status::Stopped);
    assert!(w.probed.borrow().is_empty());
}

// ── Review fixes (T8 review, 2026-11-27) ────────────────────────────────────

#[test]
fn holder_without_process_info_is_unknown_and_cannot_be_stopped() {
    // The listener's PID is missing from the process table (it exited between
    // the socket read and the process read): no PID-reuse guard, so no stop.
    let mut w = World::new();
    w.listeners = vec![listener(7701, 99), listener(7790, 98)];
    let s = w.snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.holder.as_deref(), Some("an unknown process"));
    assert_eq!((web.pid, web.start_time), (None, None));
    assert!(!web.can_stop);
    let row = s.foreign.iter().find(|f| f.port == 7790).expect("row");
    assert_eq!(row.pid, None);
    assert!(!row.can_stop);
}

#[test]
fn container_is_the_holder_before_any_listener_on_its_port() {
    // Podman's gvproxy forwards a container's port; stopping it would drop
    // every port the VM forwards. Whatever the forwarder's name or folder,
    // the container is the holder.
    for (name, cwd) in [
        ("gvproxy", "/"),
        ("gvproxy", "/made/up/home/.local/share/containers"),
        ("made-up-forwarder", "/made/up/home/code/other"),
    ] {
        let mut w = World::new();
        w.procs = vec![proc(70, 70, name, Some(cwd))];
        w.listeners = vec![listener(7701, 70)];
        w.containers = vec![container("c9", "someone-web-1", &[7701])];
        let web = svc(&w.snapshot(), "shop/web").clone();
        assert_eq!(web.status, Status::Conflict, "{name} {cwd}");
        assert_eq!(
            web.holder.as_deref(),
            Some("docker someone-web-1"),
            "{name} {cwd}"
        );
        assert_eq!(web.container.as_deref(), Some("someone-web-1"));
        assert_eq!(web.pid, None, "the forwarder is not offered for stop");
    }
    // gvproxy outside the registry is hidden behind its container, like Docker's own.
    let mut w = World::new();
    w.procs = vec![proc(70, 70, "gvproxy", Some("/"))];
    w.listeners = vec![listener(7795, 70)];
    w.containers = vec![container("c9", "someone-web-1", &[7795])];
    let s = w.snapshot();
    assert!(s.system.is_empty() && s.foreign.len() == 1 && s.foreign[0].container.is_some());
}

#[test]
fn daemon_listener_still_wins_over_a_container() {
    let mut w = World::new();
    w.self_pid = Some(4242);
    w.procs = vec![daemon_proc()];
    w.listeners = vec![listener(7701, 4242)];
    w.containers = vec![container("c9", "someone-web-1", &[7701])];
    assert_eq!(svc(&w.snapshot(), "shop/web").status, Status::Running);
}

#[test]
fn project_usage_counts_a_shared_process_once() {
    // One process holds two registry ports of the project (web and the
    // tunnel booking): its tree counts once in the project's sum.
    let mut w = World::new();
    w.procs = vec![proc(61, 61, "node", Some(SHOP))];
    w.listeners = vec![listener(7701, 61), listener(7707, 61)];
    w.metrics = Some(Metrics {
        processes: [ProcessInfo {
            cpu: 3.0,
            rss: 300,
            ..proc(61, 61, "node", Some(SHOP))
        }]
        .into_iter()
        .collect(),
        containers: BTreeMap::new(),
    });
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/web").status, Status::RunningForeign);
    assert_eq!(svc(&s, "shop/tunnel").status, Status::RunningForeign);
    let shop = s.projects.iter().find(|p| p.id == "shop").unwrap();
    assert_eq!((shop.cpu, shop.rss), (Some(3.0), Some(300)));

    // A tree inside another: the own web service is npm (500) → node (501),
    // and node also holds the tunnel booking. node counts once.
    let mut w = World::new();
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Running));
    w.own.listener_owners.insert(501, "shop/web".into());
    w.procs = vec![
        proc(500, 500, "npm", Some(SHOP)),
        ProcessInfo {
            ppid: Some(500),
            ..proc(501, 500, "node", Some(SHOP))
        },
    ];
    w.listeners = vec![listener(7701, 501), listener(7707, 501)];
    let tree = |pid, ppid, cpu, rss| ProcessInfo {
        ppid: Some(ppid),
        cpu,
        rss,
        ..proc(pid, 500, "x", None)
    };
    w.metrics = Some(Metrics {
        processes: [tree(500, 1, 1.0, 100), tree(501, 500, 4.0, 400)]
            .into_iter()
            .collect(),
        containers: BTreeMap::new(),
    });
    let s = w.snapshot();
    assert_eq!(svc(&s, "shop/tunnel").status, Status::RunningForeign);
    let shop = s.projects.iter().find(|p| p.id == "shop").unwrap();
    assert_eq!((shop.cpu, shop.rss), (Some(5.0), Some(500)));
}

#[test]
fn process_without_readable_cwd_cannot_be_stopped() {
    // A Windows system service or another user's process: no folder, no guess,
    // no stop button (coordinator decision, 2026-11-27).
    let mut w = World::new();
    w.procs = vec![
        proc(4, 4, "System", None),
        proc(5, 5, "made-up-service", None),
    ];
    w.listeners = vec![listener(7791, 4), listener(7701, 5)];
    let s = w.snapshot();
    let row = s
        .foreign
        .iter()
        .find(|f| f.port == 7791)
        .expect("outside the registry");
    assert_eq!(row.guess, None);
    assert!(!row.can_stop);
    assert!(
        s.system.is_empty(),
        "not system: it stays outside the registry"
    );
    let web = svc(&s, "shop/web");
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(web.holder.as_deref(), Some("made-up-service 5 · ?"));
    assert!(!web.can_stop);
}

#[test]
fn crashed_with_the_probe_answering_is_conflict_with_an_unknown_holder() {
    let mut w = World::new();
    crashed_web(&mut w);
    w.answering = Some([7701].into_iter().collect());
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Conflict);
    assert_eq!(
        web.problem.as_deref(),
        Some("port held by an unknown process")
    );
    assert!(!web.can_start && !web.can_stop);
}

#[test]
fn conflict_rows_carry_the_holders_usage() {
    let mut containers = BTreeMap::new();
    containers.insert("someone-db-1".to_string(), Stats { cpu: 1.5, rss: 700 });
    containers.insert("someone-web-1".to_string(), Stats { cpu: 2.5, rss: 900 });
    let mut w = World::new();
    w.procs = vec![proc(88, 88, "node", Some("/made/up/home/code/other"))];
    w.listeners = vec![listener(7707, 88)];
    w.containers = vec![
        container("c1", "someone-db-1", &[7702]),
        container("c2", "someone-web-1", &[7701]),
    ];
    w.metrics = Some(Metrics {
        processes: [ProcessInfo {
            cpu: 4.0,
            rss: 400,
            ..proc(88, 88, "node", None)
        }]
        .into_iter()
        .collect(),
        containers,
    });
    let s = w.snapshot();
    // A docker service held by somebody's container, a process service held by
    // a container, a booking held by a process: the holder's numbers each time.
    let db = svc(&s, "shop/db");
    assert_eq!(
        (db.status, db.cpu, db.rss),
        (Status::Conflict, Some(1.5), Some(700))
    );
    let web = svc(&s, "shop/web");
    assert_eq!(
        (web.status, web.cpu, web.rss),
        (Status::Conflict, Some(2.5), Some(900))
    );
    let tunnel = svc(&s, "shop/tunnel");
    assert_eq!(
        (tunnel.status, tunnel.cpu, tunnel.rss),
        (Status::Conflict, Some(4.0), Some(400))
    );
    // None of it is the project's own.
    let shop = s.projects.iter().find(|p| p.id == "shop").unwrap();
    assert_eq!((shop.cpu, shop.rss), (Some(0.0), Some(0)));
}

#[test]
fn every_status_serialises_as_a_v01_status() {
    // The union the panel reads, carried over from v0.1's daemon types when the
    // Node daemon was removed (T19).
    let types = include_str!("../../../web/src/lib/snapshot.ts");
    let line = types
        .lines()
        .find(|l| l.starts_with("export type Status ="))
        .expect("the panel's Status union");
    let v01: BTreeSet<String> = line
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    let all = [
        Status::Stopped,
        Status::Starting,
        Status::Running,
        Status::RunningForeign,
        Status::Unhealthy,
        Status::Crashed,
        Status::Conflict,
        Status::DockerDown,
    ];
    // A new variant must be added to `all` above: this match has no `_` arm,
    // so the test does not compile until the variant is listed here, next to it.
    for s in all {
        match s {
            Status::Stopped
            | Status::Starting
            | Status::Running
            | Status::RunningForeign
            | Status::Unhealthy
            | Status::Crashed
            | Status::Conflict
            | Status::DockerDown => {}
        }
    }
    let v2: BTreeSet<String> = all
        .iter()
        .map(|s| {
            serde_json::to_value(s)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(v2, v01);
}

#[cfg(windows)]
#[test]
fn system_folders_come_from_the_environment_in_context() {
    // reconcile reads no environment of its own: SystemRoot comes through ctx.env.
    let mut w = World::new();
    w.procs = vec![proc(4, 4, "svc", Some(r"D:\MadeUpWindows\System32"))];
    w.listeners = vec![listener(7792, 4)];
    let procs: ProcessTable = w.procs.iter().cloned().collect();
    let env = |k: &str| (k == "SystemRoot").then(|| std::ffi::OsString::from(r"D:\MadeUpWindows"));
    let ctx = Context {
        now_ms: 0,
        registry: RegistryState {
            ok: true,
            file: String::new(),
            errors: vec![],
        },
        home: PathBuf::from(r"C:\Users\made-up"),
        project_paths: &[],
        system_paths: &[],
        self_pid: None,
        probe: None,
        env: &env,
        unhealthy: &BTreeSet::new(),
        metrics: None,
    };
    let s = reconcile(&w.reg, &w.listeners, &procs, &[], &w.own, true, &ctx);
    assert_eq!(s.system.len(), 1, "{:?}", s.foreign);
}

#[cfg(not(windows))]
#[test]
fn system_folders_come_from_the_environment_in_context() {
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED system_folders_come_from_the_environment_in_context: only Windows takes system folders from the environment"
    );
}

// ── Outside the registry and system (v0.1 "вне реестра и системное") ────────

fn outside_world() -> Snapshot {
    let mut w = World::new();
    w.listeners = vec![
        listener(7750, 672),
        listener(7709, 23189),
        listener(7751, 56910),
    ];
    w.containers = vec![container("c2", "example-api-1", &[7709])];
    w.procs = vec![
        proc(672, 672, "made-up-system-agent", Some("/")),
        proc(
            23189,
            23189,
            "com.docker.backend",
            Some("/made/up/home/Library/Containers/docker"),
        ),
        ProcessInfo {
            ppid: Some(9),
            ..proc(56910, 9, "python3", Some("/made/up/home/code/shop/docs"))
        },
    ];
    w.snapshot()
}

#[test]
fn system_rows_have_no_actions() {
    let s = outside_world();
    assert_eq!(s.system.len(), 1, "{:?}", s.system);
    assert_eq!(s.system[0].port, 7750);
    assert!(!s.system[0].can_stop);
}

#[test]
fn container_replaces_the_docker_backend_listener_and_carries_avoid() {
    let s = outside_world();
    let row = s
        .foreign
        .iter()
        .find(|f| f.port == 7709)
        .expect("container row");
    assert_eq!(row.container.as_deref(), Some("example-api-1"));
    assert_eq!(row.avoid.as_deref(), Some("a tool default"));
    assert!(row.can_stop);
    assert_eq!(
        row.pid, None,
        "the backend listener is not shown as its own row"
    );
    assert_eq!(s.foreign.iter().filter(|f| f.port == 7709).count(), 1);
}

#[test]
fn foreign_shown_with_stop_needs_confirm() {
    // Outside the registry: shown with a project guess and a stop button.
    let s = outside_world();
    let row = s
        .foreign
        .iter()
        .find(|f| f.port == 7751)
        .expect("foreign row");
    assert_eq!(row.pid, Some(56910));
    assert_eq!(row.pgid, Some(9));
    assert_eq!(row.guess.as_deref(), Some("shop"));
    assert!(row.can_stop);
    assert_eq!(row.start_time, Some(57_910));

    // On a registry port: the stop needs a confirmation.
    let mut w = World::new();
    w.procs = vec![proc(88, 88, "node", Some("/made/up/home/code/other"))];
    w.listeners = vec![listener(7701, 88)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert!(web.can_stop && web.stop_needs_confirm);
}

#[test]
fn a_listener_on_ipv4_and_ipv6_is_one_row() {
    let mut w = World::new();
    w.procs = vec![proc(61, 61, "node", Some("/made/up/home/code/other"))];
    w.listeners = vec![
        listener(7760, 61),
        Listener {
            port: 7760,
            pid: 61,
            addr: IpAddr::V6(Ipv6Addr::LOCALHOST),
        },
    ];
    assert_eq!(w.snapshot().foreign.len(), 1);
}

#[test]
fn an_unseen_owner_outside_the_registry_cannot_be_stopped() {
    let mut w = World::new();
    w.listeners = vec![listener(7761, UNKNOWN_OWNER)];
    let s = w.snapshot();
    let row = s
        .foreign
        .iter()
        .chain(s.system.iter())
        .find(|f| f.port == 7761)
        .expect("row");
    assert_eq!(row.pid, None);
    assert!(!row.can_stop);
}

// ── The daemon itself (v0.1 "сам демон") ────────────────────────────────────

fn daemon_proc() -> ProcessInfo {
    proc(4242, 4242, "porter", Some("/made/up/home/code/porter"))
}

#[test]
fn daemon_own_port_is_running() {
    // Porter listed in its own registry: the service is running, with no buttons.
    let mut w = World::new();
    w.self_pid = Some(4242);
    w.procs = vec![daemon_proc()];
    w.listeners = vec![listener(7701, 4242)];
    let web = svc(&w.snapshot(), "shop/web").clone();
    assert_eq!(web.status, Status::Running);
    assert!(!web.can_start && !web.can_stop && !web.stop_needs_confirm);
    assert_eq!(web.holder, None);
    assert_eq!(web.problem, None);
}

#[test]
fn daemon_port_outside_the_registry_is_system() {
    let mut w = World::new();
    w.self_pid = Some(4242);
    w.procs = vec![daemon_proc()];
    w.listeners = vec![listener(7720, 4242)];
    let s = w.snapshot();
    assert!(s.foreign.is_empty());
    assert_eq!(s.system.len(), 1);
    assert_eq!(
        (s.system[0].port, s.system[0].pid, s.system[0].can_stop),
        (7720, Some(4242), false)
    );

    // Without the daemon's pid it is an ordinary foreign process.
    w.self_pid = None;
    let s = w.snapshot();
    assert_eq!(s.foreign.len(), 1);
    assert!(s.foreign[0].can_stop);
}

// ── v2 additions ────────────────────────────────────────────────────────────

#[test]
fn activity_services_keyed_project_slash_service() {
    let s = World::new().snapshot();
    let preview = svc(&s, "shop/preview-web");
    assert_eq!(preview.project, "shop");
    assert_eq!(preview.service, "preview-web");
    assert_eq!(preview.activity.as_deref(), Some("preview"));
    assert_eq!(svc(&s, "shop/web").activity, None);
    assert_eq!(s.activities.len(), 1);
    assert_eq!(s.activities[0].project, "shop");
    assert_eq!(s.activities[0].id, "preview");
    assert_eq!(s.activities[0].title, "A preview stand");
    // The panel shows an activity's title and the day it was opened (T15 step 4)
    assert_eq!(s.activities[0].opened, "2026-11-20");
    assert_eq!(
        s.activities[0].services,
        vec!["shop/preview-web".to_string()]
    );
}

#[test]
fn projects_carry_their_blocks_and_the_snapshot_the_block_size() {
    // The panel's port strip is computed from these (T15 step 2), not from
    // v0.1's fixed 7600–7729.
    let s = World::new().snapshot();
    let shop = s.projects.iter().find(|p| p.id == "shop").unwrap();
    assert_eq!(shop.blocks, vec![7700]);
    assert_eq!(s.block_size, 10);
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["blockSize"], 10);
    assert_eq!(json["projects"][0]["blocks"], serde_json::json!([7700]));
}

#[test]
fn metrics_per_service_and_project_only_when_given() {
    let mut w = World::new();
    w.own
        .services
        .insert("shop/web".into(), own(OwnStatus::Running));
    w.own.listener_owners.insert(501, "shop/web".into());
    w.procs = vec![
        proc(500, 500, "npm", Some(SHOP)),
        proc(501, 500, "node", Some(SHOP)),
    ];
    w.listeners = vec![listener(7701, 501)];
    w.containers = vec![container("c1", "shop-db", &[7702])];

    let s = w.snapshot();
    assert_eq!(
        svc(&s, "shop/web").cpu,
        None,
        "no metrics while the UI is not connected"
    );
    assert!(s
        .projects
        .iter()
        .all(|p| p.cpu.is_none() && p.rss.is_none()));

    let tree = |pid, ppid, cpu, rss| ProcessInfo {
        ppid: Some(ppid),
        cpu,
        rss,
        ..proc(pid, 500, "x", None)
    };
    let mut containers = BTreeMap::new();
    containers.insert(
        "shop-db".to_string(),
        Stats {
            cpu: 2.0,
            rss: 1_000,
        },
    );
    w.metrics = Some(Metrics {
        processes: [tree(500, 1, 1.0, 100), tree(501, 500, 4.0, 400)]
            .into_iter()
            .collect(),
        containers,
    });
    let s = w.snapshot();
    let web = svc(&s, "shop/web");
    assert_eq!(
        (web.cpu, web.rss),
        (Some(5.0), Some(500)),
        "summed over the process tree"
    );
    let db = svc(&s, "shop/db");
    assert_eq!((db.cpu, db.rss), (Some(2.0), Some(1_000)), "docker stats");
    let shop = s.projects.iter().find(|p| p.id == "shop").unwrap();
    assert_eq!((shop.cpu, shop.rss), (Some(7.0), Some(1_500)));
}

#[test]
fn snapshot_json_field_names_match_v01() {
    // The golden was written by the v0.1 code itself and is frozen since T19
    // (tests/fixtures/README.md says how to reproduce it from git history).
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/v01-snapshot.json")).unwrap();

    // The same situation in v2: a conflict held by a process, a reserved port
    // held by a container, a crash, a foreign process, a foreign compose
    // container and a system process, and one registry error.
    let reg = parse(
        r#"
version: 2
allocation: { block_size: 10, first_block: 7600 }
avoid:
  - ports: [7726]
    reason: made-up reason
projects:
  - id: demo
    title: Demo
    path: /made/up/home/e2e
    blocks: [7720]
    services:
      - { port: 7722, id: web, title: http server, kind: process, cmd: [node, http-server.mjs, "7722"] }
      - { port: 7723, id: tunnel, title: a tunnel, kind: reserved }
      - { port: 7724, id: broken, title: fails at once, kind: process, cmd: [node, -e, "process.exit(1)"] }
"#,
    )
    .unwrap();
    let mut cache = container("c2", "example-cache-1", &[7728]);
    cache.compose_service = Some("cache".into());
    cache.compose_working_dir = Some(PathBuf::from("/made/up/home/e2e/sub"));
    let procs: ProcessTable = [
        proc(4101, 4101, "node", Some("/made/up/home/elsewhere")),
        ProcessInfo {
            ppid: Some(4000),
            ..proc(4102, 4000, "python3", Some("/made/up/home/e2e/sub"))
        },
        proc(4103, 4103, "launchd-thing", Some("/")),
    ]
    .into_iter()
    .collect();
    let mut own = OwnServices::default();
    own.services.insert(
        "demo/broken".into(),
        OwnService {
            pid: 4200,
            start_time: 1,
            status: OwnStatus::Exited(OwnExit {
                code: Some(1),
                signal: None,
                by_us: false,
                problem: Some("Error: made-up failure".into()),
            }),
        },
    );
    let project_paths = vec![("demo".to_string(), PathBuf::from("/made/up/home/e2e"))];
    let ctx = Context {
        now_ms: 1_700_000_000_000,
        registry: RegistryState {
            ok: false,
            file: "/made/up/home/.porter/registry.yaml".into(),
            errors: vec![porter::daemon::snapshot::Issue {
                level: "error".into(),
                code: "port-duplicate".into(),
                message: "made-up error".into(),
                path: porter::daemon::snapshot::Issue::path_from_pointer(
                    "/projects/0/services/1/port",
                ),
                line: Some(12),
            }],
        },
        home: PathBuf::from(HOME),
        project_paths: &project_paths,
        system_paths: &[],
        self_pid: None,
        probe: None,
        env: &|_| None,
        unhealthy: &BTreeSet::new(),
        metrics: None,
    };
    let snap = reconcile(
        &reg,
        &[
            listener(7722, 4101),
            listener(7726, 4102),
            listener(7727, 4103),
        ],
        &procs,
        &[container("c1", "example-tunnel-1", &[7723]), cache],
        &own,
        true,
        &ctx,
    );
    let v2 = serde_json::to_value(&snap).unwrap();

    let mut missing = Vec::new();
    compare_shape("", &golden, &v2, &mut missing);
    // Row by row as well: services by key, foreign and system rows by port.
    for (list, id) in [("services", "key"), ("foreign", "port"), ("system", "port")] {
        for row in golden[list].as_array().unwrap() {
            let twin = v2[list]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r[id] == row[id]);
            match twin {
                Some(twin) => {
                    compare_shape(&format!("{list}[{}]", row[id]), row, twin, &mut missing)
                }
                None => missing.push(format!("{list}[{}]: no v2 row", row[id])),
            }
        }
    }
    assert!(
        missing.is_empty(),
        "v0.1 fields missing or of another type in v2:\n{}",
        missing.join("\n")
    );
}

/// Every key of `v01` exists in `v2` with the same JSON type; arrays compare
/// the union of their elements' keys. Extra v2 keys are allowed (additive).
fn compare_shape(at: &str, v01: &serde_json::Value, v2: &serde_json::Value, out: &mut Vec<String>) {
    use serde_json::Value;
    let kind = |v: &Value| match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    match (v01, v2) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, va) in a {
                match b.get(k) {
                    Some(vb) => compare_shape(&format!("{at}.{k}"), va, vb, out),
                    None => out.push(format!("{at}.{k}: missing")),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.is_empty() {
                return;
            }
            if b.is_empty() {
                out.push(format!("{at}[]: v0.1 has elements, v2 has none"));
                return;
            }
            let merge = |items: &Vec<Value>| -> Value {
                if items.iter().all(|i| i.is_object()) {
                    let mut m = serde_json::Map::new();
                    for i in items {
                        for (k, v) in i.as_object().unwrap() {
                            m.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                    }
                    Value::Object(m)
                } else {
                    items[0].clone()
                }
            };
            compare_shape(&format!("{at}[]"), &merge(a), &merge(b), out);
        }
        (a, b) if kind(a) != kind(b) => {
            out.push(format!("{at}: {} in v0.1, {} in v2", kind(a), kind(b)))
        }
        _ => {}
    }
}
