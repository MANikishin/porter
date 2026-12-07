//! The daemon's HTTP API and the panel (spec §7.8, §8): v0.1's routes,
//! request shapes and response fields, and every v0.1 guard.
//!
//! - Only `127.0.0.1`; the `Host` must be `127.0.0.1:<port>` or
//!   `localhost:<port>` (DNS rebinding), and an `Origin`, when sent, one of
//!   the two (any browser tab can reach 127.0.0.1).
//! - A preflight is refused, and so is every method but GET and POST.
//! - `Sec-Fetch-Site: cross-site` or `same-site` on `/api/*` is refused: a
//!   no-cors GET from another site carries no `Origin`.
//! - A POST needs `X-Porter: 1` and has no body: commands are named by a
//!   service key, never sent as text (spec §7.8, "commands are never
//!   accepted from the browser").
//! - Every response forbids framing.
//! - A failing handler answers 500 and the server goes on; a malformed path
//!   answers 400.
//!
//! The snapshot reaches event streams through a [`Hub`]: it keeps only the
//! latest picture, so a slow client never holds up the tick.

use std::convert::Infallible;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HeaderValue, CONTENT_LENGTH, HOST, ORIGIN, TRANSFER_ENCODING};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch};

use super::embed::Assets;
use super::logs::lines_param;
use crate::strings::api as msg;

/// How often an idle event stream gets a comment line (v0.1: 15 s).
pub const PING_EVERY: Duration = Duration::from_secs(15);

/// A foreign stop target as the request names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForeignTarget {
    Pid(u32),
    Container(String),
}

/// Lines a log follower sends to one event stream; dropped when the stream
/// is full, never blocking the follower.
pub type LogLines = tokio::sync::mpsc::Sender<Vec<String>>;

/// What the API asks the daemon. The answers to actions are v0.1's result
/// objects (`{ "ok": true }`, `{ "ok": false, "error": … }`). The calls run
/// on a blocking thread and may take seconds (a stop waits up to 5 s).
pub trait Backend: Send + Sync + 'static {
    fn start(&self, key: &str) -> Value;
    fn stop(&self, key: &str) -> Value;
    fn stop_foreign(&self, target: ForeignTarget) -> Value;
    /// The last `n` lines of a registry service's log; nothing for any
    /// other key.
    fn log_tail(&self, key: &str, n: usize) -> Vec<String>;
    /// Starts following a registry service's log into `lines`; the returned
    /// guard stops it when dropped. `None` for any other key.
    fn follow_log(&self, key: &str, lines: LogLines) -> Option<Box<dyn Send>>;
    /// The last `n` lines of a log, then follows it from where they ended:
    /// what an event stream opens. A backend whose follow can miss lines
    /// printed between two separate calls (Docker, POR-35) joins them here.
    fn open_log(
        &self,
        key: &str,
        n: usize,
        lines: LogLines,
    ) -> (Vec<String>, Option<Box<dyn Send>>) {
        (self.log_tail(key, n), self.follow_log(key, lines))
    }
    /// A registry edit through the T3 writer (`POST /api/edit/<op>`), with
    /// parameters already checked against the operation's own list.
    fn edit(&self, op: &str, params: &[(String, String)]) -> Value;
}

/// The latest snapshot for every event stream, and how many streams are
/// open (the UI is connected while one is).
pub struct Hub {
    /// The last snapshot that changed something: what the streams send.
    latest: watch::Sender<Option<Arc<str>>>,
    /// The newest snapshot, changed or not: what `GET /api/snapshot` gives,
    /// so its `at` moves on every tick (v0.1).
    newest: Mutex<Option<Arc<str>>>,
    signature: Mutex<String>,
    clients: Arc<AtomicUsize>,
}

impl Hub {
    pub fn new() -> Hub {
        Hub {
            latest: watch::channel(None).0,
            newest: Mutex::new(None),
            signature: Mutex::new(String::new()),
            clients: Arc::default(),
        }
    }

