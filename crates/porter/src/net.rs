//! Whether a local TCP port is taken, by connecting to it (spec §7.3).
//!
//! Both loopbacks are tried: Vite on macOS listens on `::1` only, and a
//! check of `127.0.0.1` alone would call such a port free (v0.1). This is
//! the probe `book` and `start` trust; discovery alone is never enough, as
//! on macOS it does not see other users' listeners (spec §14).

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long one connect may take on loopback.
pub const CONNECT_TIMEOUT: Duration = Duration::from_millis(400);

/// Whether something accepts connections on `port` at `127.0.0.1` or `::1`.
///
/// Both connects run at the same time and the answer comes within
/// [`CONNECT_TIMEOUT`] overall: on Windows a connect to a loopback port
/// nobody listens on is retried for about a second instead of being
/// refused at once, so each connect runs into its limit, and one after the
/// other they would cost twice that. A yes from either ends the wait.
pub fn is_listening(port: u16) -> bool {
    let (answer, answers) = mpsc::channel();
    for ip in [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ] {
        let sender = answer.clone();
        let spawned = std::thread::Builder::new()
            .name("porter-probe".into())
            .spawn(move || {
                let open =
                    TcpStream::connect_timeout(&SocketAddr::new(ip, port), CONNECT_TIMEOUT).is_ok();
                let _ = sender.send(open);
            });
        if spawned.is_err() {
            // No thread: probe here instead, one after the other.
            let open =
                TcpStream::connect_timeout(&SocketAddr::new(ip, port), CONNECT_TIMEOUT).is_ok();
            let _ = answer.send(open);
        }
    }
    drop(answer);
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        match answers.recv_timeout(left) {
            Ok(true) => return true,
            Ok(false) => {}
            // Out of time, or both threads gone: nobody answered.
            Err(_) => return false,
        }
    }
    false
}

/// Ports asked in one batch of [`listening_among`]: two sockets each, well
/// under the 256 open files a macOS process gets by default.
pub const BATCH_PORTS: usize = 32;

/// Which of `ports` accept connections on `127.0.0.1` or `::1`: the answer
/// of [`is_listening`] for many ports at once. The macOS tick asks it about
/// every registry port with no visible owner (plan T8).
///
/// On unix the connects of a batch are started non-blocking from the
/// calling thread and waited for with one `poll`, so no thread is spawned
/// and a batch takes at most [`CONNECT_TIMEOUT`]; a thread per connect cost
/// about half of the idle daemon's CPU on macOS (plan T14). A connect
/// counts as an answer under the same rule as `TcpStream::connect_timeout`
/// (no hang-up or error event), and at least as strictly (the socket's
/// pending error must be none too). Elsewhere it asks [`is_listening`]
/// port by port.
pub fn listening_among(ports: &[u16]) -> BTreeSet<u16> {
    #[cfg(unix)]
    {
        ports.chunks(BATCH_PORTS).flat_map(batch::probe).collect()
    }
    #[cfg(not(unix))]
    {
        ports.iter().copied().filter(|p| is_listening(*p)).collect()
    }
}

#[cfg(unix)]
mod batch {
    use super::{sockaddr, CONNECT_TIMEOUT};
    use std::collections::BTreeSet;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    enum Started {
        Answered,
        Refused,
        Pending(OwnedFd),
    }

