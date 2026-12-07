//! A tiny fake of the Docker Engine API for tests that must not depend on a
//! real Docker: it answers `/_ping`, `/version`, `/containers/json`, streams
//! `/events` (honouring the `event` filter, as the real engine does) and
//! `/containers/<name>/logs` in the multiplexed stdout/stderr framing, with
//! `tail`, `since` and `timestamps` honoured and lines a container prints
//! between two log requests (POR-35).
//! Like a real engine it rejects a versioned path above its highest API
//! version with 400 "client version … is too new".
//! It listens on a Unix socket (macOS, Linux) or a named pipe (Windows), the
//! same transports Porter uses for the real engine.
//!
//! All values it serves are made up.

#![allow(dead_code)]

#[cfg(unix)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

/// One frame of a multiplexed log: (1 = stdout, 2 = stderr, bytes, the
/// engine's timestamp of the line in nanoseconds since 1970).
type LogFrame = (u8, Vec<u8>, i128);

/// The made-up time of the first backlog line: 2026-01-01T00:00:00Z. Lines
/// set by [`FakeEngine::set_logs`] follow it 1 µs apart, so a short backlog
/// fits in one second, as a busy container's last lines do: a `since` of
/// whole seconds then sends part of the backlog again.
pub const LOG_EPOCH_NS: i128 = 1_767_225_600_000_000_000;

/// Shared state of one fake engine.
#[derive(Clone)]
pub struct FakeEngine {
    containers: Arc<Mutex<serde_json::Value>>,
    events: broadcast::Sender<String>,
    lists: Arc<AtomicUsize>,
    max_api: Arc<Mutex<(u32, u32)>>,
    frozen: Arc<tokio::sync::watch::Sender<bool>>,
    logs: Arc<Mutex<std::collections::HashMap<String, Vec<LogFrame>>>>,
    chatty: Arc<Mutex<std::collections::HashSet<String>>>,
    gaps: Arc<Mutex<std::collections::HashMap<String, Vec<LogFrame>>>>,
    slow_tails: Arc<Mutex<std::collections::HashMap<String, std::time::Duration>>>,
    log_queries: Arc<Mutex<Vec<String>>>,
    paths: Arc<Mutex<Vec<String>>>,
}

