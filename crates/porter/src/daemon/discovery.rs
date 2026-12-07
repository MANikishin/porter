//! Listening sockets and their owner processes, read in-process: no `lsof`,
//! `netstat`, `ss` or `ps` child processes (spec §7.1).
//!
//! The measured design (spec §14, "Listener discovery" and "Process
//! metrics — result"):
//! - every tick reads only the platform's listening-socket table and compares
//!   it with the previous one by (port, socket identity, address);
//! - only when that key set changes are the owners resolved and the process
//!   data (parent, group, start time, cwd, name) read, and only for the
//!   owners of new sockets and their parents;
//! - CPU and RAM are not read here at all: `metrics::Metrics` reads them on
//!   demand, while the UI is connected.
//!
//! One path per platform: Linux reads `/proc/net/tcp{,6}` and walks
//! `/proc/*/fd` on change; Windows reads `GetExtendedTcpTable`, which carries
//! the owners; macOS lists every process's descriptors and asks for socket
//! details only for descriptors it has not seen before.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod process;
#[cfg(windows)]
mod windows;

/// Every this many ticks the macOS table asks again about every socket
/// descriptor it took for a non-listening one, in case its number was
/// reused for a listener. Listening descriptors are asked every tick.
/// 10 rather than 5 to keep the idle budget on macOS (spec §14, "Budget
/// risk", option 1; plan T14): such a listener shows up within 20 s.
pub const FULL_RECHECK_TICKS: u64 = 10;

/// PID of a listener whose owner this user cannot see (a socket of another
/// user's process). The port is still reported as taken.
pub const UNKNOWN_OWNER: u32 = 0;

/// A listening TCP socket and one process that owns it. A socket shared by
/// several processes (a pre-forking server) gives one listener per owner.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Listener {
    pub port: u16,
    /// The owner, or [`UNKNOWN_OWNER`].
    pub pid: u32,
    /// The local address: `0.0.0.0`, `::`, `127.0.0.1`, `::1`, ….
    pub addr: IpAddr,
}

/// One process as discovery sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    /// `None` for a process without a parent (PID 1, Windows system processes).
    pub ppid: Option<u32>,
    /// Process group; `None` on Windows.
    pub pgid: Option<u32>,
    /// When the process started; with `pid` it identifies a process across
    /// PID reuse (spec §7.5). An opaque mark, compared only for equality:
    /// clock ticks since boot on Linux, seconds since the Unix epoch on
    /// macOS and Windows. A clock step does not change it on any of them.
    pub start_time: u64,
    /// `None` when the OS does not let this user read it. Then nothing is
    /// guessed from it (spec §14, "Windows foreign cwd").
    pub cwd: Option<PathBuf>,
    pub name: String,
    /// Percent of one core. Zero in tables from [`Discovery::refresh`].
    pub cpu: f32,
    /// Resident memory in bytes. Zero in tables from [`Discovery::refresh`].
    pub rss: u64,
}

/// Processes by PID. From [`Discovery::refresh`] it holds the listeners'
/// owners and their parents; from `metrics::Metrics::refresh` every process.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessTable {
    by_pid: BTreeMap<u32, ProcessInfo>,
}

impl ProcessTable {
    pub fn get(&self, pid: u32) -> Option<&ProcessInfo> {
        self.by_pid.get(&pid)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ProcessInfo> {
        self.by_pid.values()
    }

    pub fn len(&self) -> usize {
        self.by_pid.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_pid.is_empty()
    }
}

impl FromIterator<ProcessInfo> for ProcessTable {
    fn from_iter<I: IntoIterator<Item = ProcessInfo>>(iter: I) -> Self {
        ProcessTable {
            by_pid: iter.into_iter().map(|p| (p.pid, p)).collect(),
        }
    }
}

/// How much work discovery has done since it was created. The counters make
/// the budget design testable: a steady tick adds to `table_reads` only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscoveryStats {
    /// Calls to [`Discovery::refresh`].
    pub ticks: u64,
    /// Successful reads of the listening-socket table.
    pub table_reads: u64,
    /// Owner resolutions: one per change of the socket key set.
    pub owner_resolves: u64,
    /// Processes whose data (parent, start time, cwd, …) was read.
    pub process_reads: u64,
}