    /// Starts a non-blocking connect to `addr`.
    fn start(addr: SocketAddr) -> Started {
        let domain = match addr {
            SocketAddr::V4(_) => libc::AF_INET,
            SocketAddr::V6(_) => libc::AF_INET6,
        };
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let kind = libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let kind = libc::SOCK_STREAM;
        // SAFETY: a fresh descriptor, owned at once; the address is valid
        // for the length given.
        unsafe {
            let fd = libc::socket(domain, kind, 0);
            if fd < 0 {
                // No socket (out of files, no IPv6 on this machine): ask with
                // std's blocking connect instead, which most likely fails
                // the same way; it costs at most one timeout.
                return blocking(addr);
            }
            let owned = OwnedFd::from_raw_fd(fd);
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            {
                // As std does on macOS: not inherited by a service started
                // meanwhile, and the connect does not block. A socket that
                // cannot be made non-blocking is dropped for the blocking
                // path, so the tick never waits on a plain connect.
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1
                    || flags == -1
                    || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == -1
                {
                    drop(owned);
                    return blocking(addr);
                }
            }
            let (storage, len) = sockaddr(addr);
            if libc::connect(fd, std::ptr::from_ref(&storage).cast(), len) == 0 {
                return Started::Answered;
            }
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EINPROGRESS) => Started::Pending(owned),
                _ => Started::Refused,
            }
        }
    }

    /// The answer of std's blocking connect, bounded by [`CONNECT_TIMEOUT`].
    fn blocking(addr: SocketAddr) -> Started {
        if TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).is_ok() {
            Started::Answered
        } else {
            Started::Refused
        }
    }

    /// `true` when the socket's pending error is none.
    fn no_error(fd: &OwnedFd) -> bool {
        let mut err: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: an int-sized option read into an int.
        let r = unsafe {
            libc::getsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                std::ptr::from_mut(&mut err).cast(),
                &mut len,
            )
        };
        r == 0 && err == 0
    }

    pub(super) fn probe(ports: &[u16]) -> BTreeSet<u16> {
        let targets: Vec<(u16, SocketAddr)> = ports
            .iter()
            .flat_map(|&port| {
                [
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                    IpAddr::V6(Ipv6Addr::LOCALHOST),
                ]
                .map(|ip| (port, SocketAddr::new(ip, port)))
            })
            .collect();
        probe_addrs(&targets, CONNECT_TIMEOUT)
    }

    /// The keys of `targets` whose address accepted a connect within
    /// `timeout`.
    pub(super) fn probe_addrs(targets: &[(u16, SocketAddr)], timeout: Duration) -> BTreeSet<u16> {
        let mut open = BTreeSet::new();
        let mut pending: Vec<(OwnedFd, u16)> = Vec::new();
        for &(port, addr) in targets {
            if open.contains(&port) {
                continue;
            }
            match start(addr) {
                Started::Answered => {
                    open.insert(port);
                }
                Started::Refused => {}
                Started::Pending(fd) => pending.push((fd, port)),
            }
        }
        let deadline = Instant::now() + timeout;
        while !pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut fds: Vec<libc::pollfd> = pending
                .iter()
                .map(|(fd, _)| libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                })
                .collect();
            let ms = left.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
            // SAFETY: `fds` is a valid array of its length.
            let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
            if n < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if n == 0 {
                break;
            }
            let mut waiting = Vec::with_capacity(pending.len());
            for (pfd, (fd, port)) in fds.iter().zip(pending.drain(..)) {
                if pfd.revents == 0 {
                    waiting.push((fd, port));
                } else if pfd.revents & (libc::POLLHUP | libc::POLLERR) == 0 && no_error(&fd) {
                    // What `connect_timeout` takes for a success: no hang-up
                    // or error event, and no pending socket error.
                    open.insert(port);
                }
            }
            waiting.retain(|(_, port)| !open.contains(port));
            pending = waiting;
        }
        open
    }
}