    /// Keeps `json` as the newest snapshot, and sends it to the event
    /// streams when `signature` (the snapshot without its time) differs from
    /// the last one sent; returns whether it did. Never blocks.
    pub fn publish(&self, json: String, signature: String) -> bool {
        let json: Arc<str> = Arc::from(json);
        let mut last = self.signature.lock().unwrap_or_else(|e| e.into_inner());
        *self.newest.lock().unwrap_or_else(|e| e.into_inner()) = Some(json.clone());
        if *last == signature && self.latest.borrow().is_some() {
            return false;
        }
        *last = signature;
        self.latest.send_replace(Some(json));
        true
    }

    /// The newest snapshot.
    pub fn current(&self) -> Option<Arc<str>> {
        self.newest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Open event streams.
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::SeqCst)
    }
}

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

/// How the server runs.
pub struct Options {
    /// The port the daemon listens on: `Host` and `Origin` must name it.
    pub port: u16,
    pub ping_every: Duration,
}

/// A running server; dropping it stops accepting and ends every open event
/// stream.
pub struct Server {
    _stop: oneshot::Sender<()>,
    _shutdown: watch::Sender<bool>,
}

/// Lines of a log event: the follower's, or the tail sent first.
const TAIL_FOR_STREAM: usize = 500;
/// Log batches one event stream may have waiting; more are dropped.
const LOG_BACKLOG: usize = 256;
/// Events one stream may have waiting for a slow client.
const EVENT_BACKLOG: usize = 64;

struct Context {
    backend: Arc<dyn Backend>,
    hub: Arc<Hub>,
    assets: Assets,
    ping_every: Duration,
    hosts: [String; 2],
    origins: [String; 2],
    shutdown: watch::Receiver<bool>,
}

type Body = BoxBody<Bytes, Infallible>;

/// Serves the API and the panel on `listener` (already bound to
/// 127.0.0.1) from the current tokio runtime.
pub fn serve(
    listener: TcpListener,
    backend: Arc<dyn Backend>,
    hub: Arc<Hub>,
    assets: Assets,
    options: Options,
) -> std::io::Result<Server> {
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let port = options.port;
    let (stop, mut stopped) = oneshot::channel::<()>();
    let (shutdown_tx, shutdown) = watch::channel(false);
    let ctx = Arc::new(Context {
        backend,
        hub,
        assets,
        ping_every: options.ping_every,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        origins: [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ],
        shutdown,
    });
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                accepted = listener.accept() => {
                    let stream = match accepted {
                        Ok((stream, _)) => stream,
                        Err(_) => {
                            // Out of descriptors, for one: wait instead of spinning.
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                    };
                    let ctx = ctx.clone();
                    tokio::spawn(async move {
                        let service = service_fn(move |req| {
                            let ctx = ctx.clone();
                            async move { Ok::<_, Infallible>(handle(&ctx, req).await) }
                        });
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), service)
                            .await;
                    });
                }
            }
        }
    });
    Ok(Server {
        _stop: stop,
        _shutdown: shutdown_tx,
    })
}

