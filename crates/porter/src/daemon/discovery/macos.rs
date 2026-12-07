//! macOS: every tick, the descriptor list of every process this user can
//! read (`proc_pidinfo(PROC_PIDLISTFDS)`); socket details
//! (`proc_pidfdinfo(PROC_PIDFDSOCKETINFO)`) only for socket descriptors not
//! seen on the previous tick (spec §14, "Listener discovery": 0.18 % of one
//! core against 0.34 % for asking every descriptor every tick).
//!
//! The owners come with the walk. A descriptor number can be closed and
//! reused for another socket by the same process between two ticks (POSIX
//! hands out the lowest free number), so cached answers are not trusted
//! forever: descriptors cached as listening are asked again every tick
//! (there are few), and the ones cached as "not a listener" are asked again
//! every [`super::FULL_RECHECK_TICKS`] ticks. A listener that reuses the
//! number of a non-listening socket therefore shows up within that many
//! ticks.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use libc::{c_int, c_void, proc_fdinfo};

use super::{SocketRow, SocketTable, FULL_RECHECK_TICKS};

const PROC_PIDFDSOCKETINFO: c_int = 3;

/// Layout of `struct socket_fdinfo` in `<sys/proc_info.h>`, measured with
/// `offsetof` against the macOS SDK. `PROC_PIDFDSOCKETINFO` returns exactly
/// this many bytes, so a short answer is not parsed.
mod layout {
    pub const SIZE: usize = 792;
    /// `psi.soi_so`: the kernel's socket handle, the socket's identity.
    pub const SOCKET: usize = 160;
    /// `psi.soi_kind`.
    pub const KIND: usize = 256;
    /// `psi.soi_proto.pri_tcp.tcpsi_ini.insi_lport`: the port in network
    /// order, stored in an `int`.
    pub const LOCAL_PORT: usize = 268;
    /// `insi_vflag`: `INI_IPV4` or `INI_IPV6`.
    pub const IP_VERSION: usize = 288;
    /// `insi_laddr` as `in6_addr`; the IPv4 address sits at `+12`.
    pub const LOCAL_ADDR: usize = 312;
    /// `psi.soi_proto.pri_tcp.tcpsi_state`.
    pub const TCP_STATE: usize = 344;

    pub const SOCKINFO_TCP: i32 = 2;
    pub const TSI_S_LISTEN: i32 = 1;
    pub const INI_IPV4: u8 = 0x1;
    pub const INI_IPV6: u8 = 0x2;
}

/// A listening socket as read from one descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Listening {
    port: u16,
    socket: u64,
    addr: IpAddr,
}

pub(crate) struct FdSockets {
    /// (pid, fd) → the listening socket behind it, or `None` for any other
    /// socket. Pruned to the descriptors seen on the last tick.
    known: HashMap<(i32, i32), Option<Listening>>,
    /// Reads so far, to schedule the full re-check.
    reads: u64,
    pids: Vec<i32>,
    fds: Vec<proc_fdinfo>,
    info: Vec<u8>,
}

impl FdSockets {
    pub(crate) fn new() -> FdSockets {
        FdSockets {
            known: HashMap::new(),
            reads: 0,
            pids: vec![0; 4096],
            fds: vec![
                proc_fdinfo {
                    proc_fd: 0,
                    proc_fdtype: 0
                };
                256
            ],
            info: vec![0; layout::SIZE],
        }
    }

    fn list_pids(&mut self) -> io::Result<&[i32]> {
        loop {
            let bytes = c_int::try_from(self.pids.len() * size_of::<i32>()).unwrap_or(c_int::MAX);
            // SAFETY: the buffer holds `bytes` bytes of i32.
            let n =
                unsafe { libc::proc_listallpids(self.pids.as_mut_ptr().cast::<c_void>(), bytes) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            let n = n as usize;
            if n < self.pids.len() {
                return Ok(&self.pids[..n]);
            }
            let grown = self.pids.len() * 2;
            self.pids.resize(grown, 0);
        }
    }

    /// The socket descriptors of `pid`, or nothing if it cannot be read.
    fn socket_fds(&mut self, pid: i32) -> Vec<i32> {
        loop {
            let bytes =
                c_int::try_from(self.fds.len() * size_of::<proc_fdinfo>()).unwrap_or(c_int::MAX);
            // SAFETY: the buffer holds `bytes` bytes of proc_fdinfo.
            let got = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDLISTFDS,
                    0,
                    self.fds.as_mut_ptr().cast::<c_void>(),
                    bytes,
                )
            };
            if got <= 0 {
                return Vec::new();
            }
            if got >= bytes {
                let grown = self.fds.len() * 2;
                self.fds.resize(
                    grown,
                    proc_fdinfo {
                        proc_fd: 0,
                        proc_fdtype: 0,
                    },
                );
                continue;
            }
            let count = got as usize / size_of::<proc_fdinfo>();
            return self.fds[..count]
                .iter()
                .filter(|f| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
                .map(|f| f.proc_fd)
                .collect();
        }
    }

    fn socket_info(&mut self, pid: i32, fd: i32) -> Option<Listening> {
        // SAFETY: the buffer holds layout::SIZE bytes.
        let got = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                PROC_PIDFDSOCKETINFO,
                self.info.as_mut_ptr().cast::<c_void>(),
                layout::SIZE as c_int,
            )
        };
        if got as usize != layout::SIZE {
            return None;
        }
        parse_socket_fdinfo(&self.info)
    }
}