impl FakeEngine {
    pub fn new(containers: serde_json::Value) -> FakeEngine {
        let (events, _) = broadcast::channel(64);
        FakeEngine {
            containers: Arc::new(Mutex::new(containers)),
            events,
            lists: Arc::new(AtomicUsize::new(0)),
            max_api: Arc::new(Mutex::new((1, 53))),
            frozen: Arc::new(tokio::sync::watch::channel(false).0),
            logs: Arc::new(Mutex::new(std::collections::HashMap::new())),
            chatty: Arc::default(),
            gaps: Arc::default(),
            slow_tails: Arc::default(),
            log_queries: Arc::default(),
            paths: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The highest API version this engine speaks, like Docker 27 (`1.47`).
    pub fn with_max_api(self, major: u32, minor: u32) -> FakeEngine {
        *self.max_api.lock().unwrap() = (major, minor);
        self
    }

    /// While frozen, every request except an open `/events` stream hangs
    /// without an answer, and no events are sent: an engine that went silent
    /// without closing its connections.
    pub fn freeze(&self, frozen: bool) {
        self.frozen.send_replace(frozen);
    }

    /// What `/containers/<name>/logs` streams before it ends: frames of
    /// (1 = stdout, 2 = stderr, bytes).
    /// Line `i` is stamped [`LOG_EPOCH_NS`] + `i` µs.
    pub fn set_logs(&self, name: &str, frames: Vec<(u8, &[u8])>) {
        self.logs.lock().unwrap().insert(
            name.to_string(),
            frames
                .into_iter()
                .enumerate()
                .map(|(i, (s, b))| (s, b.to_vec(), LOG_EPOCH_NS + i as i128 * 1000))
                .collect(),
        );
    }

    /// Like [`FakeEngine::set_logs`], with each line's timestamp given
    /// (nanoseconds since 1970).
    pub fn set_logs_at(&self, name: &str, frames: Vec<(u8, &[u8], i128)>) {
        self.logs.lock().unwrap().insert(
            name.to_string(),
            frames
                .into_iter()
                .map(|(s, b, t)| (s, b.to_vec(), t))
                .collect(),
        );
    }

    /// Lines the container prints right after the next log request that
    /// does not follow has sent its lines: between a tail and the follow
    /// that comes after it. They join the backlog, so a later request can send them.
    pub fn print_after_tail(&self, name: &str, frames: Vec<(u8, &[u8], i128)>) {
        self.gaps.lock().unwrap().insert(
            name.to_string(),
            frames
                .into_iter()
                .map(|(s, b, t)| (s, b.to_vec(), t))
                .collect(),
        );
    }

    /// A log request that does not follow sends one line per `delay`: an
    /// engine slow enough that a tail outlives its deadline.
    pub fn set_slow_tail(&self, name: &str, delay: std::time::Duration) {
        self.slow_tails
            .lock()
            .unwrap()
            .insert(name.to_string(), delay);
    }

    /// A container that never stops printing: a followed log of it (with
    /// `follow=true`) sends a new stdout line every 2 ms after its backlog
    /// and never ends, like a busy service.
    pub fn set_chatty(&self, name: &str) {
        self.chatty.lock().unwrap().insert(name.to_string());
    }

    /// The query string of every `/containers/<name>/logs` request.
    pub fn log_queries(&self) -> Vec<String> {
        self.log_queries.lock().unwrap().clone()
    }

    /// Replaces what `/containers/json` returns.
    pub fn set_containers(&self, containers: serde_json::Value) {
        *self.containers.lock().unwrap() = containers;
    }

    /// Sends one event to every open `/events` stream.
    pub fn emit(&self, event: serde_json::Value) {
        let _ = self.events.send(event.to_string());
    }

    /// Every request path as it arrived, before the version prefix is split off.
    pub fn requested_paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }

    /// How many times `/containers/json` was requested.
    pub fn list_requests(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    /// Number of open `/events` streams.
    pub fn event_subscribers(&self) -> usize {
        self.events.receiver_count()
    }
}

/// A made-up container in the JSON shape of `GET /containers/json`.
pub fn container_json(id: &str, name: &str, port: u16) -> serde_json::Value {
    serde_json::json!({
        "Id": id,
        "Names": [format!("/{name}")],
        "Image": "example/web:1",
        "Ports": [
            { "IP": "127.0.0.1", "PrivatePort": 8080, "PublicPort": port, "Type": "tcp" },
            { "IP": "::1", "PrivatePort": 8080, "PublicPort": port, "Type": "tcp" }
        ],
        "Labels": {},
        "State": "running"
    })
}

/// Where a fake engine listens, as a `DOCKER_HOST` value plus what to clean up.
pub struct FakeAddress {
    pub host: String,
    #[cfg(unix)]
    pub socket: PathBuf,
}

#[cfg(unix)]
impl Drop for FakeAddress {
    fn drop(&mut self) {
        if let Some(dir) = self.socket.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// A unique address for a fake engine that is not listening yet.
pub fn fresh_address(tag: &str) -> FakeAddress {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let id = format!("pt-{}-{}-{n}", std::process::id(), tag);
    #[cfg(unix)]
    {
        // Short: macOS limits a Unix socket path to about 104 bytes.
        let dir = std::env::temp_dir().join(&id);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("d.sock");
        FakeAddress {
            host: format!("unix://{}", socket.display()),
            socket,
        }
    }
    #[cfg(windows)]
    {
        FakeAddress {
            host: format!("npipe:////./pipe/porter-test-{id}"),
        }
    }
}

/// A running fake engine. `stop()` (or dropping it) closes the listener and
/// every open connection, as if Docker had quit.
pub struct FakeServer {
    tasks: Arc<Mutex<Vec<AbortHandle>>>,
    #[cfg(unix)]
    socket: PathBuf,
}

impl FakeServer {
    pub fn stop(&self) {
        for t in self.tasks.lock().unwrap().drain(..) {
            t.abort();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket);
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts serving `engine` at `address`.
pub fn serve(engine: FakeEngine, address: &FakeAddress) -> FakeServer {
    let tasks: Arc<Mutex<Vec<AbortHandle>>> = Arc::new(Mutex::new(Vec::new()));
    let track = tasks.clone();
    #[cfg(unix)]
    let accept = {
        let _ = std::fs::remove_file(&address.socket);
        let listener = tokio::net::UnixListener::bind(&address.socket).unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let task = tokio::spawn(handle(engine.clone(), stream));
                track.lock().unwrap().push(task.abort_handle());
            }
        })
    };
    #[cfg(windows)]
    let accept = {
        use tokio::net::windows::named_pipe::ServerOptions;
        let name = address
            .host
            .trim_start_matches("npipe://")
            .replace('/', "\\");
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        tokio::spawn(async move {
            loop {
                if server.connect().await.is_err() {
                    return;
                }
                let connected = server;
                server = ServerOptions::new().create(&name).unwrap();
                let task = tokio::spawn(handle(engine.clone(), connected));
                track.lock().unwrap().push(task.abort_handle());
            }
        })
    };
    tasks.lock().unwrap().push(accept.abort_handle());
    FakeServer {
        tasks,
        #[cfg(unix)]
        socket: address.socket.clone(),
    }
}

/// Serves keep-alive HTTP/1.1 requests on one connection.
async fn handle<S: AsyncRead + AsyncWrite + Unpin>(engine: FakeEngine, mut stream: S) {
    let mut buf = Vec::new();
    loop {
        let head_end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i;
            }
            let mut chunk = [0u8; 4096];
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let body_len = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < head_end + 4 + body_len {
            let mut chunk = [0u8; 4096];
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        buf.drain(..head_end + 4 + body_len);

        let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
        let (raw_path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
        engine.paths.lock().unwrap().push(raw_path.to_string());
        let (version, path) = split_version(raw_path);

        let wait_thawed = |engine: &FakeEngine| {
            let mut rx = engine.frozen.subscribe();
            async move {
                while *rx.borrow_and_update() {
                    if rx.changed().await.is_err() {
                        return;
                    }
                }
            }
        };
        if path != "/events" {
            wait_thawed(&engine).await;
        }

        let max = *engine.max_api.lock().unwrap();
        if let Some(v) = version {
            if v > max {
                let body = format!(
                    r#"{{"message":"client version {}.{} is too new. Maximum supported API version is {}.{}"}}"#,
                    v.0, v.1, max.0, max.1
                );
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                if stream.write_all(resp.as_bytes()).await.is_err() {
                    return;
                }
                continue;
            }
        }
        let api = format!("{}.{}", max.0, max.1);

        if path == "/_ping" {
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nApi-Version: {api}\r\nContent-Length: 2\r\n\r\nOK"
            );
            if stream.write_all(resp.as_bytes()).await.is_err() {
                return;
            }
        } else if path == "/version" {
            let body = serde_json::json!({
                "Version": "0.0.0-fake", "ApiVersion": api, "MinAPIVersion": "1.24", "Os": "linux", "Arch": "amd64"
            })
            .to_string();
            respond(&mut stream, "application/json", &body).await;
        } else if path == "/containers/json" {
            engine.lists.fetch_add(1, Ordering::SeqCst);
            let body = engine.containers.lock().unwrap().to_string();
            respond(&mut stream, "application/json", &body).await;
        } else if path == "/events" {
            let wanted = event_filter(query);
            let mut events = engine.events.subscribe();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n";
            if stream.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            let _ = stream.flush().await;
            while let Ok(line) = events.recv().await {
                if *engine.frozen.borrow() {
                    continue;
                }
                let action = serde_json::from_str::<serde_json::Value>(&line)
                    .ok()
                    .and_then(|v| v.get("Action").and_then(|a| a.as_str()).map(str::to_string))
                    .unwrap_or_default();
                if let Some(wanted) = &wanted {
                    if !wanted.contains(&action) {
                        continue;
                    }
                }
                let data = format!("{line}\n");
                let chunk = format!("{:x}\r\n{data}\r\n", data.len());
                if stream.write_all(chunk.as_bytes()).await.is_err() {
                    return;
                }
                let _ = stream.flush().await;
            }
            return;
        } else if let Some(name) = path
            .strip_prefix("/containers/")
            .and_then(|r| r.strip_suffix("/logs"))
        {
            engine.log_queries.lock().unwrap().push(query.to_string());
            let frames = engine.logs.lock().unwrap().get(name).cloned();
            let Some(mut frames) = frames else {
                not_found(&mut stream, name).await;
                return;
            };
            // `tail=N` sends the last N frames of the backlog (one line per
            // frame here); `all` or no `tail`, all of them. `since=S` (whole
            // seconds; 0 = not set) keeps the lines stamped at S or later, as
            // the engine does; `timestamps=true` puts the stamp, in Docker's
            // fixed nine-digit RFC 3339 form, and a space before each line.
            let param = |key: &str| {
                query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
                    .map(str::to_string)
            };
            if let Some(n) = param("tail").and_then(|t| t.parse::<usize>().ok()) {
                frames = frames.split_off(frames.len().saturating_sub(n));
            }
            let since = param("since")
                .and_then(|s| s.parse::<i128>().ok())
                .unwrap_or(0);
            if since > 0 {
                frames.retain(|f| f.2 >= since * 1_000_000_000);
            }
            let stamped = param("timestamps").as_deref() == Some("true");
            let follow = param("follow").as_deref() == Some("true");
            let chatty = follow && engine.chatty.lock().unwrap().contains(name);
            let slow = (!follow)
                .then(|| engine.slow_tails.lock().unwrap().get(name).copied())
                .flatten();
            let last_ns = engine
                .logs
                .lock()
                .unwrap()
                .get(name)
                .and_then(|all| all.last().map(|f| f.2))
                .unwrap_or(LOG_EPOCH_NS);
            let long_backlog = frames.len() > 100;
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.docker.multiplexed-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
            if stream.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            for (fd, bytes, at) in frames {
                let bytes = if stamped { stamp(at, &bytes) } else { bytes };
                let mut frame = vec![fd, 0, 0, 0];
                frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                frame.extend_from_slice(&bytes);
                let mut chunk = format!("{:x}\r\n", frame.len()).into_bytes();
                chunk.extend_from_slice(&frame);
                chunk.extend_from_slice(b"\r\n");
                if stream.write_all(&chunk).await.is_err() {
                    return;
                }
                let _ = stream.flush().await;
                if let Some(delay) = slow {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                // Short backlogs come frame by frame, as from a slow engine;
                // long ones as fast as the socket takes them.
                if !chatty && long_backlog {
                    continue;
                }
                if !chatty {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            }
            let mut k = 0u64;
            if chatty {
                loop {
                    let line = format!("chatter {k}\n").into_bytes();
                    k += 1;
                    // Stamped after every backlog line, 1 ms apart.
                    let at = last_ns + k as i128 * 1_000_000;
                    let bytes = if stamped { stamp(at, &line) } else { line };
                    let mut frame = vec![1, 0, 0, 0];
                    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                    frame.extend_from_slice(&bytes);
                    let mut chunk = format!("{:x}\r\n", frame.len()).into_bytes();
                    chunk.extend_from_slice(&frame);
                    chunk.extend_from_slice(b"\r\n");
                    if stream.write_all(&chunk).await.is_err() || stream.flush().await.is_err() {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                }
            }
            // The tail has sent its lines; the container goes on printing.
            // The lines join the backlog before the tail's end is sent, so
            // the request after the tail always finds them.
            if !follow {
                let gap = engine.gaps.lock().unwrap().remove(name);
                if let Some(gap) = gap {
                    if let Some(all) = engine.logs.lock().unwrap().get_mut(name) {
                        all.extend(gap);
                    }
                }
            }
            let _ = stream.write_all(b"0\r\n\r\n").await;
            let _ = stream.flush().await;
            return;
        } else {
            not_found(&mut stream, path).await;
        }
    }
}

/// `bytes` with Docker's timestamp prefix: `2026-01-01T00:00:00.000001000Z `.
fn stamp(at_ns: i128, bytes: &[u8]) -> Vec<u8> {
    let t = jiff::Timestamp::from_nanosecond(at_ns).expect("a made-up time in range");
    let mut out = format!(
        "{}.{:09}Z ",
        t.strftime("%Y-%m-%dT%H:%M:%S"),
        at_ns.rem_euclid(1_000_000_000)
    )
    .into_bytes();
    out.extend_from_slice(bytes);
    out
}

async fn not_found<S: AsyncWrite + Unpin>(stream: &mut S, what: &str) {
    let body = format!(r#"{{"message":"No such container: {what}"}}"#);
    let resp = format!(
        "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

/// The `event` values of the `filters` query parameter, if any.
fn event_filter(query: &str) -> Option<Vec<String>> {
    let raw = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("filters="))?;
    let json: serde_json::Value = serde_json::from_str(&percent_decode(raw)).ok()?;
    json.get("event")?.as_array().map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => out.push(b),
                    Err(_) => out.extend_from_slice(&bytes[i..i + 3]),
                }
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `/v1.47/containers/json` → (Some((1, 47)), "/containers/json").
fn split_version(path: &str) -> (Option<(u32, u32)>, &str) {
    if let Some(rest) = path.strip_prefix("/v") {
        if let Some(i) = rest.find('/') {
            if let Some((a, b)) = rest[..i].split_once('.') {
                if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
                    return (Some((a, b)), &rest[i..]);
                }
            }
        }
    }
    (None, path)
}

async fn respond<S: AsyncWrite + Unpin>(stream: &mut S, content_type: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
