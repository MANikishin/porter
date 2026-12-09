//! `porter book`: the booking algorithm of spec §5.4.
//!
//! 1. Candidates are the project's own blocks, in ascending order.
//! 2. A port is skipped when it is booked (a service of any project or of
//!    an open activity; archived ones are not bookings), in `avoid`, or
//!    listening right now (`net::is_listening`: 127.0.0.1 **and** ::1).
//! 3. Too few: the next free block by `allocation` is added to the project
//!    and searched the same way. A block is free when no project owns a port
//!    of it and no `avoid` port falls inside it (so Porter's own 7720 block,
//!    in `avoid` by default, is never handed out).
//! 4. The activity is written with `opened` = today and one `reserved`
//!    placeholder per port, `port-<n>`, which `porter add` later replaces.

use std::collections::HashSet;

use super::doc::{EditError, RegistryDoc};
use super::model::{Activity, Registry, Service, ServiceKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookError {
    NoProject(String),
    /// The id is taken by an open or an archived activity of the project.
    ActivityExists {
        project: String,
        activity: String,
    },
    /// `--ports` must be at least 1.
    BadCount,
    /// The port range ran out before `wanted` ports were found.
    NoFreePorts {
        wanted: usize,
    },
    Edit(EditError),
}

impl From<EditError> for BookError {
    fn from(e: EditError) -> Self {
        BookError::Edit(e)
    }
}

/// The first block by `allocation` that no project owns (`also_taken`: blocks
/// chosen but not written yet) and no `avoid` port falls into. `None` when
/// the port range runs out.
pub fn next_free_block(reg: &Registry, also_taken: &[u16]) -> Option<u16> {
    let size = u32::from(reg.allocation.block_size);
    let owned: Vec<u32> = reg
        .projects
        .iter()
        .flat_map(|p| p.blocks.iter())
        .chain(also_taken)
        .map(|b| u32::from(*b))
        .collect();
    let avoid: Vec<u32> = reg
        .avoid
        .iter()
        .flat_map(|a| a.ports.iter().map(|p| u32::from(*p)))
        .collect();
    let overlaps = |a: u32, b: u32| a < b + size && b < a + size;
    let mut next = u32::from(reg.allocation.first_block);
    while next + size - 1 <= u32::from(u16::MAX) {
        let taken = owned.iter().any(|&o| overlaps(o, next))
            || avoid.iter().any(|a| (next..next + size).contains(a));
        if !taken {
            return u16::try_from(next).ok();
        }
        next += size;
    }
    None
}

/// How many listening probes run at once.
const PROBES_AT_ONCE: usize = 16;

/// `listening(port)` for every port, in order, [`PROBES_AT_ONCE`] at a time.
fn probe_all(ports: &[u16], listening: &(dyn Fn(u16) -> bool + Sync)) -> Vec<bool> {
    let mut busy = Vec::with_capacity(ports.len());
    for chunk in ports.chunks(PROBES_AT_ONCE) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|&port| scope.spawn(move || listening(port)))
                .collect();
            // A probe that panics counts as listening: never book on a doubt.
            busy.extend(handles.into_iter().map(|h| h.join().unwrap_or(true)));
        });
    }
    busy
}

/// The id of the placeholder that books `port` in an activity.
pub fn placeholder_id(port: u16) -> String {
    format!("port-{port}")
}

/// Whether `service` is a booking placeholder written by [`book`].
pub fn is_placeholder(service: &Service) -> bool {
    service.kind == ServiceKind::Reserved && service.id == placeholder_id(service.port)
}

