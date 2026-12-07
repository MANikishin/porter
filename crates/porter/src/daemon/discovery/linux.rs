//! Linux: `/proc/net/tcp` and `/proc/net/tcp6` every tick, keyed by socket
//! inode; owners by a walk over `/proc/<pid>/fd` only when the key set
//! changes (spec §14, "Listener discovery"). Sockets of other users'
//! processes keep [`super::UNKNOWN_OWNER`]: their descriptors are not
//! readable without root.
//!
//! The table carries no owners, so on a tick with an unchanged key set the
//! owners found by the last walk are checked by their start time in
//! `/proc/<pid>/stat`, one small read per owner: an owner that exited (a
//! forking server whose parent left) or whose PID was reused forces a new
//! walk.
//!
//! The parser is plain text and compiled on every OS so its tests run
//! everywhere; only Linux uses it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

use super::{SocketRow, SocketTable};

/// `TCP_LISTEN` in the `st` column.
const TCP_LISTEN: &str = "0A";

pub(crate) struct ProcNetTcp {
    /// `/proc`, or a made-up folder in tests.
    root: PathBuf,
    /// Owners from the last walk with their start time in clock ticks.
    owner_starts: Vec<(u32, Option<u64>)>,
}

impl ProcNetTcp {
    pub(crate) fn new() -> ProcNetTcp {
        ProcNetTcp::with_root(PathBuf::from("/proc"))
    }

    pub(crate) fn with_root(root: PathBuf) -> ProcNetTcp {
        ProcNetTcp {
            root,
            owner_starts: Vec::new(),
        }
    }

    fn start_time(&self, pid: u32) -> Option<u64> {
        let stat = fs::read_to_string(self.root.join(pid.to_string()).join("stat")).ok()?;
        stat_start_time(&stat)
    }
}

