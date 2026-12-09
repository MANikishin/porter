//! Process data through `sysinfo`: by PID for discovery (no CPU or RAM),
//! and the conversion that `metrics` shares.

use std::io;

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::{ProcessInfo, ProcessReader};

/// Reads parent, group, start time, cwd and name for the PIDs asked for.
pub(crate) struct SysProcesses {
    sys: System,
}

impl SysProcesses {
    pub(crate) fn new() -> io::Result<SysProcesses> {
        Ok(SysProcesses { sys: new_system()? })
    }
}

impl ProcessReader for SysProcesses {
    fn read(&mut self, pids: &[u32]) -> Vec<ProcessInfo> {
        // A fresh `System` per read: sysinfo keeps every process it was ever
        // asked about, and nothing removes the live ones no longer wanted.
        // Reads happen only when the key set changes, so this is cheap.
        if let Ok(sys) = new_system() {
            self.sys = sys;
        }
        let pids: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
        let kind = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cwd(UpdateKind::Always);
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, kind);
        pids.iter()
            .filter_map(|pid| self.sys.process(*pid))
            .map(info)
            .collect()
    }
}

/// The command lines (argv) of `pids`, for the hint `porter adopt` prints.
/// A process whose command line this user cannot read is left out. The
/// daemon never reads command lines: only this one-shot call does.
pub(crate) fn command_lines(pids: &[u32]) -> std::collections::BTreeMap<u32, Vec<String>> {
    let Ok(mut sys) = new_system() else {
        return Default::default();
    };
    let list: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    let kind = ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cmd(UpdateKind::Always);
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&list), true, kind);
    list.iter()
        .filter_map(|pid| {
            let cmd: Vec<String> = sys
                .process(*pid)?
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            (!cmd.is_empty()).then_some((pid.as_u32(), cmd))
        })
        .collect()
}

pub(crate) fn new_system() -> io::Result<System> {
    System::new().map_err(|e| io::Error::other(format!("cannot read processes: {e}")))
}

/// A `sysinfo` process as [`ProcessInfo`]. An empty cwd counts as unknown.
pub(crate) fn info(p: &Process) -> ProcessInfo {
    let pid = p.pid().as_u32();
    ProcessInfo {
        pid,
        ppid: p.parent().map(|pp| pp.as_u32()),
        pgid: pgid(pid),
        start_time: start_mark(p),
        cwd: p
            .cwd()
            .filter(|c| !c.as_os_str().is_empty())
            .map(|c| c.to_path_buf()),
        name: p.name().to_string_lossy().into_owned(),
        cpu: p.cpu_usage(),
        rss: p.memory(),
    }
}

#[cfg(unix)]
fn pgid(pid: u32) -> Option<u32> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    // SAFETY: getpgid takes a plain PID and only reads kernel state.
    let group = unsafe { libc::getpgid(pid) };
    u32::try_from(group).ok()
}

#[cfg(not(unix))]
fn pgid(_pid: u32) -> Option<u32> {
    None
}

/// When the process started, as a mark that identifies it with its PID
/// (spec §7.5): the value `ProcessInfo::start_time` and `state.json` hold.
///
/// Linux: clock ticks since boot (field 22 of `/proc/<pid>/stat`). sysinfo
/// turns them into seconds through the boot time, which moves with the
/// wall clock, so a clock step would change the mark of a running process.
/// macOS and Windows: seconds since the Unix epoch, from the start time the
/// kernel stored when the process started, which a clock step leaves alone.
pub(crate) fn start_mark(p: &Process) -> u64 {
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", p.pid().as_u32()));
        if let Some(ticks) = stat.ok().and_then(|s| super::linux::stat_start_time(&s)) {
            return ticks;
        }
    }
    p.start_time()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Linux: clock ticks since boot from `/proc/<pid>/stat`, not seconds
    /// derived from the wall clock, so a clock step (NTP) does not change
    /// a running process's mark and break its re-adoption.
    #[cfg(target_os = "linux")]
    #[test]
    fn start_time_is_boot_relative_ticks_on_linux() {
        let me = std::process::id();
        let stat = std::fs::read_to_string(format!("/proc/{me}/stat")).unwrap();
        let ticks = super::super::linux::stat_start_time(&stat).unwrap();
        let mut reader = SysProcesses::new().unwrap();
        let info = reader.read(&[me]);
        assert_eq!(info[0].start_time, ticks);
    }

    impl SysProcesses {
        /// How many processes `sysinfo` still holds between reads.
        fn retained(&self) -> usize {
            self.sys.processes().len()
        }
    }

    #[test]
    fn reads_keep_no_processes_between_calls() {
        let mut all = new_system().unwrap();
        all.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        let pids: Vec<u32> = all
            .processes()
            .keys()
            .map(|p| p.as_u32())
            .take(40)
            .collect();
        assert!(pids.len() >= 2, "at least this process and its parent");

        let mut reader = SysProcesses::new().unwrap();
        for pid in &pids {
            reader.read(&[*pid]);
            assert!(
                reader.retained() <= 1,
                "holds {} after reading one",
                reader.retained()
            );
        }
        let me = std::process::id();
        let infos = reader.read(&[me]);
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].pid, me);
    }
}
