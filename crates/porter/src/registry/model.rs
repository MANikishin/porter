//! Registry v2 data (spec §5.2). Built by `parse` from a file the schema
//! `schema/porter-registry.v2.json` has accepted, so the types carry no
//! structural doubt: a `Process` always has a command, a docker service
//! always has exactly one target.

use std::collections::BTreeMap;
use std::fmt;

/// The whole registry file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    pub version: u32,
    pub settings: Settings,
    pub allocation: Allocation,
    pub avoid: Vec<Avoid>,
    pub projects: Vec<Project>,
}

/// Per-user settings. Porter itself never acts on `release`; the agent skill
/// reads it (spec §5.2).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub release: ReleasePolicy,
    /// Folders whose processes are "system": shown, never stoppable (spec §7.2).
    pub system_paths: Vec<String>,
}

/// When an agent releases an activity. Serialised as `manual`,
/// `end-of-task`, `next-task`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReleasePolicy {
    /// Only when the user says so. The default: Porter never releases on its own.
    #[default]
    Manual,
    EndOfTask,
    NextTask,
}

impl ReleasePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleasePolicy::Manual => "manual",
            ReleasePolicy::EndOfTask => "end-of-task",
            ReleasePolicy::NextTask => "next-task",
        }
    }

    pub fn from_name(name: &str) -> Option<ReleasePolicy> {
        match name {
            "manual" => Some(ReleasePolicy::Manual),
            "end-of-task" => Some(ReleasePolicy::EndOfTask),
            "next-task" => Some(ReleasePolicy::NextTask),
            _ => None,
        }
    }
}

/// How new blocks are cut: `block_size` ports starting at `first_block`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    pub block_size: u16,
    pub first_block: u16,
}

/// Ports `porter book` never picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Avoid {
    pub ports: Vec<u16>,
    pub reason: String,
    pub checked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub path: Option<String>,
    /// First port of each block the project owns.
    pub blocks: Vec<u16>,
    /// Permanent services.
    pub services: Vec<Service>,
    /// Open activities: their ports count as booked.
    pub activities: Vec<Activity>,
    /// Released activities: kept as they were, ports not booked.
    pub archive: Vec<Activity>,
    pub notes: Vec<Note>,
}

/// A named, temporary group of services inside a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub opened: String,
    /// `YYYY-MM-DD`; set only in the archive.
    pub released: Option<String>,
    pub services: Vec<Service>,
}

/// v1 `history` prose, read-only after migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub date: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub port: u16,
    pub id: String,
    pub title: Option<String>,
    pub kind: ServiceKind,
    /// Values as written; numbers and booleans are kept as their text.
    pub env: BTreeMap<String, String>,
    pub health: Option<Health>,
    /// Why this port is outside the project's blocks.
    pub outside_block: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceKind {
    Process {
        cmd: Vec<String>,
        cwd: Option<String>,
    },
    Docker(DockerTarget),
    /// A booking with nothing to start or stop.
    Reserved,
}

impl ServiceKind {
    pub fn name(&self) -> &'static str {
        match self {
            ServiceKind::Process { .. } => "process",
            ServiceKind::Docker(_) => "docker",
            ServiceKind::Reserved => "reserved",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerTarget {
    Container(String),
    Compose { file: String, service: String },
}

/// `health: { http: /path }`: an HTTP path checked on the service's port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub http: String,
}

/// `<project>/<service>`: the one address of a service, wherever it lives
/// (spec §5.2). The same key as v0.1 uses in the API, `state.json` and logs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceKey(pub String);

impl ServiceKey {
    pub fn new(project: &str, service: &str) -> ServiceKey {
        ServiceKey(format!("{project}/{service}"))
    }
}

impl fmt::Display for ServiceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a live service is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin<'a> {
    /// The project's permanent `services`.
    Project,
    /// An open activity, by id.
    Activity(&'a str),
}

impl Registry {
    /// Every addressable service: the projects' own and those of open
    /// activities. Archived services are not yielded.
    pub fn services(&self) -> impl Iterator<Item = (ServiceKey, &Service, Origin<'_>)> {
        self.projects.iter().flat_map(|p| {
            let own = p
                .services
                .iter()
                .map(move |s| (ServiceKey::new(&p.id, &s.id), s, Origin::Project));
            let open = p.activities.iter().flat_map(move |a| {
                a.services
                    .iter()
                    .map(move |s| (ServiceKey::new(&p.id, &s.id), s, Origin::Activity(&a.id)))
            });
            own.chain(open)
        })
    }
}
