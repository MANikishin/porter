//! Windows: every own service runs in its own Job Object.
//!
//! - The child is created suspended, put into a new job and only then
//!   resumed, so a grandchild cannot start outside it. If any step fails,
//!   the child is terminated while still suspended, having run nothing.
//! - The job does not kill on close: services outlive a daemon restart.
//! - The job is named (`Local\porter-<pid>-<start time>`), the name goes
//!   into `state.json`, and a duplicate of the job handle is placed in the
//!   service's leader process. A job exists while a handle to it is open,
//!   so the job, with npm → node and everything else in it, outlives the
//!   daemon as long as the leader runs, and a restarted daemon opens it
//!   again by name. Assigning the leader to a new job would not do: it
//!   nests the new job under the old one and moves the leader alone, so
//!   its children would stay out of reach.
//! - If the job cannot be opened again, the leader and its descendants
//!   (by parent PID, each started no earlier than its parent) are put into
//!   a new job.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, GetLastError, DUPLICATE_SAME_ACCESS, ERROR_ACCESS_DENIED,
    FILETIME, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, GetConsoleCP, CTRL_BREAK_EVENT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, Thread32First, Thread32Next,
    PROCESSENTRY32W, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    JobObjectBasicAccountingInformation, OpenJobObjectW, QueryInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenThread, ResumeThread, TerminateProcess,
    WaitForSingleObject, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, THREAD_SUSPEND_RESUME,
};

use super::{Scope, StopError};
use crate::daemon::discovery::ProcessInfo;

/// `JOB_OBJECT_ALL_ACCESS` (not exported by windows-sys): standard rights,
/// synchronize, and every job-specific right.
const JOB_OBJECT_ALL_ACCESS: u32 = 0x000F_0000 | 0x0010_0000 | 0x3F;

/// Seconds between 1601-01-01 (FILETIME) and 1970-01-01 (Unix epoch).
const EPOCH_DIFFERENCE_SECS: u64 = 11_644_473_600;

/// An owned Win32 handle, closed on drop.
#[derive(Debug)]
struct Handle(HANDLE);

// SAFETY: these kernel handles may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by us and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open_process(access: u32, pid: u32) -> Option<Handle> {
    // SAFETY: OpenProcess returns null on failure, which is checked.
    let h = unsafe { OpenProcess(access, 0, pid) };
    (!h.is_null()).then_some(Handle(h))
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

/// The Job Object of an own service, with its name.
#[derive(Debug, Clone)]
pub(super) struct Group {
    job: Arc<Handle>,
    name: String,
}

fn create_job(name: &str) -> io::Result<Group> {
    let wide_name = wide(name);
    // SAFETY: default security, a NUL-terminated name; null is checked.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), wide_name.as_ptr()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Group {
        job: Arc::new(Handle(job)),
        name: name.to_string(),
    })
}