/// One row of a platform's listening-socket table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SocketRow {
    pub port: u16,
    /// Identifies the socket itself: the inode on Linux, the kernel socket
    /// handle on macOS, the owner PID on Windows. A service restarted on the
    /// same port between two ticks therefore changes the key set.
    pub id: u64,
    pub addr: IpAddr,
    /// Owners, when the table carries them (macOS, Windows). Linux fills them
    /// in [`SocketTable::resolve_owners`].
    pub owners: Vec<u32>,
}

/// What a tick compares: the socket, and the owners when the table carries
/// them (macOS, Windows), so a fork followed by the parent's exit, which
/// keeps the socket but changes its owners, is a change too.
type SocketKey = (u16, u64, IpAddr, Vec<u32>);

impl SocketRow {
    fn key(&self) -> SocketKey {
        let mut owners = self.owners.clone();
        owners.sort_unstable();
        (self.port, self.id, self.addr, owners)
    }
}

/// The platform's listening-socket table.
pub(crate) trait SocketTable: Send {
    /// Every tick: the listening TCP sockets, IPv4 and IPv6.
    fn read(&mut self) -> io::Result<Vec<SocketRow>>;
    /// Only when the key set changed: fill in `owners` where the table does
    /// not carry them. The default does nothing.
    fn resolve_owners(&mut self, _rows: &mut [SocketRow]) -> io::Result<()> {
        Ok(())
    }
    /// On a tick whose key set did not change: whether the owners found by
    /// the last resolve still exist as the same processes. Only a table
    /// that does not carry owners (Linux) needs this; the default is yes.
    fn owners_still_valid(&mut self) -> bool {
        true
    }
}

/// Reads process data (no CPU or RAM) for the given PIDs. A PID that is gone
/// or unreadable is left out.
pub(crate) trait ProcessReader: Send {
    fn read(&mut self, pids: &[u32]) -> Vec<ProcessInfo>;
}

/// The start time mark of a running process (see
/// [`ProcessInfo::start_time`]), or `None` if it is gone.
pub fn start_time_of(pid: u32) -> Option<u64> {
    let mut reader = process::SysProcesses::new().ok()?;
    reader.read(&[pid]).first().map(|p| p.start_time)
}

/// The listener and process source for the daemon tick.
pub struct Discovery {
    sockets: Box<dyn SocketTable>,
    procs: Box<dyn ProcessReader>,
    /// The key set of the last successful read; `None` before the first.
    key: Option<BTreeSet<SocketKey>>,
    listeners: Vec<Listener>,
    table: BTreeMap<u32, ProcessInfo>,
    last_error: Option<String>,
    stats: DiscoveryStats,
}

impl Discovery {
    /// Discovery on this platform's sources.
    pub fn new() -> io::Result<Discovery> {
        Ok(Discovery::with_sources(
            platform_table(),
            Box::new(process::SysProcesses::new()?),
        ))
    }

    pub(crate) fn with_sources(
        sockets: Box<dyn SocketTable>,
        procs: Box<dyn ProcessReader>,
    ) -> Discovery {
        Discovery {
            sockets,
            procs,
            key: None,
            listeners: Vec::new(),
            table: BTreeMap::new(),
            last_error: None,
            stats: DiscoveryStats::default(),
        }
    }

    /// One tick: the current listeners, sorted, and the processes that own
    /// them plus their parents. CPU and RAM in the table are zero.
    ///
    /// If the socket table cannot be read, the previous result is returned
    /// unchanged and [`Discovery::last_error`] says why: a failed read must
    /// not make every service look stopped.
    pub fn refresh(&mut self) -> (Vec<Listener>, ProcessTable) {
        self.stats.ticks += 1;
        match self.sockets.read() {
            Ok(rows) => {
                self.stats.table_reads += 1;
                self.last_error = None;
                self.update(rows);
            }
            Err(e) => self.last_error = Some(e.to_string()),
        }
        let table = self.table.values().cloned().collect();
        (self.listeners.clone(), table)
    }