/// `addr` as a C socket address and its length.
#[cfg(unix)]
fn sockaddr(addr: SocketAddr) -> (libc::sockaddr_storage, libc::socklen_t) {
    // SAFETY: an all-zero sockaddr_storage is valid, and it is large and
    // aligned enough for either address family.
    unsafe {
        let mut storage: libc::sockaddr_storage = std::mem::zeroed();
        let len = match addr {
            SocketAddr::V4(a) => {
                let sin = &mut *std::ptr::from_mut(&mut storage).cast::<libc::sockaddr_in>();
                sin.sin_family = libc::AF_INET as libc::sa_family_t;
                sin.sin_port = a.port().to_be();
                sin.sin_addr = libc::in_addr {
                    s_addr: u32::from_ne_bytes(a.ip().octets()),
                };
                std::mem::size_of::<libc::sockaddr_in>()
            }
            SocketAddr::V6(a) => {
                let sin6 = &mut *std::ptr::from_mut(&mut storage).cast::<libc::sockaddr_in6>();
                sin6.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sin6.sin6_port = a.port().to_be();
                sin6.sin6_addr = libc::in6_addr {
                    s6_addr: a.ip().octets(),
                };
                std::mem::size_of::<libc::sockaddr_in6>()
            }
        };
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            // BSD socket addresses carry their own length.
            let sa = &mut *std::ptr::from_mut(&mut storage).cast::<libc::sockaddr>();
            sa.sa_len = len as u8;
        }
        (storage, len as libc::socklen_t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Mutex, MutexGuard};

    /// The tests here bind the same test ports and run in parallel threads.
    fn ports() -> MutexGuard<'static, ()> {
        static PORTS: Mutex<()> = Mutex::new(());
        PORTS.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn listening_among_sees_each_loopback_and_skips_closed_ports() {
        let _ports = ports();
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 7722)).unwrap();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 7723)).unwrap();
        let got = listening_among(&[7722, 7723, 7725]);
        assert_eq!(got, BTreeSet::from([7722, 7723]), "127.0.0.1 and ::1 only");
        drop((v4, v6));
        assert!(listening_among(&[7722, 7723, 7725]).is_empty(), "closed");
        assert!(listening_among(&[]).is_empty(), "nothing asked");
    }

    /// More ports than one batch of sockets: every batch is asked, and the
    /// answer stays fast because a closed loopback port refuses at once.
    /// The closed port is 7725 asked again and again: only the test ports,
    /// which the port lock keeps closed, and a repeat is asked like any
    /// other port. Unix only: elsewhere `listening_among` asks port by port,
    /// and a refused loopback connect on Windows takes about 400 ms.
    #[cfg(unix)]
    #[test]
    fn listening_among_asks_every_batch() {
        let _ports = ports();
        let open = TcpListener::bind((Ipv4Addr::LOCALHOST, 7724)).unwrap();
        let mut asked = vec![7725; 3 * BATCH_PORTS];
        asked.push(7724);
        let started = Instant::now();
        let got = listening_among(&asked);
        assert!(got.contains(&7724), "the last batch is asked too: {got:?}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "took {:?}",
            started.elapsed()
        );
        drop(open);
    }

    /// A connect that never gets an answer costs one timeout for the whole
    /// batch, and the open port next to it is still seen. A silent target
    /// depends on the machine: a full accept queue on loopback drops the
    /// SYN on Linux (macOS resets it), and 192.0.2.1 (reserved for
    /// documentation) is silent unless a local proxy answers for it. With
    /// neither, the test says SKIPPED; when it runs it says RAN and which.
    #[cfg(unix)]
    #[test]
    fn listening_among_bounds_a_target_that_never_answers() {
        let _ports = ports();
        let open = TcpListener::bind((Ipv4Addr::LOCALHOST, 7722)).unwrap();
        let silent = |addr: &SocketAddr| {
            matches!(
                TcpStream::connect_timeout(addr, Duration::from_millis(100)),
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut
            )
        };
        let full = full_listener(7724);
        let candidates = [
            (
                "a full accept queue on 127.0.0.1:7724",
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7724),
            ),
            (
                "192.0.2.1:7724",
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 7724),
            ),
        ];
        let Some((name, target)) = candidates
            .into_iter()
            .filter(|(name, _)| full.is_some() || !name.starts_with("a full"))
            .find(|(_, addr)| silent(addr))
        else {
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED listening_among_bounds_a_target_that_never_answers: no silent target on this machine"
            );
            return;
        };
        let limit = Duration::from_millis(300);
        let loopback = |port| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let started = Instant::now();
        let got = batch::probe_addrs(
            &[
                (7722, loopback(7722)),
                (7724, target),
                (7725, loopback(7725)),
            ],
            limit,
        );
        let took = started.elapsed();
        assert_eq!(got, BTreeSet::from([7722]));
        assert!(
            took >= limit - Duration::from_millis(20),
            "waited: {took:?}"
        );
        assert!(
            took < limit + Duration::from_millis(200),
            "bounded: {took:?}"
        );
        let _ = writeln!(
            std::io::stderr(),
            "RAN listening_among_bounds_a_target_that_never_answers: silent target {name}, {took:?}"
        );
        drop((open, full));
    }

    /// A listener on 127.0.0.1 with a backlog of 0 that never accepts, its
    /// queue filled with connections kept open. `None` when the OS
    /// completes every connect anyway.
    #[cfg(unix)]
    fn full_listener(port: u16) -> Option<(std::os::fd::OwnedFd, Vec<TcpStream>)> {
        use std::os::fd::{FromRawFd, OwnedFd};
        // SAFETY: plain socket calls on a fresh descriptor we own.
        let fd = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert!(fd >= 0);
            let owned = OwnedFd::from_raw_fd(fd);
            let (addr, len) = sockaddr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
            assert_eq!(
                libc::bind(fd, std::ptr::from_ref(&addr).cast(), len),
                0,
                "bind {port}"
            );
            assert_eq!(libc::listen(fd, 0), 0);
            owned
        };
        let target = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        let mut queued = Vec::new();
        for _ in 0..300 {
            match TcpStream::connect_timeout(&target, Duration::from_millis(300)) {
                Ok(s) => queued.push(s),
                Err(_) => return Some((fd, queued)),
            }
        }
        None
    }

    #[test]
    fn is_listening_sees_ipv4_and_ipv6_only_listeners() {
        let _ports = ports();
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 7722)).unwrap();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 7723)).unwrap();
        assert!(is_listening(7722), "127.0.0.1");
        assert!(is_listening(7723), "::1 only");
        drop((v4, v6));
        assert!(!is_listening(7722) && !is_listening(7723), "closed");
        assert!(!is_listening(7725), "nothing there");
    }

    /// Windows retries a connect to a loopback port nobody listens on for
    /// about a second, so each probe runs into its limit; the two run at
    /// the same time, and one free-port answer costs one limit, not two.
    #[test]
    fn free_port_answers_within_500_ms() {
        let _ports = ports();
        let started = std::time::Instant::now();
        assert!(!is_listening(7725));
        let took = started.elapsed();
        assert!(took < Duration::from_millis(500), "took {took:?}");
    }
}