/// Places a duplicate of the job handle in `process`, which keeps the job
/// alive while the daemon is gone.
fn hand_job_to(group: &Group, process: HANDLE) -> io::Result<()> {
    let mut copy: HANDLE = std::ptr::null_mut();
    // SAFETY: valid source and target process handles; `copy` receives a
    // handle in the target's table, which only the target can close.
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            group.job.0,
            process,
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn job_name(group: &Group) -> Option<String> {
    Some(group.name.clone())
}

/// Suspended, so it runs nothing before it is in its job; a group of its
/// own, so `CTRL_BREAK` reaches it and its console children. A daemon with
/// a console (a terminal's) shares it with the service; a daemon without
/// one gives the service a console of its own without a window
/// (`CREATE_NO_WINDOW`), so no service opens a window either way (spec log
/// row "Windows graceful stop").
pub(super) fn prepare(command: &mut Command) {
    let mut flags = CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP;
    if !daemon_has_console() {
        flags |= CREATE_NO_WINDOW;
    }
    command.creation_flags(flags);
}

/// Puts the suspended child into its named job, hands it the job handle,
/// then resumes it. On any failure the child is terminated still
/// suspended and is never resumed.
pub(super) fn contain(child: &Child, pid: u32, start_time: u64) -> io::Result<Group> {
    let process = child.as_raw_handle() as HANDLE;
    let terminate = |e: io::Error| {
        // SAFETY: our child's handle; it has run nothing yet.
        unsafe {
            TerminateProcess(process, 1);
        }
        e
    };
    let group = create_job(&format!(r"Local\porter-{pid}-{start_time}")).map_err(terminate)?;
    // SAFETY: both handles are valid for the call.
    if unsafe { AssignProcessToJobObject(group.job.0, process) } == 0 {
        return Err(terminate(io::Error::last_os_error()));
    }
    hand_job_to(&group, process).map_err(terminate)?;
    match resume_threads(pid) {
        Ok(0) => Err(terminate(io::Error::other("no thread to resume"))),
        Ok(_) => Ok(group),
        Err(e) => Err(terminate(e)),
    }
}

/// Resumes every thread of `pid` and counts them: a process created
/// suspended has one.
fn resume_threads(pid: u32) -> io::Result<usize> {
    // SAFETY: the snapshot handle is checked and closed by `Handle`.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot.is_null() || snapshot as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    let snapshot = Handle(snapshot);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = 0;
    // SAFETY: `entry` is sized as the API expects.
    let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: null is checked; the thread handle is closed by `Handle`.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if thread.is_null() {
                return Err(io::Error::last_os_error());
            }
            let thread = Handle(thread);
            // SAFETY: a valid thread handle with resume rights.
            if unsafe { ResumeThread(thread.0) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            resumed += 1;
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
    }
    Ok(resumed)
}

/// Opens the service's job again by its name; if that fails, puts the
/// leader and its descendants into a new job.
pub(super) fn adopt(pid: u32, start_time: u64, job: Option<&str>) -> Option<Group> {
    let leader = open_process(
        PROCESS_SET_QUOTA
            | PROCESS_TERMINATE
            | PROCESS_QUERY_LIMITED_INFORMATION
            | PROCESS_DUP_HANDLE,
        pid,
    )?;
    if let Some(name) = job {
        let wide_name = wide(name);
        // SAFETY: a NUL-terminated name; null is checked.
        let handle = unsafe { OpenJobObjectW(JOB_OBJECT_ALL_ACCESS, 0, wide_name.as_ptr()) };
        if !handle.is_null() {
            let group = Group {
                job: Arc::new(Handle(handle)),
                name: name.to_string(),
            };
            if in_job(&group, leader.0) {
                return Some(group);
            }
        }
    }
    let group = create_job(&format!(
        r"Local\porter-{pid}-{start_time}-{}",
        std::process::id()
    ))
    .ok()?;
    let mut members = vec![(pid, leader)];
    members.extend(descendants(pid));
    for (_, process) in &members {
        // SAFETY: valid handles; a process that refuses stays out.
        unsafe {
            AssignProcessToJobObject(group.job.0, process.0);
        }
    }
    hand_job_to(&group, members[0].1 .0).ok()?;
    in_job(&group, members[0].1 .0).then_some(group)
}

/// The descendants of `root`, each opened for assignment, by parent PID;
/// a child is taken only if it started no earlier than its parent, so a
/// reused parent PID does not adopt a stranger.
fn descendants(root: u32) -> Vec<(u32, Handle)> {
    // SAFETY: the snapshot handle is checked and closed by `Handle`.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() || snapshot as isize == -1 {
        return Vec::new();
    }
    let snapshot = Handle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut links = Vec::new();
    // SAFETY: `entry` is sized as the API expects.
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) } != 0;
    while more {
        links.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &mut entry) } != 0;
    }
    let access = PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
    let mut found = Vec::new();
    let mut parents = vec![(root, creation_secs_of(root))];
    while let Some((parent, parent_started)) = parents.pop() {
        for &(pid, ppid) in &links {
            if ppid != parent || pid == parent || found.iter().any(|(p, _)| *p == pid) {
                continue;
            }
            let Some(handle) = open_process(access, pid) else {
                continue;
            };
            let started = creation_secs(handle.0);
            if started.is_some() && parent_started.is_some() && started < parent_started {
                continue; // older than its "parent": the parent PID was reused
            }
            parents.push((pid, started));
            found.push((pid, handle));
        }
    }
    found
}