    /// Compares the key set with the last one; on a change, resolves owners
    /// and reads the processes behind new sockets.
    fn update(&mut self, mut rows: Vec<SocketRow>) {
        // Keys as the table gave them, before owners are resolved.
        let row_keys: Vec<SocketKey> = rows.iter().map(SocketRow::key).collect();
        let key: BTreeSet<SocketKey> = row_keys.iter().cloned().collect();
        let old = match &self.key {
            // Same sockets, but an owner exited or its PID was reused (Linux):
            // every owner is read again, since cached parents may be stale.
            Some(old) if *old == key => {
                if self.sockets.owners_still_valid() {
                    return;
                }
                BTreeSet::new()
            }
            Some(old) => old.clone(),
            None => BTreeSet::new(),
        };

        self.stats.owner_resolves += 1;
        if let Err(e) = self.sockets.resolve_owners(&mut rows) {
            // Nothing is committed, so the next tick resolves again.
            self.last_error = Some(e.to_string());
            return;
        }

        let mut listeners: Vec<Listener> = rows
            .iter()
            .flat_map(|row| {
                let owners = if row.owners.is_empty() {
                    vec![UNKNOWN_OWNER]
                } else {
                    row.owners.clone()
                };
                owners.into_iter().map(|pid| Listener {
                    port: row.port,
                    pid,
                    addr: row.addr,
                })
            })
            .collect();
        listeners.sort();
        listeners.dedup();

        // Owners of new sockets are read again even when their PID is
        // cached: a new socket may come from a process that reused the PID.
        let mut fresh: BTreeSet<u32> = rows
            .iter()
            .zip(&row_keys)
            .filter(|(_, key)| !old.contains(*key))
            .flat_map(|(row, _)| row.owners.iter().copied())
            .collect();
        fresh.extend(
            listeners
                .iter()
                .map(|l| l.pid)
                .filter(|pid| !self.table.contains_key(pid)),
        );
        fresh.remove(&UNKNOWN_OWNER);
        let owners = self.read_processes(&fresh);
        let parents: BTreeSet<u32> = owners
            .iter()
            .filter_map(|p| p.ppid)
            .filter(|ppid| *ppid > 1 && !fresh.contains(ppid))
            .collect();
        let parents = self.read_processes(&parents);
        for proc in owners.into_iter().chain(parents) {
            self.table.insert(proc.pid, proc);
        }

        // Keep only the current owners and their parents.
        let owner_pids: BTreeSet<u32> = listeners.iter().map(|l| l.pid).collect();
        let keep: BTreeSet<u32> = owner_pids
            .iter()
            .copied()
            .chain(
                owner_pids
                    .iter()
                    .filter_map(|pid| self.table.get(pid).and_then(|p| p.ppid)),
            )
            .collect();
        self.table.retain(|pid, _| keep.contains(pid));

        self.listeners = listeners;
        self.key = Some(key);
    }

    fn read_processes(&mut self, pids: &BTreeSet<u32>) -> Vec<ProcessInfo> {
        if pids.is_empty() {
            return Vec::new();
        }
        let pids: Vec<u32> = pids.iter().copied().collect();
        self.stats.process_reads += pids.len() as u64;
        self.procs.read(&pids)
    }

    /// Why the last tick could not read the socket table or resolve owners.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn stats(&self) -> DiscoveryStats {
        self.stats
    }
}

#[cfg(target_os = "linux")]
fn platform_table() -> Box<dyn SocketTable> {
    Box::new(linux::ProcNetTcp::new())
}

#[cfg(target_os = "macos")]
fn platform_table() -> Box<dyn SocketTable> {
    Box::new(macos::FdSockets::new())
}

