//! `porter adopt <path>`: registers an existing project with the ports it
//! listens on now (spec §5.5). The CLI finds the listeners (discovery and
//! classification, `crates/porter/src/cli/local.rs`); this module turns them
//! into a project:
//!
//! - id: the folder name as a slug (`Demo App` → `demo-app`), or `--id`;
//!   title: the folder name, or `--title`;
//! - one `reserved` service per port, named after its process (`node`,
//!   `node-3001` for a second one), or `port-<n>` when the name gives no id;
//!   the command is not known, `porter add` describes it later;
//! - blocks: the block of the allocation grid (`first_block + k *
//!   block_size`) that holds each port (with 7600 and 10: 3000 → 3000, 5173
//!   → 5170); nothing listening → the next free block by `allocation`;
//! - a port another project holds is refused with a hint (`--skip-port`).
//!   An `avoid` port in use is only a warning (rule 4).

use std::collections::BTreeSet;

use super::book::{next_free_block, placeholder_id};
use super::doc::{EditError, RegistryDoc};
use super::model::{Project, Service, ServiceKind};
use crate::identity;
use crate::strings::registry as msg;

/// A port the project listens on now, and the name of the process holding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub port: u16,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptError {
    /// Not a valid id (`^[a-z0-9][a-z0-9-]*$`), or a folder name that gives none.
    BadId(String),
    /// A project with this path is already registered.
    PathTaken {
        project: String,
    },
    IdTaken(String),
    /// A port found in the folder is booked by another project (inside one
    /// of its blocks, or used by one of its services).
    PortTaken {
        port: u16,
        project: String,
    },
    /// Nothing listens and no block is free.
    NoFreeBlock,
    Edit(EditError),
}

impl From<EditError> for AdoptError {
    fn from(e: EditError) -> Self {
        AdoptError::Edit(e)
    }
}

/// `Demo App` → `demo-app`; `None` when nothing usable is left.
pub fn slug(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    is_id(&out).then_some(out)
}

/// A valid project or service id (`^[a-z0-9][a-z0-9-]*$`).
pub fn is_id(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The last component of a path written with `/` or `\`.
fn folder_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

/// The project id: `id` when given and valid, else the folder name as a slug.
pub fn choose_id(id: Option<&str>, path: &str) -> Result<String, AdoptError> {
    let folder = folder_name(path);
    match id {
        Some(id) if is_id(id) => Ok(id.to_string()),
        Some(id) => Err(AdoptError::BadId(id.to_string())),
        None => slug(folder).ok_or_else(|| AdoptError::BadId(folder.to_string())),
    }
}

/// The block of the allocation grid (`first_block + k * block_size`, also
/// below `first_block`) that holds `port`.
pub fn grid_block(port: u16, first_block: u16, size: u16) -> u16 {
    let (port, first, size) = (
        i64::from(port),
        i64::from(first_block),
        i64::from(size.max(1)),
    );
    let start = first + (port - first).div_euclid(size) * size;
    u16::try_from(start.max(0)).unwrap_or(0)
}

/// Adds the project for `path` to `doc` and returns it. On an error `doc` is
/// unchanged.
pub fn adopt(
    doc: &mut RegistryDoc,
    path: &str,
    id: Option<&str>,
    title: Option<&str>,
    found: &[Found],
) -> Result<Project, AdoptError> {
    let reg = doc
        .registry()
        .map_err(|e| EditError::Internal(format!("{e:?}")))?;
    let folder = folder_name(path);
    let id = choose_id(id, path)?;
    if let Some(p) = reg
        .projects
        .iter()
        .find(|p| p.path.as_deref() == Some(path))
    {
        return Err(AdoptError::PathTaken {
            project: p.id.clone(),
        });
    }
    if reg.projects.iter().any(|p| p.id == id) {
        return Err(AdoptError::IdTaken(id));
    }

    let mut found: Vec<&Found> = found.iter().collect();
    found.sort_by_key(|f| f.port);
    found.dedup_by_key(|f| f.port);
    // A port another project holds (in one of its blocks, or by a service)
    // is refused with a hint rather than a rule error.
    let size_32 = u32::from(reg.allocation.block_size);
    for f in &found {
        let port = u32::from(f.port);
        let owner = reg.projects.iter().find(|p| {
            p.blocks
                .iter()
                .any(|b| (u32::from(*b)..u32::from(*b) + size_32).contains(&port))
                || p.services
                    .iter()
                    .chain(p.activities.iter().flat_map(|a| a.services.iter()))
                    .any(|s| s.port == f.port)
        });
        if let Some(owner) = owner {
            return Err(AdoptError::PortTaken {
                port: f.port,
                project: owner.id.clone(),
            });
        }
    }
    let mut ids = BTreeSet::new();
    let services: Vec<Service> = found
        .iter()
        .map(|f| {
            let base = slug(&f.name).unwrap_or_else(|| placeholder_id(f.port));
            let sid = if ids.contains(&base) {
                format!("{base}-{}", f.port)
            } else {
                base
            };
            ids.insert(sid.clone());
            Service {
                port: f.port,
                id: sid,
                title: None,
                kind: ServiceKind::Reserved,
                env: Default::default(),
                health: None,
                outside_block: None,
            }
        })
        .collect();

    let size = reg.allocation.block_size;
    let blocks: Vec<u16> = if services.is_empty() {
        vec![next_free_block(&reg, &[]).ok_or(AdoptError::NoFreeBlock)?]
    } else {
        let first = reg.allocation.first_block;
        let set: BTreeSet<u16> = services
            .iter()
            .map(|s| grid_block(s.port, first, size))
            .collect();
        set.into_iter().collect()
    };

    let project = Project {
        id,
        title: title.map_or_else(|| folder.to_string(), String::from),
        path: Some(path.to_string()),
        blocks,
        services,
        activities: vec![],
        archive: vec![],
        notes: vec![],
    };
    doc.add_project(project.clone())?;
    Ok(project)
}

/// The text of a new registry: outside the Linux ephemeral range (32768 and
/// up), with Porter's own block and the macOS AirPlay ports in `avoid`.
pub fn new_registry_text() -> String {
    let porter: Vec<String> = (7720..=7729).map(|p: u16| p.to_string()).collect();
    format!(
        "# yaml-language-server: $schema={}\n# {}\nversion: 2\n\nallocation:\n  block_size: 10\n  first_block: 7600\n\navoid:\n  - ports: [{}]\n    reason: {}\n  - ports: [5000, 7000]\n    reason: {}\n\nprojects: []\n",
        identity::SCHEMA_URL,
        msg::NEW_REGISTRY_HEADER,
        porter.join(", "),
        msg::AVOID_PORTER,
        msg::AVOID_AIRPLAY,
    )
}