impl SocketTable for FdSockets {
    fn read(&mut self) -> io::Result<Vec<SocketRow>> {
        let pids = self.list_pids()?.to_vec();
        self.reads += 1;
        let full_recheck = self.reads.is_multiple_of(FULL_RECHECK_TICKS);
        let mut seen: HashMap<(i32, i32), Option<Listening>> =
            HashMap::with_capacity(self.known.len());
        for pid in pids {
            for fd in self.socket_fds(pid) {
                let listening = match self.known.get(&(pid, fd)) {
                    Some(None) if !full_recheck => None,
                    _ => self.socket_info(pid, fd),
                };
                seen.insert((pid, fd), listening);
            }
        }
        self.known = seen;

        // One row per socket; a socket shared by several processes lists
        // each of them once.
        let mut rows: BTreeMap<(u16, u64, IpAddr), Vec<u32>> = BTreeMap::new();
        for ((pid, _), listening) in &self.known {
            let Some(l) = listening else { continue };
            let owners = rows.entry((l.port, l.socket, l.addr)).or_default();
            let pid = *pid as u32;
            if !owners.contains(&pid) {
                owners.push(pid);
            }
        }
        Ok(rows
            .into_iter()
            .map(|((port, id, addr), mut owners)| {
                owners.sort_unstable();
                SocketRow {
                    port,
                    id,
                    addr,
                    owners,
                }
            })
            .collect())
    }
}

/// A listening TCP socket from a `socket_fdinfo` buffer, or `None` for any
/// other socket.
fn parse_socket_fdinfo(buf: &[u8]) -> Option<Listening> {
    let bytes = |at: usize, n: usize| buf.get(at..at + n);
    let i32_at = |at: usize| Some(i32::from_ne_bytes(bytes(at, 4)?.try_into().ok()?));
    if buf.len() < layout::SIZE
        || i32_at(layout::KIND)? != layout::SOCKINFO_TCP
        || i32_at(layout::TCP_STATE)? != layout::TSI_S_LISTEN
    {
        return None;
    }
    let raw_port = u16::from_ne_bytes(bytes(layout::LOCAL_PORT, 2)?.try_into().ok()?);
    let socket = u64::from_ne_bytes(bytes(layout::SOCKET, 8)?.try_into().ok()?);
    let addr = match *buf.get(layout::IP_VERSION)? {
        v if v & layout::INI_IPV6 != 0 => {
            let a: [u8; 16] = bytes(layout::LOCAL_ADDR, 16)?.try_into().ok()?;
            IpAddr::V6(Ipv6Addr::from(a))
        }
        v if v & layout::INI_IPV4 != 0 => {
            let a: [u8; 4] = bytes(layout::LOCAL_ADDR + 12, 4)?.try_into().ok()?;
            IpAddr::V4(Ipv4Addr::from(a))
        }
        _ => return None,
    };
    Some(Listening {
        port: u16::from_be(raw_port),
        socket,
        addr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up `socket_fdinfo` as the kernel fills it.
    fn buffer(kind: i32, state: i32, port: u16, v6: Option<[u8; 16]>, v4: [u8; 4]) -> Vec<u8> {
        let mut b = vec![0u8; layout::SIZE];
        b[layout::SOCKET..layout::SOCKET + 8].copy_from_slice(&0xfeed_beef_u64.to_ne_bytes());
        b[layout::KIND..layout::KIND + 4].copy_from_slice(&kind.to_ne_bytes());
        b[layout::TCP_STATE..layout::TCP_STATE + 4].copy_from_slice(&state.to_ne_bytes());
        let lport = i32::from(port.to_be());
        b[layout::LOCAL_PORT..layout::LOCAL_PORT + 4].copy_from_slice(&lport.to_ne_bytes());
        match v6 {
            Some(a) => {
                b[layout::IP_VERSION] = layout::INI_IPV6;
                b[layout::LOCAL_ADDR..layout::LOCAL_ADDR + 16].copy_from_slice(&a);
            }
            None => {
                b[layout::IP_VERSION] = layout::INI_IPV4;
                b[layout::LOCAL_ADDR + 12..layout::LOCAL_ADDR + 16].copy_from_slice(&v4);
            }
        }
        b
    }

    #[test]
    fn parses_listening_ipv4_socket() {
        let b = buffer(
            layout::SOCKINFO_TCP,
            layout::TSI_S_LISTEN,
            7722,
            None,
            [127, 0, 0, 1],
        );
        assert_eq!(
            parse_socket_fdinfo(&b),
            Some(Listening {
                port: 7722,
                socket: 0xfeed_beef,
                addr: IpAddr::V4(Ipv4Addr::LOCALHOST)
            })
        );
    }

    #[test]
    fn parses_listening_ipv6_socket() {
        let b = buffer(
            layout::SOCKINFO_TCP,
            layout::TSI_S_LISTEN,
            7723,
            Some(Ipv6Addr::LOCALHOST.octets()),
            [0; 4],
        );
        assert_eq!(
            parse_socket_fdinfo(&b).unwrap().addr,
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        );
    }

    #[test]
    fn ignores_connected_and_non_tcp_sockets() {
        let established = 4;
        assert_eq!(
            parse_socket_fdinfo(&buffer(
                layout::SOCKINFO_TCP,
                established,
                7722,
                None,
                [0; 4]
            )),
            None
        );
        let unix_socket = 3;
        assert_eq!(
            parse_socket_fdinfo(&buffer(
                unix_socket,
                layout::TSI_S_LISTEN,
                7722,
                None,
                [0; 4]
            )),
            None
        );
        assert_eq!(parse_socket_fdinfo(&[0u8; 100]), None, "short buffer");
    }
}
