//! The snapshot the daemon sends to the panel (spec §7.8): byte-compatible
//! with v0.1, so the v0.1 UI and its Playwright tests run against v2
//! unchanged. Every v0.1 field keeps its name and JSON type
//! (`docs/architecture/c4-code.md`, "Snapshot"); v2 only adds fields.
//! Optional fields are left out when empty, as v0.1's `JSON.stringify` left
//! out `undefined`.

use serde::Serialize;

/// The whole picture at one moment.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub registry: RegistryState,
    pub docker_ok: bool,
    pub services: Vec<ServiceView>,
    /// Listeners and containers outside the registry that may be stopped.
    pub foreign: Vec<ForeignView>,
    /// Listeners that are never stopped: system folders and the daemon itself.
    pub system: Vec<ForeignView>,
    /// Number of crashed services (the app badge).
    pub crashed: usize,
    /// v2: the open activities and their service keys.
    pub activities: Vec<ActivityView>,
    /// v2: every project, with its summed usage while metrics are collected.
    pub projects: Vec<ProjectView>,
    /// v2: ports in a block (`allocation.block_size`); with each project's
    /// `blocks` it gives the panel's port strip.
    pub block_size: u16,
}

/// Whether the registry file is valid right now (built by the daemon).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegistryState {
    pub ok: bool,
    pub file: String,
    pub errors: Vec<Issue>,
}

/// One registry error or warning, in v0.1's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// `error` or `warning`.
    pub level: String,
    pub code: String,
    pub message: String,
    /// Path into the registry: keys and array indexes.
    pub path: Vec<PathSeg>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// A key or an index of [`Issue::path`]; serialised as a string or a number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum PathSeg {
    Key(String),
    Index(usize),
}

impl Issue {
    /// `/projects/0/services/1/port` → `["projects", 0, "services", 1, "port"]`,
    /// the form v0.1 sent (registry findings carry a JSON pointer).
    pub fn path_from_pointer(pointer: &str) -> Vec<PathSeg> {
        pointer
            .split('/')
            .skip(1)
            .filter(|s| !s.is_empty())
            .map(|s| s.replace("~1", "/").replace("~0", "~"))
            .map(|s| match s.parse::<usize>() {
                Ok(i) => PathSeg::Index(i),
                Err(_) => PathSeg::Key(s),
            })
            .collect()
    }
}

/// The status of a registry service (spec §7.2), as v0.1 named them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Stopped,
    Starting,
    Running,
    RunningForeign,
    Unhealthy,
    Crashed,
    Conflict,
    DockerDown,
}

/// One registry service.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceView {
    /// `<project>/<service>`, the same for activity services.
    pub key: String,
    pub project: String,
    pub project_title: String,
    pub service: String,
    /// The service's title, or its id.
    pub title: String,
    pub port: u16,
    /// `process`, `docker` or `reserved`.
    pub kind: String,
    pub status: Status,
    /// The own process, or the process holding the port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Who holds the port when it is not this service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    /// The container holding the port when it is not this service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// One line for failures only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub can_start: bool,
    pub can_stop: bool,
    /// The port is held by somebody else: stopping asks first.
    pub stop_needs_confirm: bool,
    /// v2: the open activity the service belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// v2: an opaque process start mark of a foreign holder
    /// (`ProcessInfo::start_time`), so a stop-foreign request can be checked
    /// against PID reuse. Compare only, never display: its unit differs by
    /// platform (boot ticks on Linux once T9 lands).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    /// v2: percent of one core over the process tree or the container.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    /// v2: bytes over the process tree or the container.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rss: Option<u64>,
}

/// A listener or a container outside the registry, or a system listener.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignView {
    pub port: u16,
    pub ports: Vec<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// The process name, or the image of a container.
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// "Looks like project X".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guess: Option<String>,
    /// Why the port is on the "avoid" list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avoid: Option<String>,
    pub can_stop: bool,
    /// v2: an opaque process start mark (`ProcessInfo::start_time`) for the
    /// stop-foreign check. Compare only, never display.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rss: Option<u64>,
}

/// v2: an open activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityView {
    pub project: String,
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`, the day it was opened.
    pub opened: String,
    /// Keys of its services.
    pub services: Vec<String>,
}

/// v2: a project and the summed usage of its services.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectView {
    pub id: String,
    /// First port of each block the project owns.
    pub blocks: Vec<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rss: Option<u64>,
}