async fn handle(ctx: &Arc<Context>, req: Request<Incoming>) -> Response<Body> {
    let mut response = route(ctx, req).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("x-frame-options", "DENY"),
        ("content-security-policy", "frame-ancestors 'none'"),
        ("x-content-type-options", "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

async fn route(ctx: &Arc<Context>, req: Request<Incoming>) -> Response<Body> {
    let header = |name| {
        req.headers()
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    if !header(HOST.as_str()).is_some_and(|h| ctx.hosts.iter().any(|ok| ok == h)) {
        return error(StatusCode::FORBIDDEN, "host");
    }
    if header(ORIGIN.as_str()).is_some_and(|o| !ctx.origins.iter().any(|ok| ok == o)) {
        return error(StatusCode::FORBIDDEN, "origin");
    }
    if req.method() == Method::OPTIONS {
        return error(StatusCode::FORBIDDEN, "preflight");
    }
    if req.method() != Method::GET && req.method() != Method::POST {
        let mut r = error(StatusCode::METHOD_NOT_ALLOWED, msg::METHOD_NOT_ALLOWED);
        r.headers_mut()
            .insert("allow", HeaderValue::from_static("GET, POST"));
        return r;
    }
    let path = req.uri().path().to_string();
    let query = Query::parse(req.uri().query().unwrap_or(""));
    let api = path == "/api" || path.starts_with("/api/");
    if api && matches!(header("sec-fetch-site"), Some("cross-site" | "same-site")) {
        return error(StatusCode::FORBIDDEN, "sec-fetch-site");
    }

    if req.method() == Method::POST {
        if header("x-porter") != Some("1") {
            return error(StatusCode::FORBIDDEN, "x-porter");
        }
        let length = header(CONTENT_LENGTH.as_str()).and_then(|l| l.trim().parse::<u64>().ok());
        if length.is_some_and(|l| l > 0) || req.headers().contains_key(TRANSFER_ENCODING) {
            // The body is not read: the connection closes after the answer.
            let mut r = error(StatusCode::BAD_REQUEST, msg::NO_BODY);
            r.headers_mut()
                .insert("connection", HeaderValue::from_static("close"));
            return r;
        }
        return match path.as_str() {
            "/api/start" | "/api/stop" => {
                let Some(key) = query.get("key").filter(|k| !k.is_empty()) else {
                    return error(StatusCode::BAD_REQUEST, msg::NEED_KEY);
                };
                let start = path == "/api/start";
                call(
                    ctx,
                    move |b| if start { b.start(&key) } else { b.stop(&key) },
                )
                .await
            }
            "/api/stop-foreign" => stop_foreign(ctx, &query).await,
            p if p.starts_with("/api/edit/") => edit(ctx, &p["/api/edit/".len()..], query).await,
            _ => error(StatusCode::NOT_FOUND, msg::NO_ACTION),
        };
    }

    match path.as_str() {
        "/api/snapshot" => {
            let body = ctx
                .hub
                .current()
                .map_or_else(|| "null".to_string(), |s| s.to_string());
            json_text(StatusCode::OK, body)
        }
        "/api/logs" => {
            let Some(key) = query.get("key").filter(|k| !k.is_empty()) else {
                return error(StatusCode::BAD_REQUEST, msg::NEED_KEY);
            };
            let n = lines_param(query.get("n").as_deref());
            call(ctx, move |b| json!({ "lines": b.log_tail(&key, n) })).await
        }
        "/api/events" => {
            let log = query.get("log");
            if log.as_deref() == Some("") {
                return error(StatusCode::BAD_REQUEST, msg::NEED_KEY);
            }
            events(ctx.clone(), log)
        }
        _ if api => error(StatusCode::NOT_FOUND, msg::NO_ROUTE),
        _ => panel(ctx, &path),
    }
}

/// `POST /api/stop-foreign`: exactly one target, so the permission checked
/// and the process stopped cannot differ (v0.1).
async fn stop_foreign(ctx: &Arc<Context>, query: &Query) -> Response<Body> {
    let target = match (query.get("pid"), query.get("container")) {
        (Some(pid), None) => match parse_pid(&pid) {
            Some(pid) => ForeignTarget::Pid(pid),
            None => return error(StatusCode::BAD_REQUEST, msg::BAD_PID),
        },
        (None, Some(container)) if !container.is_empty() => ForeignTarget::Container(container),
        (None, Some(_)) => return error(StatusCode::BAD_REQUEST, msg::EMPTY_CONTAINER),
        _ => return error(StatusCode::BAD_REQUEST, msg::ONE_TARGET),
    };
    call(ctx, move |b| b.stop_foreign(target)).await
}

/// The registry edits the panel makes: the operation, its required
/// parameters, then its optional ones. Nothing else reaches the writer: a
/// command, folder or environment is never set over HTTP (spec §7.8).
const EDITS: &[(&str, &[&str], &[&str])] = &[
    ("service", &["key"], &["title", "port"]),
    ("delete-service", &["key"], &[]),
    ("delete-project", &["project"], &[]),
    ("activity", &["project", "id", "title"], &[]),
    ("release", &["project", "activity"], &[]),
];

/// `POST /api/edit/<op>`: parameters checked against the operation's list
/// before the backend sees them.
async fn edit(ctx: &Arc<Context>, op: &str, query: Query) -> Response<Body> {
    let Some(&(op, required, optional)) = EDITS.iter().find(|(name, ..)| *name == op) else {
        return error(StatusCode::NOT_FOUND, msg::NO_ACTION);
    };
    let known = |name: &str| required.contains(&name) || optional.contains(&name);
    if query.0.iter().any(|(name, _)| !known(name)) {
        return error(StatusCode::BAD_REQUEST, msg::EDIT_ONLY);
    }
    for (i, (name, _)) in query.0.iter().enumerate() {
        if query.0[..i].iter().any(|(n, _)| n == name) {
            return error(StatusCode::BAD_REQUEST, msg::ONE_VALUE);
        }
    }
    for name in required {
        if query.get(name).is_none_or(|v| v.is_empty()) {
            return error(StatusCode::BAD_REQUEST, &msg::need_param(name));
        }
    }
    if !optional.is_empty() && !optional.iter().any(|name| query.get(name).is_some()) {
        return error(StatusCode::BAD_REQUEST, msg::NOTHING_TO_CHANGE);
    }
    if let Some(port) = query.get("port") {
        if port.parse::<u16>().ok().filter(|p| *p > 0).is_none() {
            return error(StatusCode::BAD_REQUEST, msg::BAD_PORT);
        }
    }
    let params = query.0;
    call(ctx, move |b| b.edit(op, &params)).await
}

/// A PID above 1, in plain decimal digits: no sign, point or `0x` (v0.1);
/// PID 1 is init or launchd.
fn parse_pid(raw: &str) -> Option<u32> {
    if raw.is_empty() || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u32>().ok().filter(|pid| *pid > 1)
}

/// Runs a backend call on a blocking thread; a panic is a 500, and the
/// server goes on.
async fn call(
    ctx: &Arc<Context>,
    f: impl FnOnce(&dyn Backend) -> Value + Send + 'static,
) -> Response<Body> {
    let backend = ctx.backend.clone();
    match tokio::task::spawn_blocking(move || f(backend.as_ref())).await {
        Ok(value) => json_text(StatusCode::OK, value.to_string()),
        Err(e) => {
            super::log::line(&crate::strings::daemon::api_failed(&e.to_string()));
            error(StatusCode::INTERNAL_SERVER_ERROR, msg::INTERNAL)
        }
    }
}

/// The panel's files; an unknown path gets the index.
fn panel(ctx: &Context, path: &str) -> Response<Body> {
    let Some(decoded) = decode_path(path) else {
        return error(StatusCode::BAD_REQUEST, msg::BAD_PATH);
    };
    match ctx.assets.lookup(&decoded) {
        Some(asset) => {
            let mut r = Response::new(full(asset.bytes.into_owned()));
            r.headers_mut()
                .insert("content-type", HeaderValue::from_static(asset.content_type));
            r
        }
        None if ctx.assets.is_empty() => error(StatusCode::NOT_FOUND, msg::NO_PANEL),
        None => error(StatusCode::NOT_FOUND, msg::NO_FILE),
    }
}

/// `GET /api/events`: the snapshot now and on every change, the log of
/// `log` (its last lines, then new ones), and a comment line every
/// `ping_every`. The stream is counted as a connected UI while it is open.
fn events(ctx: Arc<Context>, log: Option<String>) -> Response<Body> {
    let (tx, rx) = mpsc::channel::<Bytes>(EVENT_BACKLOG);
    tokio::spawn(stream_events(ctx, log, tx));
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|bytes| (Ok::<_, Infallible>(Frame::data(bytes)), rx))
    });
    let mut r = Response::new(BodyExt::boxed(StreamBody::new(stream)));
    let headers = r.headers_mut();
    headers.insert(
        "content-type",
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    r
}

/// Counts an open event stream for [`Hub::clients`].
struct Client(Arc<AtomicUsize>);

impl Drop for Client {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn stream_events(ctx: Arc<Context>, log: Option<String>, tx: mpsc::Sender<Bytes>) {
    ctx.hub.clients.fetch_add(1, Ordering::SeqCst);
    let _client = Client(ctx.hub.clients.clone());
    let mut snapshots = ctx.hub.latest.subscribe();
    let mut shutdown = ctx.shutdown.clone();
    // A new stream starts from the newest snapshot, then gets changes.
    snapshots.borrow_and_update();
    let current = ctx.hub.current();
    if let Some(snapshot) = current {
        if tx.send(event("snapshot", &snapshot)).await.is_err() {
            return;
        }
    }
    let (lines_tx, mut lines_rx) = mpsc::channel::<Vec<String>>(LOG_BACKLOG);
    let mut follow: Option<Box<dyn Send>> = None;
    if let Some(key) = log.clone() {
        let backend = ctx.backend.clone();
        let opened =
            tokio::task::spawn_blocking(move || backend.open_log(&key, TAIL_FOR_STREAM, lines_tx))
                .await;
        let Ok((tail, guard)) = opened else { return };
        follow = guard;
        let first = json!({ "key": log, "lines": tail, "reset": true });
        if tx.send(event("log", &first.to_string())).await.is_err() {
            release(follow);
            return;
        }
    } else {
        drop(lines_tx);
    }
    let mut ping =
        tokio::time::interval_at(tokio::time::Instant::now() + ctx.ping_every, ctx.ping_every);
    loop {
        let next = tokio::select! {
            _ = tx.closed() => break,
            _ = shutdown.changed() => break,
            changed = snapshots.changed() => {
                if changed.is_err() {
                    break;
                }
                match snapshots.borrow_and_update().clone() {
                    Some(snapshot) => event("snapshot", &snapshot),
                    None => continue,
                }
            }
            Some(lines) = lines_rx.recv(), if follow.is_some() => {
                event("log", &json!({ "key": log, "lines": lines }).to_string())
            }
            _ = ping.tick() => Bytes::from_static(b": ping\n\n"),
        };
        // Waits only on this client; the tick never waits for it.
        if tx.send(next).await.is_err() {
            break;
        }
    }
    release(follow);
}

/// A log follower joins its thread when dropped: not on a runtime thread.
fn release(follow: Option<Box<dyn Send>>) {
    if let Some(guard) = follow {
        tokio::task::spawn_blocking(move || drop(guard));
    }
}

fn event(name: &str, data: &str) -> Bytes {
    Bytes::from(format!("event: {name}\ndata: {data}\n\n"))
}

fn full(bytes: impl Into<Bytes>) -> Body {
    BodyExt::boxed(Full::new(bytes.into()))
}

fn json_text(status: StatusCode, body: String) -> Response<Body> {
    let mut r = Response::new(full(body));
    *r.status_mut() = status;
    let headers = r.headers_mut();
    headers.insert(
        "content-type",
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    r
}

fn error(status: StatusCode, message: &str) -> Response<Body> {
    json_text(status, json!({ "error": message }).to_string())
}

/// A query string read like the browser's `URLSearchParams`: `+` is a
/// space, valid `%XX` escapes are decoded, anything else is kept as it is.
struct Query(Vec<(String, String)>);

impl Query {
    fn parse(query: &str) -> Query {
        Query(
            query
                .split('&')
                .filter(|pair| !pair.is_empty())
                .map(|pair| {
                    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                    (decode_lenient(name), decode_lenient(value))
                })
                .collect(),
        )
    }

    /// The first value of `name`, as `URLSearchParams.get` gives it.
    fn get(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    }
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

fn decode_lenient(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A path decoded like `decodeURIComponent`: a broken escape or bytes that
/// are not UTF-8 make it `None` (400).
fn decode_path(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let h = hex(*bytes.get(i + 1)?)?;
            let l = hex(*bytes.get(i + 2)?)?;
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