fn creation_secs_of(pid: u32) -> Option<u64> {
    let handle = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    creation_secs(handle.0)
}

/// A process's creation time in seconds since the Unix epoch, the unit of
/// its start mark on Windows.
fn creation_secs(process: HANDLE) -> Option<u64> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: a valid handle and four out parameters.
    let ok = unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    (ticks / 10_000_000).checked_sub(EPOCH_DIFFERENCE_SECS)
}

fn in_job(group: &Group, process: HANDLE) -> bool {
    let mut inside = 0;
    // SAFETY: valid handles and an out parameter.
    let ok = unsafe { IsProcessInJob(process, group.job.0, &mut inside) };
    ok != 0 && inside != 0
}

/// One console at a time: a process is attached to one console at most.
static CONSOLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether the daemon has a console: started from a terminal, it keeps the
/// terminal's; started by a logon task, it left the one made for it
/// (`daemon::run`), and has none.
fn daemon_has_console() -> bool {
    // SAFETY: a plain query; 0 means no console.
    unsafe { GetConsoleCP() != 0 }
}

/// `CTRL_BREAK` to the service's group. A daemon with a console shares it
/// with its services and sends there; a daemon without one attaches to the
/// service's own windowless console for the send and detaches. A daemon
/// with a console never leaves it: after a `FreeConsole` and an
/// `AttachConsole` back, a Ctrl+Break ended the daemon without its handler
/// logging the stop on windows-latest (Checks #122; the console-switch
/// measurement in `crates/porter/tests/daemon.rs` tells why). If the event
/// cannot be sent, the forced stop follows the grace period.
pub(super) fn polite_stop(_group: &Group, pid: u32) {
    let _one = CONSOLE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: console calls on this process and on our own child's console.
    unsafe {
        if daemon_has_console() {
            GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
        } else if AttachConsole(pid) != 0 {
            GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid);
            FreeConsole();
        }
    }
}

pub(super) fn force_stop(group: &Group) {
    // SAFETY: a job handle of ours.
    unsafe {
        TerminateJobObject(group.job.0, 1);
    }
}