impl SocketTable for ProcNetTcp {
    fn read(&mut self) -> io::Result<Vec<SocketRow>> {
        let net = self.root.join("net");
        let mut rows = parse_table(&fs::read_to_string(net.join("tcp"))?);
        // A kernel without IPv6 has no tcp6 file; that is not an error.
        match fs::read_to_string(net.join("tcp6")) {
            Ok(text) => rows.extend(parse_table(&text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(rows)
    }

    fn resolve_owners(&mut self, rows: &mut [SocketRow]) -> io::Result<()> {
        let owners = owners_by_inode(&self.root, rows.iter().map(|r| r.id))?;
        for row in rows.iter_mut() {
            row.owners = owners.get(&row.id).cloned().unwrap_or_default();
        }
        let mut pids: Vec<u32> = rows.iter().flat_map(|r| r.owners.iter().copied()).collect();
        pids.sort_unstable();
        pids.dedup();
        self.owner_starts = pids.into_iter().map(|p| (p, self.start_time(p))).collect();
        Ok(())
    }

    fn owners_still_valid(&mut self) -> bool {
        self.owner_starts
            .iter()
            .all(|&(pid, start)| start.is_some() && self.start_time(pid) == start)
    }
}

/// Field 22 of `/proc/<pid>/stat`, the start time in clock ticks after boot.
/// The command name (field 2) may hold spaces and parentheses, so fields are
/// counted after its last `)`.
pub(crate) fn stat_start_time(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    // After the name come field 3 (state) and onward: field 22 is index 19.
    after_name.split_whitespace().nth(19)?.parse().ok()
}

/// The listening sockets of one `/proc/net/tcp{,6}` file. Malformed lines
/// are skipped.
pub(crate) fn parse_table(text: &str) -> Vec<SocketRow> {
    text.lines().skip(1).filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<SocketRow> {
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 10 || cols[3] != TCP_LISTEN {
        return None;
    }
    let (addr, port) = cols[1].split_once(':')?;
    Some(SocketRow {
        port: u16::from_str_radix(port, 16).ok()?,
        id: cols[9].parse().ok()?,
        addr: parse_addr(addr)?,
        owners: Vec::new(),
    })
}

/// The kernel prints each 32-bit word of the address as a host-order number
/// in hex, so the bytes of every word come back with `to_ne_bytes`.
fn parse_addr(hex: &str) -> Option<IpAddr> {
    let word = |i: usize| -> Option<[u8; 4]> {
        let text = hex.get(i * 8..i * 8 + 8)?;
        Some(u32::from_str_radix(text, 16).ok()?.to_ne_bytes())
    };
    match hex.len() {
        8 => Some(IpAddr::V4(Ipv4Addr::from(word(0)?))),
        32 => {
            let mut bytes = [0u8; 16];
            for i in 0..4 {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&word(i)?);
            }
            Some(IpAddr::V6(Ipv6Addr::from(bytes)))
        }
        _ => None,
    }
}

/// The inode of a `/proc/<pid>/fd/<n>` link target such as `socket:[123]`.
pub(crate) fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// Walks `<proc>/<pid>/fd` for every PID and returns the owners of the
/// wanted inodes. Processes this user cannot read, and processes that exit
/// during the walk, are skipped.
pub(crate) fn owners_by_inode(
    proc: &Path,
    wanted: impl Iterator<Item = u64>,
) -> io::Result<HashMap<u64, Vec<u32>>> {
    let wanted: HashSet<u64> = wanted.collect();
    let mut owners: HashMap<u64, Vec<u32>> = HashMap::new();
    if wanted.is_empty() {
        return Ok(owners);
    }
    for entry in fs::read_dir(proc)? {
        let Ok(entry) = entry else { continue };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = target.to_str().and_then(socket_inode) else {
                continue;
            };
            if wanted.contains(&inode) {
                let list = owners.entry(inode).or_default();
                if !list.contains(&pid) {
                    list.push(pid);
                }
            }
        }
    }
    Ok(owners)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made-up rows in the kernel's format: sl, local, remote, st, queues,
    // timer, retransmits, uid, timeout, inode, ….
    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1E2A 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31001 1 0000000000000000 100 0 0 10 0
   1: 00000000:1E2B 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31002 1 0000000000000000 100 0 0 10 0
   2: 0100007F:1E2A 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 31003 1 0000000000000000 20 4 30 10 -1
   3: garbage
";

    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:1E2C 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 32001 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000000000000:1E2D 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 32002 1 0000000000000000 100 0 0 10 0
";

    fn row(port: u16, id: u64, addr: IpAddr) -> SocketRow {
        SocketRow {
            port,
            id,
            addr,
            owners: Vec::new(),
        }
    }

    #[test]
    fn parses_ipv4_listeners_only() {
        assert_eq!(
            parse_table(TCP),
            vec![
                row(7722, 31001, IpAddr::V4(Ipv4Addr::LOCALHOST)),
                row(7723, 31002, IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
            ]
        );
    }

    #[test]
    fn parses_ipv6_listeners() {
        assert_eq!(
            parse_table(TCP6),
            vec![
                row(7724, 32001, IpAddr::V6(Ipv6Addr::LOCALHOST)),
                row(7725, 32002, IpAddr::V6(Ipv6Addr::UNSPECIFIED)),
            ]
        );
    }

    #[test]
    fn socket_inode_reads_only_socket_links() {
        assert_eq!(socket_inode("socket:[31001]"), Some(31001));
        assert_eq!(socket_inode("pipe:[31001]"), None);
        assert_eq!(socket_inode("/dev/null"), None);
        assert_eq!(socket_inode("socket:[]"), None);
    }

    #[test]
    fn stat_start_time_skips_a_command_with_spaces() {
        let stat = "4242 (demo (dev) srv) S 4000 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 777123 1000 50 18446744073709551615";
        assert_eq!(stat_start_time(stat), Some(777123));
        assert_eq!(stat_start_time("4242 (cut"), None);
        assert_eq!(stat_start_time("4242 (demo) S 1 2"), None);
    }

    #[cfg(unix)]
    #[test]
    fn owner_check_sees_exit_and_pid_reuse() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("porter-proc-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("net")).unwrap();
        fs::write(root.join("net/tcp"), TCP).unwrap();
        let stat = |start: u64| {
            format!("501 (demo) S 500 501 501 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {start} 0 0")
        };
        fs::create_dir_all(root.join("501/fd")).unwrap();
        symlink("socket:[31001]", root.join("501/fd/3")).unwrap();
        fs::write(root.join("501/stat"), stat(777)).unwrap();

        let mut t = ProcNetTcp::with_root(root.clone());
        let mut rows = t.read().unwrap();
        t.resolve_owners(&mut rows).unwrap();
        assert_eq!(rows[0].owners, vec![501]);
        assert!(t.owners_still_valid(), "unchanged");

        fs::write(root.join("501/stat"), stat(888)).unwrap();
        let reused = t.owners_still_valid();
        fs::write(root.join("501/stat"), stat(777)).unwrap();
        assert!(t.owners_still_valid());
        fs::remove_dir_all(root.join("501")).unwrap();
        let exited = t.owners_still_valid();
        fs::remove_dir_all(&root).unwrap();
        assert!(!reused, "a reused PID has another start time");
        assert!(!exited, "an exited owner is noticed");
    }

    #[cfg(unix)]
    #[test]
    fn owners_found_by_walking_fd_links() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("porter-proc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (pid, links) in [
            ("501", &["socket:[31001]", "pipe:[9]"][..]),
            ("502", &["socket:[31001]"][..]),
            ("601", &["socket:[31002]", "socket:[99999]"][..]),
        ] {
            let fd = root.join(pid).join("fd");
            fs::create_dir_all(&fd).unwrap();
            for (n, target) in links.iter().enumerate() {
                symlink(target, fd.join(n.to_string())).unwrap();
            }
        }
        // Not a process folder, and a process without a readable fd folder.
        fs::create_dir_all(root.join("net")).unwrap();
        fs::create_dir_all(root.join("700")).unwrap();

        let mut owners = owners_by_inode(&root, [31001, 31002, 31003].into_iter()).unwrap();
        for list in owners.values_mut() {
            list.sort_unstable();
        }
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(owners.get(&31001), Some(&vec![501, 502]));
        assert_eq!(owners.get(&31002), Some(&vec![601]));
        assert_eq!(owners.get(&31003), None);
        assert_eq!(owners.get(&99999), None, "only wanted inodes");
    }
}