/// Books `n` ports for a new activity of `project` and writes it into `doc`.
/// Returns the ports in ascending order. On an error `doc` is unchanged.
#[allow(clippy::too_many_arguments)]
pub fn book(
    doc: &mut RegistryDoc,
    project: &str,
    activity: &str,
    n: usize,
    title: Option<String>,
    today: &str,
    listening: &(dyn Fn(u16) -> bool + Sync),
) -> Result<Vec<u16>, BookError> {
    if n == 0 {
        return Err(BookError::BadCount);
    }
    let reg = doc
        .registry()
        .map_err(|e| EditError::Internal(format!("{e:?}")))?;
    let p = reg
        .projects
        .iter()
        .find(|p| p.id == project)
        .ok_or_else(|| BookError::NoProject(project.to_string()))?;
    if p.activities
        .iter()
        .chain(&p.archive)
        .any(|a| a.id == activity)
    {
        return Err(BookError::ActivityExists {
            project: project.into(),
            activity: activity.into(),
        });
    }
    let size = u32::from(reg.allocation.block_size);
    let booked: HashSet<u16> = reg.services().map(|(_, s, _)| s.port).collect();
    let avoid: HashSet<u16> = reg
        .avoid
        .iter()
        .flat_map(|a| a.ports.iter().copied())
        .collect();
    // The free ports of one block, lowest first, at most `want` of them.
    // The registry checks are cheap; the listening probes run in parallel
    // (a probe of a free port costs up to 400 ms on Windows, and the lock is
    // held meanwhile).
    let free_in = |start: u16, want: usize| -> Vec<u16> {
        let candidates: Vec<u16> = (u32::from(start)..u32::from(start) + size)
            .filter_map(|p| u16::try_from(p).ok())
            .filter(|p| !booked.contains(p) && !avoid.contains(p))
            .collect();
        let busy = probe_all(&candidates, listening);
        candidates
            .into_iter()
            .zip(busy)
            .filter(|(_, busy)| !busy)
            .map(|(p, _)| p)
            .take(want)
            .collect()
    };

    let mut own: Vec<u16> = p.blocks.clone();
    own.sort_unstable();
    let mut ports: Vec<u16> = Vec::new();
    for b in &own {
        if ports.len() < n {
            ports.extend(free_in(*b, n - ports.len()));
        }
    }

    // More blocks by allocation (spec §5.4 step 4). A block that gives no
    // port is tried but not kept.
    let mut tried: Vec<u16> = Vec::new();
    let mut new_blocks: Vec<u16> = Vec::new();
    while ports.len() < n {
        let Some(block) = next_free_block(&reg, &tried) else {
            return Err(BookError::NoFreePorts { wanted: n });
        };
        tried.push(block);
        let got = free_in(block, n - ports.len());
        if !got.is_empty() {
            new_blocks.push(block);
            ports.extend(got);
        }
    }

    let placeholders = ports
        .iter()
        .map(|&port| Service {
            port,
            id: placeholder_id(port),
            title: None,
            kind: ServiceKind::Reserved,
            env: Default::default(),
            health: None,
            outside_block: None,
        })
        .collect();
    let new = Activity {
        id: activity.to_string(),
        title: title.unwrap_or_else(|| activity.to_string()),
        opened: today.to_string(),
        released: None,
        services: placeholders,
    };
    let mut edited = doc.clone();
    for b in &new_blocks {
        edited.add_block(project, *b)?;
    }
    edited.add_activity(project, new)?;
    *doc = edited;
    Ok(ports)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    NoProject(String),
    NoActivity {
        project: String,
        activity: String,
    },
    PortOutsideActivity {
        port: u16,
        ports: Vec<u16>,
    },
    PortInUse {
        port: u16,
        service: String,
    },
    /// A log exists under the new service's id: an earlier service had it.
    IdHasLog(String),
    Edit(EditError),
}

impl From<EditError> for AddError {
    fn from(e: EditError) -> Self {
        AddError::Edit(e)
    }
}

/// `porter add`: puts `service` on one of the activity's booked ports, in
/// place of that port's placeholder. A port the activity does not hold, or
/// one already given to a real service, is refused, and so is an id that
/// already has a log (`id_has_log`): the new service would inherit it.
pub fn add_service(
    doc: &mut RegistryDoc,
    project: &str,
    activity: &str,
    service: Service,
    id_has_log: bool,
) -> Result<(), AddError> {
    let reg = doc
        .registry()
        .map_err(|e| EditError::Internal(format!("{e:?}")))?;
    let p = reg
        .projects
        .iter()
        .find(|p| p.id == project)
        .ok_or_else(|| AddError::NoProject(project.into()))?;
    let a = p
        .activities
        .iter()
        .find(|a| a.id == activity)
        .ok_or_else(|| AddError::NoActivity {
            project: project.into(),
            activity: activity.into(),
        })?;
    let Some(current) = a.services.iter().find(|s| s.port == service.port) else {
        let mut ports: Vec<u16> = a.services.iter().map(|s| s.port).collect();
        ports.sort_unstable();
        return Err(AddError::PortOutsideActivity {
            port: service.port,
            ports,
        });
    };
    if !is_placeholder(current) {
        return Err(AddError::PortInUse {
            port: service.port,
            service: current.id.clone(),
        });
    }
    if id_has_log {
        return Err(AddError::IdHasLog(service.id));
    }
    let key = super::model::ServiceKey::new(project, &current.id);
    doc.replace_service(&key, service)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseError {
    NoProject(String),
    NoActivity { project: String, activity: String },
    Listening(Vec<u16>),
    Edit(EditError),
}

impl From<EditError> for ReleaseError {
    fn from(e: EditError) -> Self {
        ReleaseError::Edit(e)
    }
}

/// `porter release`: moves the activity into the archive with `released` =
/// today. Refused while any of its ports is listening, whoever holds it
/// (spec §6): stop it first. Returns the activity's ports.
pub fn release(
    doc: &mut RegistryDoc,
    project: &str,
    activity: &str,
    today: &str,
    listening: &dyn Fn(u16) -> bool,
) -> Result<Vec<u16>, ReleaseError> {
    let reg = doc
        .registry()
        .map_err(|e| EditError::Internal(format!("{e:?}")))?;
    let p = reg
        .projects
        .iter()
        .find(|p| p.id == project)
        .ok_or_else(|| ReleaseError::NoProject(project.into()))?;
    let a = p
        .activities
        .iter()
        .find(|a| a.id == activity)
        .ok_or_else(|| ReleaseError::NoActivity {
            project: project.into(),
            activity: activity.into(),
        })?;
    let mut ports: Vec<u16> = a.services.iter().map(|s| s.port).collect();
    ports.sort_unstable();
    let busy: Vec<u16> = ports
        .iter()
        .copied()
        .filter(|&port| listening(port))
        .collect();
    if !busy.is_empty() {
        return Err(ReleaseError::Listening(busy));
    }
    doc.archive_activity(project, activity, today)?;
    Ok(ports)
}
