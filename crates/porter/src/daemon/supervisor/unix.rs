//! macOS and Linux: every own service leads its own process group.

use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};

use super::{Scope, StopError};
use crate::daemon::discovery::ProcessInfo;

/// The process group of an own service; its id is the service's PID.
#[derive(Debug, Clone)]
pub(super) struct Group {
    pgid: libc::pid_t,
}

/// The child leads a new group, so a stop reaches its grandchildren.
pub(super) fn prepare(command: &mut Command) {
    command.process_group(0);
}

pub(super) fn contain(child: &Child, _pid: u32, _start_time: u64) -> io::Result<Group> {
    group_of_leader(child.id()).ok_or_else(|| io::Error::other("bad PID"))
}

/// A re-adopted service led its own group when Porter started it; a PID
/// that does not lead one is not taken, so a stop can never hit another
/// group.
pub(super) fn adopt(pid: u32, _start_time: u64, _job: Option<&str>) -> Option<Group> {
    let group = group_of_leader(pid)?;
    // SAFETY: getpgid only reads kernel state.
    (unsafe { libc::getpgid(group.pgid) } == group.pgid).then_some(group)
}

/// Unix keeps no job name: the group id is the PID.
pub(super) fn job_name(_group: &Group) -> Option<String> {
    None
}

fn group_of_leader(pid: u32) -> Option<Group> {
    // PID 0 and 1 would make the group signal hit our own group or init.
    let pgid = libc::pid_t::try_from(pid).ok().filter(|p| *p > 1)?;
    Some(Group { pgid })
}

pub(super) fn polite_stop(group: &Group, _pid: u32) {
    signal(-group.pgid, libc::SIGTERM);
}

pub(super) fn force_stop(group: &Group) {
    signal(-group.pgid, libc::SIGKILL);
}

/// Whether any process of the group is left.
pub(super) fn group_alive(group: &Group) -> bool {
    // SAFETY: signal 0 only checks that the group exists.
    let result = unsafe { libc::kill(-group.pgid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// A process is the service's when it is in the service's group.
pub(super) fn owns(group: &Group, _pid: u32, proc: &ProcessInfo) -> bool {
    proc.pgid == u32::try_from(group.pgid).ok()
}

/// The group only when the process leads it; otherwise the group is shared
/// with its parent (an agent, a shell) and only the process is signalled.
/// The group the daemon runs in is never signalled.
pub(super) fn foreign_scope(pid: u32) -> Result<Scope, StopError> {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return Ok(Scope::Process);
    };
    // SAFETY: getpgid and getpgrp only read kernel state.
    let (target_pgid, own_pgrp) = unsafe { (libc::getpgid(pid), libc::getpgrp()) };
    scope_for(pid, target_pgid, own_pgrp)
}

/// The pure decision of [`foreign_scope`].
fn scope_for(
    pid: libc::pid_t,
    target_pgid: libc::pid_t,
    own_pgrp: libc::pid_t,
) -> Result<Scope, StopError> {
    if pid <= 1 || target_pgid != pid {
        return Ok(Scope::Process);
    }
    if pid == own_pgrp {
        // It leads the daemon's own group (the shell that started it).
        return Err(StopError::Daemon);
    }
    Ok(Scope::Group)
}

pub(super) fn signal_foreign(
    pid: u32,
    _start_time: u64,
    scope: Scope,
    force: bool,
) -> Result<(), StopError> {
    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|p| *p > 1)
        .ok_or_else(|| StopError::Signal("refusing to signal PID 0 or 1".into()))?;
    let target = if scope == Scope::Group { -pid } else { pid };
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill only sends a signal to the target checked above.
    if unsafe { libc::kill(target, sig) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(()), // already gone
        Some(libc::EPERM) => Err(StopError::Signal("access denied".into())),
        _ => Err(StopError::Signal(error.to_string())),
    }
}

fn signal(target: libc::pid_t, sig: libc::c_int) {
    // SAFETY: kill only sends a signal; the target is a group of ours.
    unsafe {
        libc::kill(target, sig);
    }
}

/// Whether the process `pid` has ended. Never needed on unix: sysinfo
/// reports a process that has ended and waits to be collected as a zombie.
pub(super) fn has_exited(_pid: u32) -> bool {
    false
}

pub(super) fn signal_of(status: &ExitStatus) -> Option<i32> {
    status.signal()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_scope_is_the_group_only_for_a_leader_that_is_not_ours() {
        assert_eq!(scope_for(500, 500, 100), Ok(Scope::Group), "a leader");
        assert_eq!(
            scope_for(501, 500, 100),
            Ok(Scope::Process),
            "in its parent's group"
        );
        assert_eq!(
            scope_for(100, 100, 100),
            Err(StopError::Daemon),
            "leads our own group"
        );
        assert_eq!(
            scope_for(1, 1, 100),
            Ok(Scope::Process),
            "init, alone at most"
        );
    }
}