#[cfg(windows)]
fn platform_table() -> Box<dyn SocketTable> {
    Box::new(windows::TcpTable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::sync::{Arc, Mutex};

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    /// A socket table whose rows the test sets between ticks.
    #[derive(Clone)]
    struct FakeTable {
        rows: Arc<Mutex<io::Result<Vec<SocketRow>>>>,
        /// Owners filled in by `resolve_owners`, by socket id (Linux-like).
        owners: Arc<Mutex<BTreeMap<u64, Vec<u32>>>>,
        resolves: Arc<Mutex<u64>>,
        /// Errors `resolve_owners` returns, one per call, before succeeding.
        resolve_failures: Arc<Mutex<u32>>,
        /// What `owners_still_valid` answers (Linux-like owner check).
        owners_valid: Arc<Mutex<bool>>,
        owner_checks: Arc<Mutex<u64>>,
    }

    impl FakeTable {
        fn new() -> FakeTable {
            FakeTable {
                rows: Arc::new(Mutex::new(Ok(Vec::new()))),
                owners: Arc::default(),
                resolves: Arc::default(),
                resolve_failures: Arc::default(),
                owners_valid: Arc::new(Mutex::new(true)),
                owner_checks: Arc::default(),
            }
        }

        /// Like `set`, but the rows carry their owners, as on macOS and
        /// Windows.
        fn set_with_owners(&self, rows: &[(u16, u64, &[u32])]) {
            *self.rows.lock().unwrap() = Ok(rows
                .iter()
                .map(|&(port, id, owners)| SocketRow {
                    port,
                    id,
                    addr: LOOPBACK,
                    owners: owners.to_vec(),
                })
                .collect());
            self.owners.lock().unwrap().clear();
        }

        /// Sets the table to these (port, socket id, owner) sockets.
        fn set(&self, rows: &[(u16, u64, u32)]) {
            *self.rows.lock().unwrap() = Ok(rows
                .iter()
                .map(|&(port, id, _)| SocketRow {
                    port,
                    id,
                    addr: LOOPBACK,
                    owners: Vec::new(),
                })
                .collect());
            *self.owners.lock().unwrap() =
                rows.iter().map(|&(_, id, pid)| (id, vec![pid])).collect();
        }

        fn fail(&self) {
            *self.rows.lock().unwrap() = Err(io::Error::other("table unreadable"));
        }
    }

    impl SocketTable for FakeTable {
        fn read(&mut self) -> io::Result<Vec<SocketRow>> {
            match &*self.rows.lock().unwrap() {
                Ok(rows) => Ok(rows.clone()),
                Err(e) => Err(io::Error::other(e.to_string())),
            }
        }

        fn resolve_owners(&mut self, rows: &mut [SocketRow]) -> io::Result<()> {
            *self.resolves.lock().unwrap() += 1;
            let mut failures = self.resolve_failures.lock().unwrap();
            if *failures > 0 {
                *failures -= 1;
                return Err(io::Error::other("fd walk failed"));
            }
            let owners = self.owners.lock().unwrap();
            for row in rows.iter_mut().filter(|r| r.owners.is_empty()) {
                row.owners = owners.get(&row.id).cloned().unwrap_or_default();
            }
            Ok(())
        }

        fn owners_still_valid(&mut self) -> bool {
            *self.owner_checks.lock().unwrap() += 1;
            *self.owners_valid.lock().unwrap()
        }
    }

    /// Processes by PID; every PID asked for is recorded.
    #[derive(Clone, Default)]
    struct FakeProcs {
        known: Arc<Mutex<BTreeMap<u32, ProcessInfo>>>,
        asked: Arc<Mutex<Vec<u32>>>,
    }

    impl FakeProcs {
        fn add(&self, pid: u32, ppid: u32, start_time: u64) {
            self.known.lock().unwrap().insert(
                pid,
                ProcessInfo {
                    pid,
                    ppid: Some(ppid),
                    pgid: Some(pid),
                    start_time,
                    cwd: Some(PathBuf::from(format!("/srv/demo-{pid}"))),
                    name: format!("demo-{pid}"),
                    cpu: 0.0,
                    rss: 0,
                },
            );
        }

        fn take_asked(&self) -> Vec<u32> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort_unstable();
            asked
        }
    }

    impl ProcessReader for FakeProcs {
        fn read(&mut self, pids: &[u32]) -> Vec<ProcessInfo> {
            self.asked.lock().unwrap().extend_from_slice(pids);
            let known = self.known.lock().unwrap();
            pids.iter().filter_map(|p| known.get(p).cloned()).collect()
        }
    }

    fn setup() -> (Discovery, FakeTable, FakeProcs) {
        let table = FakeTable::new();
        let procs = FakeProcs::default();
        procs.add(500, 1, 100); // wrapper of 501
        procs.add(501, 500, 101);
        procs.add(600, 1, 200); // wrapper of 601
        procs.add(601, 600, 201);
        let d = Discovery::with_sources(Box::new(table.clone()), Box::new(procs.clone()));
        (d, table, procs)
    }

    fn pids(table: &ProcessTable) -> Vec<u32> {
        table.iter().map(|p| p.pid).collect()
    }

    #[test]
    fn steady_tick_reads_no_per_process_data() {
        let (mut d, table, procs) = setup();
        table.set(&[(7722, 11, 501)]);
        d.refresh();
        let after_first = d.stats();
        assert_eq!(after_first.owner_resolves, 1);
        assert!(after_first.process_reads > 0);
        procs.take_asked();

        for _ in 0..10 {
            let (listeners, _) = d.refresh();
            assert_eq!(listeners.len(), 1);
        }
        let s = d.stats();
        assert_eq!(s.ticks, 11);
        assert_eq!(s.table_reads, 11);
        assert_eq!(
            s.owner_resolves, after_first.owner_resolves,
            "no owner resolve"
        );
        assert_eq!(
            s.process_reads, after_first.process_reads,
            "no process reads"
        );
        assert!(procs.take_asked().is_empty(), "the reader was not called");
        assert_eq!(*table.resolves.lock().unwrap(), 1);
    }

    #[test]
    fn owner_resolve_only_on_key_change() {
        let (mut d, table, procs) = setup();

        table.set(&[(7722, 11, 501)]);
        let (listeners, procs_seen) = d.refresh();
        assert_eq!(
            listeners,
            vec![Listener {
                port: 7722,
                pid: 501,
                addr: LOOPBACK
            }]
        );
        assert_eq!(pids(&procs_seen), vec![500, 501], "owner and its parent");
        assert_eq!(procs.take_asked(), vec![500, 501]);
        assert_eq!(d.stats().owner_resolves, 1);

        // A second socket appears: only its owner and parent are read.
        table.set(&[(7722, 11, 501), (7723, 12, 601)]);
        let (listeners, procs_seen) = d.refresh();
        assert_eq!(listeners.len(), 2);
        assert_eq!(pids(&procs_seen), vec![500, 501, 600, 601]);
        assert_eq!(procs.take_asked(), vec![600, 601]);
        assert_eq!(d.stats().owner_resolves, 2);

        // No change: nothing is resolved or read.
        d.refresh();
        assert_eq!(d.stats().owner_resolves, 2);
        assert!(procs.take_asked().is_empty());

        // The service on 7723 restarts between two ticks: same port, new
        // socket, a new process under the same wrapper.
        procs.add(602, 600, 202);
        table.set(&[(7722, 11, 501), (7723, 13, 602)]);
        let (listeners, procs_seen) = d.refresh();
        assert_eq!(
            listeners[1],
            Listener {
                port: 7723,
                pid: 602,
                addr: LOOPBACK
            }
        );
        assert_eq!(d.stats().owner_resolves, 3);
        assert_eq!(procs.take_asked(), vec![600, 602]);
        assert_eq!(pids(&procs_seen), vec![500, 501, 600, 602], "601 dropped");

        // 7722 goes away: its owner and parent leave the table, nothing read.
        table.set(&[(7723, 13, 602)]);
        let (listeners, procs_seen) = d.refresh();
        assert_eq!(listeners.len(), 1);
        assert_eq!(pids(&procs_seen), vec![600, 602]);
        assert!(procs.take_asked().is_empty());
        assert_eq!(d.stats().owner_resolves, 4);
    }

    #[test]
    fn reused_pid_on_a_new_socket_is_read_again() {
        let (mut d, table, procs) = setup();
        table.set(&[(7722, 11, 501)]);
        d.refresh();
        // 501 exits and the PID is reused by a different process.
        procs.add(501, 500, 999);
        table.set(&[(7722, 14, 501)]);
        let (_, seen) = d.refresh();
        assert_eq!(seen.get(501).unwrap().start_time, 999);
    }

    #[test]
    fn listener_without_visible_owner_keeps_the_port() {
        let (mut d, table, procs) = setup();
        table.set(&[(7724, 21, UNKNOWN_OWNER)]);
        table.owners.lock().unwrap().clear();
        let (listeners, seen) = d.refresh();
        assert_eq!(
            listeners,
            vec![Listener {
                port: 7724,
                pid: UNKNOWN_OWNER,
                addr: LOOPBACK
            }]
        );
        assert!(seen.is_empty());
        assert!(procs.take_asked().is_empty(), "PID 0 is never read");
    }

    #[test]
    fn table_read_error_keeps_last_result_and_reports_it() {
        let (mut d, table, _procs) = setup();
        table.set(&[(7722, 11, 501)]);
        let first = d.refresh();
        table.fail();
        let second = d.refresh();
        assert_eq!(second, first);
        assert_eq!(d.last_error(), Some("table unreadable"));
        assert_eq!(d.stats().table_reads, 1);
        table.set(&[(7722, 11, 501)]);
        d.refresh();
        assert_eq!(d.last_error(), None);
        assert_eq!(d.stats().owner_resolves, 1, "same key set after the error");
    }

    #[test]
    fn listeners_are_sorted_and_shared_sockets_list_every_owner() {
        let (mut d, table, _procs) = setup();
        *table.rows.lock().unwrap() = Ok(vec![
            SocketRow {
                port: 7723,
                id: 2,
                addr: IpAddr::V6(Ipv6Addr::LOCALHOST),
                owners: vec![],
            },
            SocketRow {
                port: 7722,
                id: 1,
                addr: LOOPBACK,
                owners: vec![],
            },
        ]);
        *table.owners.lock().unwrap() = [(1, vec![601, 501]), (2, vec![501])].into();
        let (listeners, _) = d.refresh();
        assert_eq!(
            listeners,
            vec![
                Listener {
                    port: 7722,
                    pid: 501,
                    addr: LOOPBACK
                },
                Listener {
                    port: 7722,
                    pid: 601,
                    addr: LOOPBACK
                },
                Listener {
                    port: 7723,
                    pid: 501,
                    addr: IpAddr::V6(Ipv6Addr::LOCALHOST)
                },
            ]
        );
    }

    #[test]
    fn owner_change_without_new_socket_is_seen() {
        // A daemonizing server: the parent P (501) forks, the child C (502)
        // inherits the listening socket, P exits. Same socket, new owners.
        let (mut d, table, procs) = setup();
        procs.add(502, 501, 102);
        table.set_with_owners(&[(7725, 31, &[501])]);
        d.refresh();
        table.set_with_owners(&[(7725, 31, &[501, 502])]);
        let (listeners, _) = d.refresh();
        assert_eq!(
            listeners.iter().map(|l| l.pid).collect::<Vec<_>>(),
            vec![501, 502]
        );
        table.set_with_owners(&[(7725, 31, &[502])]);
        let (listeners, seen) = d.refresh();
        assert_eq!(
            listeners,
            vec![Listener {
                port: 7725,
                pid: 502,
                addr: LOOPBACK
            }],
            "the dead parent is not listed"
        );
        assert!(seen.get(502).is_some(), "the live child is read");
        assert_eq!(d.stats().owner_resolves, 3);
    }

    #[test]
    fn stale_owner_forces_a_resolve() {
        // Linux-like: the table has no owners; the owner check fails when an
        // owner has exited or its PID was reused.
        let (mut d, table, procs) = setup();
        procs.add(502, 501, 102);
        table.set(&[(7725, 31, 501)]);
        d.refresh();
        d.refresh();
        assert_eq!(d.stats().owner_resolves, 1);
        assert!(
            *table.owner_checks.lock().unwrap() >= 1,
            "steady ticks check owners"
        );

        // The child 502 already owned the socket next to 501 and is cached.
        table.owners.lock().unwrap().insert(31, vec![501, 502]);
        *table.owners_valid.lock().unwrap() = false;
        d.refresh();
        *table.owners_valid.lock().unwrap() = true;
        assert_eq!(d.stats().owner_resolves, 2);
        procs.take_asked();

        // 501 exits; 502 is re-parented to PID 1. Its cached parent is stale.
        procs.add(502, 1, 102);
        table.owners.lock().unwrap().insert(31, vec![502]);
        *table.owners_valid.lock().unwrap() = false;
        let (listeners, seen) = d.refresh();
        assert_eq!(
            procs.take_asked(),
            vec![502],
            "the remaining owner is read again"
        );
        assert!(seen.get(501).is_none(), "the dead parent left the table");
        assert_eq!(d.stats().owner_resolves, 3);
        assert_eq!(
            listeners,
            vec![Listener {
                port: 7725,
                pid: 502,
                addr: LOOPBACK
            }]
        );
        assert!(seen.get(502).is_some());
    }

    #[test]
    fn failed_resolve_is_retried_next_tick() {
        let (mut d, table, _procs) = setup();
        table.set(&[(7722, 11, 501)]);
        *table.resolve_failures.lock().unwrap() = 1;
        let (listeners, _) = d.refresh();
        assert_eq!(d.last_error(), Some("fd walk failed"));
        assert!(
            listeners.is_empty(),
            "nothing committed from a failed resolve"
        );
        let (listeners, _) = d.refresh();
        assert_eq!(d.last_error(), None);
        assert_eq!(
            listeners,
            vec![Listener {
                port: 7722,
                pid: 501,
                addr: LOOPBACK
            }]
        );
        assert_eq!(*table.resolves.lock().unwrap(), 2);
    }
}