/// Whether any process is left in the job.
pub(super) fn group_alive(group: &Group) -> bool {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: the buffer is the structure of the class asked for.
    let ok = unsafe {
        QueryInformationJobObject(
            group.job.0,
            JobObjectBasicAccountingInformation,
            (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            std::ptr::null_mut(),
        )
    };
    ok != 0 && info.ActiveProcesses > 0
}

/// A process is the service's when it is in the service's job.
pub(super) fn owns(group: &Group, _pid: u32, proc: &ProcessInfo) -> bool {
    open_process(PROCESS_QUERY_LIMITED_INFORMATION, proc.pid)
        .is_some_and(|process| in_job(group, process.0))
}

/// Windows has no process groups to share: the one process is stopped.
pub(super) fn foreign_scope(_pid: u32) -> Result<Scope, StopError> {
    Ok(Scope::Process)
}

/// Whether the process `pid` has ended. Windows keeps an exited process in
/// the process list, creation time and all, while any handle to it is open
/// (another process's too: an antivirus, a process explorer), so a listing
/// alone does not prove it runs (POR-38). The wait needs only `SYNCHRONIZE`,
/// asked on a handle of its own; a process that cannot be opened for it
/// counts as running, as it did before this check.
pub(super) fn has_exited(pid: u32) -> bool {
    open_process(PROCESS_SYNCHRONIZE, pid).is_some_and(|process| {
        // SAFETY: a handle with synchronize rights; a zero timeout only polls.
        unsafe { WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 }
    })
}

/// The answer to a refused open or terminate with Win32 error `code`. A
/// process that has exited is gone, whatever the error: terminating an
/// exited process fails with `ERROR_ACCESS_DENIED` (documented for
/// `TerminateProcess`). A running one keeps the error, so a protected
/// process or another user's still reports "access denied".
fn refusal(code: u32, exited: bool) -> Result<(), StopError> {
    if exited {
        return Ok(());
    }
    Err(match code {
        ERROR_ACCESS_DENIED => StopError::Signal("access denied".into()),
        code => StopError::Signal(io::Error::from_raw_os_error(code as i32).to_string()),
    })
}

/// There is no polite way to stop another console's process: it is
/// terminated. The handle is opened first and its creation time compared
/// with `start_time` on that same handle, so the process checked is the
/// process terminated. While that handle is held the PID cannot be reused,
/// so `has_exited` asks about the same process.
pub(super) fn signal_foreign(
    pid: u32,
    start_time: u64,
    _scope: Scope,
    _force: bool,
) -> Result<(), StopError> {
    let Some(process) = open_process(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, pid)
    else {
        // SAFETY: reads the calling thread's last error, before any other call.
        return match unsafe { GetLastError() } {
            ERROR_ACCESS_DENIED => refusal(ERROR_ACCESS_DENIED, has_exited(pid)),
            _ => Ok(()), // gone
        };
    };
    if creation_secs(process.0).is_some_and(|secs| secs != start_time) {
        return Err(StopError::NotTheSameProcess);
    }
    // SAFETY: a handle with terminate rights.
    if unsafe { TerminateProcess(process.0, 1) } == 0 {
        // SAFETY: as above.
        let code = unsafe { GetLastError() };
        return refusal(code, has_exited(pid));
    }
    Ok(())
}

pub(super) fn signal_of(_status: &ExitStatus) -> Option<i32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `cmd` that ends at once.
    fn short_lived() -> Command {
        let mut command = crate::daemon::spawn::quiet("cmd");
        command.args(["/C", "exit 0"]);
        command
    }

    /// POR-38: `TerminateProcess` of an exited process fails with
    /// `ERROR_ACCESS_DENIED`; that is a process already gone, not a refusal.
    #[test]
    fn signal_foreign_of_an_exited_process_still_held_is_done() {
        // The handle held by `held` keeps the exited process listed and
        // openable, as any handle held elsewhere does (an antivirus, a
        // process explorer).
        let mut held = short_lived().spawn().expect("start cmd");
        held.wait().expect("cmd exits");
        let pid = held.id();
        let start = creation_secs_of(pid).expect("an exited process held open is still openable");
        assert_eq!(signal_foreign(pid, start, Scope::Process, false), Ok(()));
        assert_eq!(signal_foreign(pid, start, Scope::Process, true), Ok(()));
    }

    #[test]
    fn has_exited_tells_an_exited_process_held_open_from_a_running_one() {
        // `cmd /K` with a piped stdin waits for a command: it runs until
        // killed.
        let mut running = crate::daemon::spawn::quiet("cmd")
            .arg("/K")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("start cmd");
        let mut held = short_lived().spawn().expect("start cmd");
        held.wait().expect("cmd exits");
        let (running_exited, held_exited) = (has_exited(running.id()), has_exited(held.id()));
        running.kill().expect("kill cmd");
        running.wait().expect("cmd ends");
        assert!(!running_exited, "a running process has not exited");
        assert!(held_exited, "an exited process held open has");
    }

    #[test]
    fn a_refusal_of_a_running_process_keeps_its_error() {
        assert_eq!(
            refusal(ERROR_ACCESS_DENIED, false),
            Err(StopError::Signal("access denied".into()))
        );
        assert_eq!(refusal(ERROR_ACCESS_DENIED, true), Ok(()));
        let other = refusal(windows_sys::Win32::Foundation::ERROR_INVALID_HANDLE, false);
        assert!(
            matches!(&other, Err(StopError::Signal(m)) if m != "access denied"),
            "{other:?}"
        );
        assert_eq!(
            refusal(windows_sys::Win32::Foundation::ERROR_INVALID_HANDLE, true),
            Ok(())
        );
    }
}
