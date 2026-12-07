//! Meaning rules of the registry (spec §5.3). The schema has already checked
//! the structure; these rules check what the structure cannot say. Ported from
//! v0.1 `src/registry/rules.ts`, extended to activities and the archive.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::check::Finding;
use super::model::{Registry, Service};
use crate::strings::registry as msg;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

/// Keys that look like secrets: `*_KEY`, `*_SECRET`, `*_TOKEN`, anything
/// with `PASSWORD`. Case does not matter.
pub fn is_secret_like(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    k.ends_with("_KEY") || k.ends_with("_SECRET") || k.ends_with("_TOKEN") || k.contains("PASSWORD")
}

/// `~` and `~/…` against `home`; `None` when the path needs a home we do not know.
pub fn expand_home(path: &str, home: Option<&Path>) -> Option<PathBuf> {
    if path == "~" {
        return home.map(Path::to_path_buf);
    }
    match path.strip_prefix("~/") {
        Some(rest) => home.map(|h| h.join(rest)),
        None => Some(PathBuf::from(path)),
    }
}

/// Every rule over `reg`. `path_exists` and `home` serve the one rule that
/// looks at the disk (a project folder that does not exist is a warning).
pub fn apply(
    reg: &Registry,
    path_exists: &dyn Fn(&Path) -> bool,
    home: Option<&Path>,
) -> Vec<(Level, Finding)> {
    let mut out = Vec::new();
    let mut add = |level, rule, message, path: String| {
        out.push((
            level,
            Finding {
                rule,
                message,
                path,
            },
        ))
    };
    let size = u32::from(reg.allocation.block_size);
    let range = |start: u16| format!("{start}–{}", u32::from(start) + size - 1);
    let within = |port: u16, start: u16| {
        u32::from(port) >= u32::from(start) && u32::from(port) < u32::from(start) + size
    };

    // 1. Blocks do not overlap.
    // Blocks with their project's index: ids may repeat (that is its own
    // error), so "another project" is decided by index, never by id.
    let blocks: Vec<(u16, usize, &str, String)> = reg
        .projects
        .iter()
        .enumerate()
        .flat_map(|(i, p)| {
            p.blocks
                .iter()
                .enumerate()
                .map(move |(j, b)| (*b, i, p.id.as_str(), format!("/projects/{i}/blocks/{j}")))
        })
        .collect();
    for (a, (x, _, x_project, _)) in blocks.iter().enumerate() {
        for (y, _, y_project, y_path) in &blocks[a + 1..] {
            if within(*y, *x) || within(*x, *y) {
                add(
                    Level::Error,
                    "block-overlap",
                    msg::block_overlap(&range(*y), y_project, &range(*x), x_project),
                    y_path.clone(),
                );
            }
        }
    }

    let avoid: HashMap<u16, &str> = reg
        .avoid
        .iter()
        .flat_map(|a| a.ports.iter().map(move |p| (*p, a.reason.as_str())))
        .collect();
    let mut owners: HashMap<u16, String> = HashMap::new();
    let mut project_ids = HashSet::new();

    for (i, p) in reg.projects.iter().enumerate() {
        // 5. Project id is unique.
        if !project_ids.insert(p.id.as_str()) {
            add(
                Level::Error,
                "project-id-duplicate",
                msg::project_id_duplicate(&p.id),
                format!("/projects/{i}/id"),
            );
        }

        // 5. Activity id is unique within the project, the archive included.
        let mut activity_ids = HashSet::new();
        let all_activities = p
            .activities
            .iter()
            .enumerate()
            .map(|(k, a)| (a, format!("/projects/{i}/activities/{k}/id")))
            .chain(
                p.archive
                    .iter()
                    .enumerate()
                    .map(|(k, a)| (a, format!("/projects/{i}/archive/{k}/id"))),
            );
        for (a, path) in all_activities {
            if !activity_ids.insert(a.id.as_str()) {
                add(
                    Level::Error,
                    "activity-id-duplicate",
                    msg::activity_id_duplicate(&a.id, &p.id),
                    path,
                );
            }
        }

        // Live services: the project's own, then those of open activities.
        // 7. Archived services are not checked: not addressable, not booked.
        let live: Vec<(&Service, String)> =
            p.services
                .iter()
                .enumerate()
                .map(|(k, s)| (s, format!("/projects/{i}/services/{k}")))
                .chain(p.activities.iter().enumerate().flat_map(|(k, a)| {
                    a.services.iter().enumerate().map(move |(m, s)| {
                        (s, format!("/projects/{i}/activities/{k}/services/{m}"))
                    })
                }))
                .collect();
        let in_own_blocks = |port: u16| p.blocks.iter().any(|b| within(port, *b));
        let mut service_ids = HashSet::new();

        for (s, at) in live {
            // 5. Service id is unique across services and open activities.
            if !service_ids.insert(s.id.as_str()) {
                add(
                    Level::Error,
                    "service-id-duplicate",
                    msg::service_id_duplicate(&s.id, &p.id),
                    format!("{at}/id"),
                );
            }
            // 2. A port is booked once.
            match owners.get(&s.port) {
                Some(owner) => add(
                    Level::Error,
                    "port-duplicate",
                    msg::port_duplicate(s.port, owner),
                    format!("{at}/port"),
                ),
                None => {
                    owners.insert(s.port, format!("{}/{}", p.id, s.id));
                }
            }
            // 6. Another project's block is never booked, not even with
            // outside_block. A port also inside an own block is already a
            // block-overlap: not reported twice.
            let foreign = if in_own_blocks(s.port) {
                None
            } else {
                blocks
                    .iter()
                    .find(|(b, owner, _, _)| *owner != i && within(s.port, *b))
            };
            match foreign {
                Some((b, _, owner, _)) => add(
                    Level::Error,
                    "port-in-foreign-block",
                    msg::port_in_foreign_block(s.port, &range(*b), owner),
                    format!("{at}/port"),
                ),
                // 3. Outside the own blocks only with a reason. Not inside a
                // foreign block: the outside_block advice would not help there,
                // and agents follow it.
                None if !in_own_blocks(s.port) && s.outside_block.is_none() => add(
                    Level::Error,
                    "port-outside-block",
                    msg::port_outside_block(s.port, &p.id),
                    format!("{at}/port"),
                ),
                None => {}
            }
            // 4. An avoid port already in the registry is a warning (spec §5.5).
            if let Some(reason) = avoid.get(&s.port) {
                add(
                    Level::Warning,
                    "port-in-avoid",
                    msg::port_in_avoid(s.port, reason),
                    format!("{at}/port"),
                );
            }
            for key in s.env.keys() {
                // A warning: the key name is only a guess (`TOKEN_URL`), and an
                // error would block every write, `porter book` included.
                if is_secret_like(key) {
                    add(
                        Level::Warning,
                        "env-secret",
                        msg::env_secret(key),
                        format!("{at}/env/{key}"),
                    );
                }
            }
        }

        if let Some(path) = &p.path {
            if let Some(full) = expand_home(path, home) {
                if !path_exists(&full) {
                    add(
                        Level::Warning,
                        "path-missing",
                        msg::path_missing(path),
                        format!("/projects/{i}/path"),
                    );
                }
            }
        }
    }
    out
}
