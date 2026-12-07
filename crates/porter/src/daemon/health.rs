//! HTTP health checks of registry services with `health: { http: <path> }`
//! (v0.1 poller): a service whose port listens is checked at once, then at
//! most every 15 s; a service whose port does not listen is not checked.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// How often a listening service is checked again.
pub const HEALTH_EVERY_MS: u64 = 15_000;
/// How long one check may take.
pub const HEALTH_TIMEOUT: Duration = Duration::from_millis(1500);

/// A service with a health path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub key: String,
    pub port: u16,
    pub path: String,
}

type Fetch = Box<dyn Fn(u16, &str) -> bool + Send>;

/// The checks' state across ticks.
pub struct Health {
    fetch: Fetch,
    /// When each listening service was last checked, in ms.
    at: BTreeMap<String, u64>,
    unhealthy: BTreeSet<String>,
}

impl Health {
    /// Checks over HTTP: `GET http://127.0.0.1:<port><path>`, healthy below
    /// status 400, redirects not followed.
    pub fn http() -> Health {
        Health::with_fetch(http_get)
    }

    /// Checks through `fetch(port, path)`, for tests.
    pub fn with_fetch(fetch: impl Fn(u16, &str) -> bool + Send + 'static) -> Health {
        Health {
            fetch: Box::new(fetch),
            at: BTreeMap::new(),
            unhealthy: BTreeSet::new(),
        }
    }

    /// Checks what is due at `now_ms`; returns the keys whose last check
    /// failed.
    pub fn check(
        &mut self,
        now_ms: u64,
        services: &[Checked],
        listening: &dyn Fn(u16) -> bool,
    ) -> &BTreeSet<String> {
        let mut unhealthy = BTreeSet::new();
        let mut checked_now = BTreeMap::new();
        for s in services {
            // Only listening ports: a stopped service would count as failing,
            // and once started it would wait 15 s for its first check.
            if !listening(s.port) {
                continue;
            }
            match self.at.get(&s.key) {
                Some(&at) if now_ms.saturating_sub(at) < HEALTH_EVERY_MS => {
                    checked_now.insert(s.key.clone(), at);
                    if self.unhealthy.contains(&s.key) {
                        unhealthy.insert(s.key.clone());
                    }
                }
                _ => {
                    checked_now.insert(s.key.clone(), now_ms);
                    if !(self.fetch)(s.port, &s.path) {
                        unhealthy.insert(s.key.clone());
                    }
                }
            }
        }
        self.at = checked_now;
        self.unhealthy = unhealthy;
        &self.unhealthy
    }
}

/// One HTTP GET on loopback; healthy below status 400.
fn http_get(port: u16, path: &str) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, HEALTH_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(HEALTH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEALTH_TIMEOUT));
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut head = [0u8; 32];
    let Ok(n) = stream.read(&mut head) else {
        return false;
    };
    // "HTTP/1.1 200 OK": the three digits after the first space.
    String::from_utf8_lossy(&head[..n])
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .is_some_and(|code| code < 400)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn api(port: u16) -> Checked {
        Checked {
            key: "demo/api".into(),
            port,
            path: "/health".into(),
        }
    }

    /// Every (port, path) a fake fetch was called with.
    type Calls = Arc<Mutex<Vec<(u16, String)>>>;

    /// A fetch that answers `answer` and records every call.
    fn fake(answer: bool) -> (Health, Calls) {
        let calls: Calls = Arc::default();
        let c = calls.clone();
        let health = Health::with_fetch(move |port, path| {
            c.lock().unwrap().push((port, path.to_string()));
            answer
        });
        (health, calls)
    }

    #[test]
    fn checked_at_most_every_15_s() {
        let (mut h, calls) = fake(false);
        let listening = |_| true;
        assert!(h.check(0, &[api(41001)], &listening).contains("demo/api"));
        h.check(1_000, &[api(41001)], &listening);
        h.check(14_999, &[api(41001)], &listening);
        assert_eq!(calls.lock().unwrap().len(), 1, "not again within 15 s");
        assert!(
            h.check(14_999, &[api(41001)], &listening)
                .contains("demo/api"),
            "still unhealthy"
        );
        h.check(15_000, &[api(41001)], &listening);
        assert_eq!(calls.lock().unwrap().len(), 2, "again after 15 s");
        assert_eq!(calls.lock().unwrap()[0], (41001, "/health".to_string()));
    }

    #[test]
    fn a_stopped_service_is_not_checked() {
        let (mut h, calls) = fake(false);
        assert!(h.check(0, &[api(41001)], &|_| false).is_empty());
        assert!(calls.lock().unwrap().is_empty(), "its port does not listen");
    }

    #[test]
    fn a_port_that_just_opened_is_checked_in_the_same_tick() {
        let (mut h, calls) = fake(true);
        h.check(0, &[api(41001)], &|_| true);
        h.check(2_000, &[api(41001)], &|_| false); // stopped: forgotten
        h.check(4_000, &[api(41001)], &|_| true); // open again
        assert_eq!(
            calls.lock().unwrap().len(),
            2,
            "checked at once, not 15 s later"
        );
    }

    #[test]
    fn the_http_check_reads_the_status_code() {
        use std::net::TcpListener;
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let answers = [
            "HTTP/1.1 204 No Content\r\n\r\n",
            "HTTP/1.1 302 Found\r\n\r\n",
            "HTTP/1.1 503 Busy\r\n\r\n",
        ];
        let t = std::thread::spawn(move || {
            for answer in answers {
                let (mut s, _) = server.accept().unwrap();
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                s.write_all(answer.as_bytes()).unwrap();
            }
        });
        assert!(http_get(port, "/health"), "204");
        assert!(
            http_get(port, "/health"),
            "a redirect is not followed and counts as up"
        );
        assert!(!http_get(port, "/health"), "503");
        t.join().unwrap();
    }
}
