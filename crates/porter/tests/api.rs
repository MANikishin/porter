//! The daemon's HTTP API over a fake backend (plan T11; a port of every row
//! of v0.1 `tests/integration/api.test.ts`). Requests are written by hand
//! to a raw socket, so the bytes reach the server exactly as written (a
//! client library would normalise `..` and `%2f`). Ports 7724 and 7725,
//! one test at a time; run under the machine-wide port lock.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use porter::daemon::api::{self, Backend, ForeignTarget, Hub, LogLines, Options, Server};
use porter::daemon::embed::Assets;
use serde_json::{json, Value};

const PORT: u16 = 7724;
const OTHER_PORT: u16 = 7725;
const INDEX: &str = "<!doctype html><title>demo-ui</title>";

/// What the fake daemon was asked.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    follows: Arc<AtomicUsize>,
}

impl Fake {
    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

struct FollowGuard(Arc<AtomicUsize>);

impl Drop for FollowGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Backend for Fake {
    fn start(&self, key: &str) -> Value {
        if key == "pm/boom" {
            panic!("boom");
        }
        self.record(format!("start {key}"));
        json!({ "ok": true })
    }
    fn stop(&self, key: &str) -> Value {
        self.record(format!("stop {key}"));
        json!({ "ok": true })
    }
    fn stop_foreign(&self, target: ForeignTarget) -> Value {
        let target = match target {
            ForeignTarget::Pid(pid) => json!({ "pid": pid }),
            ForeignTarget::Container(name) => json!({ "container": name }),
        };
        self.record(format!("foreign {target}"));
        json!({ "ok": true })
    }
    fn log_tail(&self, key: &str, n: usize) -> Vec<String> {
        self.record(format!("tail {key} {n}"));
        vec!["a".into()]
    }
    fn edit(&self, op: &str, params: &[(String, String)]) -> Value {
        let params: Vec<String> = params.iter().map(|(k, v)| format!("{k}={v}")).collect();
        self.record(format!("edit {op} {}", params.join("&")));
        json!({ "ok": true })
    }
    fn follow_log(&self, _key: &str, _lines: LogLines) -> Option<Box<dyn Send>> {
        self.follows.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(FollowGuard(self.follows.clone())))
    }
}

const SNAPSHOT: &str = r#"{"at":1,"registry":{"ok":true,"file":"x","errors":[]},"dockerOk":true,"services":[],"foreign":[],"system":[],"crashed":0}"#;

/// The server every test shares, like v0.1's `beforeAll`.
struct Shared {
    _runtime: tokio::runtime::Runtime,
    _server: Server,
    fake: Arc<Fake>,
    hub: Arc<Hub>,
}

fn assets() -> Assets {
    Assets::from_files([
        ("index.html".to_string(), INDEX.as_bytes().to_vec()),
        ("app.js".to_string(), b"console.log(1)".to_vec()),
    ])
}

fn start_server(
    runtime: &tokio::runtime::Runtime,
    port: u16,
    fake: Arc<Fake>,
    hub: Arc<Hub>,
    assets: Assets,
    ping_every: Duration,
) -> Server {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).expect("bind the test port");
    let _guard = runtime.enter();
    api::serve(listener, fake, hub, assets, Options { port, ping_every }).expect("serve")
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let fake = Arc::new(Fake::default());
        let hub = Arc::new(Hub::new());
        hub.publish(SNAPSHOT.to_string(), SNAPSHOT.to_string());
        let server = start_server(
            &runtime,
            PORT,
            fake.clone(),
            hub.clone(),
            assets(),
            api::PING_EVERY,
        );
        Shared {
            _runtime: runtime,
            _server: server,
            fake,
            hub,
        }
    })
}

/// One test at a time: they share the server and its call list.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn calls() -> Vec<String> {
    shared().fake.calls.lock().unwrap().clone()
}

/// A response read to its end.
#[derive(Debug)]
struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

/// Sends `method path` with `headers` (a `Host` for the right port unless
/// one is given) and an optional raw body, and reads the whole response.
fn raw_on(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Response {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("host")) {
        request.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("Connection: close\r\n");
    let chunked = headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("transfer-encoding"));
    match body {
        Some(body) if chunked => {
            request.push_str(&format!("\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()));
        }
        Some(body) => request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len())),
        None => request.push_str("\r\n"),
    }
    stream.write_all(request.as_bytes()).unwrap();
    let mut text = Vec::new();
    let _ = stream.read_to_end(&mut text);
    parse_response(&String::from_utf8_lossy(&text))
}

fn parse_response(text: &str) -> Response {
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    let chunked = headers
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"));
    let body = if chunked {
        dechunk(body)
    } else {
        body.to_string()
    };
    Response {
        status,
        headers,
        body,
    }
}

fn dechunk(mut body: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = body.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if n == 0 || rest.len() < n {
            break;
        }
        out.push_str(&rest[..n]);
        body = rest[n..].trim_start_matches("\r\n");
    }
    out
}

fn raw(method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Response {
    shared();
    raw_on(PORT, method, path, headers, body)
}

fn get(path: &str) -> Response {
    raw("GET", path, &[], None)
}

fn post(path: &str) -> Response {
    raw("POST", path, &[("X-Porter", "1")], None)
}

/// Opens an event stream and reads until `done` holds for what arrived, or
/// 10 s pass; returns the status line, headers and what was read. The
/// stream is closed when the reader is dropped.
fn events_until(
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    done: impl Fn(&str) -> bool,
) -> (Response, TcpStream) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut text = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chunk = [0u8; 4096];
    while Instant::now() < deadline {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => text.extend_from_slice(&chunk[..n]),
            Err(_) => {}
        }
        if done(&String::from_utf8_lossy(&text)) {
            break;
        }
    }
    (parse_response(&String::from_utf8_lossy(&text)), stream)
}

fn until(cond: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    cond()
}

const SECURITY: [(&str, &str); 3] = [
    ("x-frame-options", "DENY"),
    ("content-security-policy", "frame-ancestors 'none'"),
    ("x-content-type-options", "nosniff"),
];

fn has_security_headers(r: &Response) -> bool {
    SECURITY.iter().all(|(n, v)| r.header(n) == Some(*v))
}

// --- Guards -----------------------------------------------------------------

#[test]
fn own_post_passes() {
    let _s = serial();
    assert_eq!(post("/api/start?key=pm/web").status, 200);
    assert!(calls().contains(&"start pm/web".to_string()));
}

#[test]
fn missing_x_porter_403() {
    let _s = serial();
    assert_eq!(raw("POST", "/api/stop?key=pm/web", &[], None).status, 403);
}

#[test]
fn foreign_origin_403() {
    let _s = serial();
    let r = raw(
        "POST",
        "/api/stop?key=pm/web",
        &[("X-Porter", "1"), ("Origin", "https://evil.example")],
        None,
    );
    assert_eq!(r.status, 403);
    let own = format!("http://127.0.0.1:{PORT}");
    let r = raw(
        "POST",
        "/api/stop?key=pm/web",
        &[("X-Porter", "1"), ("Origin", &own)],
        None,
    );
    assert_eq!(r.status, 200, "the panel's own origin passes");
}

#[test]
fn foreign_host_403() {
    let _s = serial();
    // DNS rebinding: any tab of the browser can reach 127.0.0.1.
    assert_eq!(
        raw(
            "GET",
            "/api/snapshot",
            &[("Host", "evil.example:7724")],
            None
        )
        .status,
        403
    );
    let own = format!("localhost:{PORT}");
    assert_eq!(
        raw("GET", "/api/snapshot", &[("Host", &own)], None).status,
        200
    );
}

#[test]
fn post_body_400_where_not_expected() {
    let _s = serial();
    let before = calls().len();
    let cmd = r#"{"cmd":["rm","-rf","/"]}"#;
    let r = raw(
        "POST",
        "/api/start?key=pm/web",
        &[("X-Porter", "1"), ("Content-Type", "application/json")],
        Some(cmd),
    );
    assert_eq!(r.status, 400, "a cmd in the body");
    assert_eq!(
        raw(
            "POST",
            "/api/start?key=pm/web",
            &[("X-Porter", "1")],
            Some("x")
        )
        .status,
        400
    );
    let chunked = raw(
        "POST",
        "/api/start?key=pm/web",
        &[("X-Porter", "1"), ("Transfer-Encoding", "chunked")],
        Some("x"),
    );
    assert_eq!(chunked.status, 400, "a chunked body");
    assert_eq!(calls().len(), before, "nothing was called");
}

#[test]
fn preflight_403() {
    let _s = serial();
    let r = raw(
        "OPTIONS",
        "/api/stop",
        &[
            ("Origin", "https://evil.example"),
            ("Access-Control-Request-Method", "POST"),
        ],
        None,
    );
    assert_eq!(r.status, 403);
    assert_eq!(r.header("access-control-allow-origin"), None);
    // From the panel's own origin too: no preflight is ever answered.
    let own = format!("http://127.0.0.1:{PORT}");
    let r = raw(
        "OPTIONS",
        "/api/stop",
        &[("Origin", &own), ("Access-Control-Request-Method", "POST")],
        None,
    );
    assert_eq!(r.status, 403);
    assert_eq!(r.json()["error"], "preflight");
}

#[test]
fn snapshot_over_get() {
    let _s = serial();
    let r = get("/api/snapshot");
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["crashed"], 0);
    assert!(r
        .header("content-type")
        .unwrap()
        .starts_with("application/json"));
    assert_eq!(r.header("cache-control"), Some("no-store"));
}

#[test]
fn cross_site_fetch_403() {
    let _s = serial();
    let follows = || shared().fake.follows.load(Ordering::SeqCst);
    for site in ["cross-site", "same-site"] {
        assert_eq!(
            raw("GET", "/api/snapshot", &[("Sec-Fetch-Site", site)], None).status,
            403,
            "{site}"
        );
        assert_eq!(
            raw(
                "GET",
                "/api/events?log=pm/web",
                &[("Sec-Fetch-Site", site)],
                None
            )
            .status,
            403,
            "{site}"
        );
    }
    assert_eq!(follows(), 0, "no log was followed");
    for site in ["same-origin", "none"] {
        assert_eq!(
            raw("GET", "/api/snapshot", &[("Sec-Fetch-Site", site)], None).status,
            200,
            "{site}"
        );
    }
}

#[test]
fn methods_other_than_get_and_post_are_405() {
    let _s = serial();
    for method in ["PUT", "DELETE", "PATCH", "HEAD"] {
        let r = raw(method, "/api/start?key=pm/web", &[("X-Porter", "1")], None);
        assert_eq!(r.status, 405, "{method}");
        assert_eq!(r.header("allow"), Some("GET, POST"), "{method}");
    }
}

#[test]
fn frame_denied_headers() {
    let _s = serial();
    let page = get("/");
    assert_eq!(page.status, 200);
    assert!(has_security_headers(&page), "the panel");
    assert!(has_security_headers(&get("/api/snapshot")), "the API");
    assert!(
        has_security_headers(&raw("POST", "/api/stop?key=pm/web", &[], None)),
        "a refusal"
    );
}

#[test]
fn stop_foreign_exactly_one_target() {
    let _s = serial();
    let foreign = || {
        calls()
            .into_iter()
            .filter(|c| c.starts_with("foreign "))
            .collect::<Vec<_>>()
    };
    assert_eq!(post("/api/stop-foreign?pid=4242").status, 200);
    assert_eq!(foreign().last().unwrap(), r#"foreign {"pid":4242}"#);
    assert_eq!(post("/api/stop-foreign?container=web-1").status, 200);
    assert_eq!(
        foreign().last().unwrap(),
        r#"foreign {"container":"web-1"}"#
    );
    let before = foreign().len();
    assert_eq!(
        post("/api/stop-foreign?pid=4242&container=evil").status,
        400,
        "both"
    );
    assert_eq!(post("/api/stop-foreign").status, 400, "neither");
    for q in [
        "pid=-1",
        "pid=1.5",
        "pid=0x10",
        "pid=0",
        "pid=1",
        "pid=",
        "pid=9007199254740993",
        "pid=4294967296",
        "pid=+5",
        "container=",
    ] {
        assert_eq!(post(&format!("/api/stop-foreign?{q}")).status, 400, "{q}");
    }
    assert_eq!(foreign().len(), before, "nothing was called");
}

#[test]
fn logs_n_is_clamped_to_1_to_5000_with_200_by_default() {
    let _s = serial();
    let tail = |q: &str| {
        assert_eq!(get(&format!("/api/logs?key=pm/web{q}")).status, 200, "{q}");
        calls()
            .into_iter()
            .rfind(|c| c.starts_with("tail "))
            .unwrap()
    };
    assert_eq!(tail(""), "tail pm/web 200");
    assert_eq!(tail("&n=abc"), "tail pm/web 200");
    assert_eq!(tail("&n=50"), "tail pm/web 50");
    assert_eq!(tail("&n=99999"), "tail pm/web 5000");
    assert_eq!(tail("&n=0"), "tail pm/web 1");
    assert_eq!(tail("&n=-3"), "tail pm/web 1");
    let lines = get("/api/logs?key=pm/web").json();
    assert_eq!(lines, json!({ "lines": ["a"] }));
}

#[test]
fn keys_are_percent_decoded() {
    let _s = serial();
    assert_eq!(post("/api/start?key=my%20project%2Fweb").status, 200);
    assert!(calls().contains(&"start my project/web".to_string()));
}

#[test]
fn empty_key_400() {
    let _s = serial();
    let before = calls().len();
    assert_eq!(get("/api/logs").status, 400);
    assert_eq!(get("/api/logs?key=").status, 400);
    assert_eq!(post("/api/start").status, 400);
    assert_eq!(post("/api/stop?key=").status, 400);
    assert_eq!(get("/api/events?log=").status, 400);
    assert_eq!(calls().len(), before, "nothing was called");
    assert_eq!(shared().fake.follows.load(Ordering::SeqCst), 0);
}

#[test]
fn unknown_api_path_is_a_json_404() {
    let _s = serial();
    for path in ["/api/nope", "/api"] {
        let r = get(path);
        assert_eq!(r.status, 404, "{path}");
        assert!(
            r.header("content-type")
                .unwrap()
                .contains("application/json"),
            "{path}"
        );
    }
    assert_eq!(post("/api/nope").status, 404);
}

#[test]
fn edit_rejects_cmd_cwd_env() {
    let _s = serial();
    let edits = || {
        calls()
            .into_iter()
            .filter(|c| c.starts_with("edit "))
            .collect::<Vec<_>>()
    };
    let before = edits().len();
    for q in [
        "/api/edit/service?key=demo/web&cmd=rm",
        "/api/edit/service?key=demo/web&cwd=/",
        "/api/edit/service?key=demo/web&env=TOKEN%3Dx",
        "/api/edit/service?key=demo/web&title=t&cmd=rm",
        "/api/edit/activity?project=demo&id=a&title=t&cmd=x",
        "/api/edit/service?key=demo/web&kind=docker",
    ] {
        let r = post(q);
        assert_eq!(r.status, 400, "{q}");
        assert!(
            r.json()["error"].as_str().unwrap().contains("titles"),
            "{q}: {}",
            r.body
        );
    }
    assert_eq!(edits().len(), before, "nothing reached the registry");
}

#[test]
fn edit_routes_take_only_their_parameters() {
    let _s = serial();
    let edits = || {
        calls()
            .into_iter()
            .filter(|c| c.starts_with("edit "))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        post("/api/edit/service?key=demo/web&title=New%20title&port=7726").status,
        200
    );
    assert_eq!(
        edits().last().unwrap(),
        "edit service key=demo/web&title=New title&port=7726"
    );
    for (q, want) in [
        (
            "/api/edit/delete-service?key=demo/web",
            "edit delete-service key=demo/web",
        ),
        (
            "/api/edit/delete-project?project=demo",
            "edit delete-project project=demo",
        ),
        (
            "/api/edit/activity?project=demo&id=demo-day&title=Demo%20day",
            "edit activity project=demo&id=demo-day&title=Demo day",
        ),
        (
            "/api/edit/release?project=demo&activity=demo-day",
            "edit release project=demo&activity=demo-day",
        ),
    ] {
        assert_eq!(post(q).status, 200, "{q}");
        assert_eq!(edits().last().unwrap(), want);
    }
    let before = edits().len();
    assert_eq!(
        post("/api/edit/service?title=x").status,
        400,
        "a required parameter is missing"
    );
    assert_eq!(
        post("/api/edit/service?key=demo/web").status,
        400,
        "nothing to change"
    );
    assert_eq!(
        post("/api/edit/service?key=demo/web&port=abc").status,
        400,
        "port is a number"
    );
    assert_eq!(post("/api/edit/nope?key=demo/web").status, 404);
    assert_eq!(
        raw("POST", "/api/edit/service?key=demo/web&title=x", &[], None).status,
        403,
        "X-Porter"
    );
    assert_eq!(edits().len(), before);
}

// --- Robustness ---------------------------------------------------------------

#[test]
fn percent_url_is_400() {
    let _s = serial();
    // Each fault on its own, as `decodeURIComponent` throws on each: a
    // broken escape that would decode to valid UTF-8 if copied as text, and
    // a well-formed escape whose byte is not UTF-8.
    assert_eq!(get("/%zz").status, 400, "a broken escape");
    assert_eq!(get("/%FF").status, 400, "a byte that is not UTF-8");
    assert_eq!(get("/%E0%A4%A").status, 400, "both at once");
    assert_eq!(get("/api/snapshot").status, 200, "the server answers on");
}

#[test]
fn handler_panic_is_500() {
    let _s = serial();
    let r = post("/api/start?key=pm/boom");
    assert_eq!(r.status, 500);
    assert!(r.json().get("error").is_some(), "a JSON error");
    assert_eq!(get("/api/snapshot").status, 200, "the server answers on");
}

// --- The panel ------------------------------------------------------------------

#[test]
fn ui_served_from_embedded_assets_with_index_fallback() {
    let _s = serial();
    let js = get("/app.js");
    assert_eq!(js.status, 200);
    assert_eq!(js.header("content-type"), Some("text/javascript"));
    assert_eq!(js.body, "console.log(1)");
    assert_eq!(
        get("/services/pm").body,
        INDEX,
        "the panel routes in the browser"
    );
    for path in [
        "/..%2fui-evil%2fsecret.txt",
        "/..%2fsecret.txt",
        "/..%2f..%2f..%2f..%2fetc%2fpasswd",
        "/../ui-evil/secret.txt",
    ] {
        let r = get(path);
        assert!(r.status == 403 || r.body == INDEX, "{path}: {r:?}");
        assert!(!r.body.contains("root:"), "{path}");
    }

    // Without an index (the panel was not built): a JSON 404, not a crash.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let bare = Assets::from_files([("app.js".to_string(), b"x".to_vec())]);
    let server = start_server(
        &runtime,
        OTHER_PORT,
        Arc::new(Fake::default()),
        Arc::new(Hub::new()),
        bare,
        api::PING_EVERY,
    );
    let r = raw_on(OTHER_PORT, "GET", "/nope", &[], None);
    assert_eq!(r.status, 404);
    assert!(r
        .header("content-type")
        .unwrap()
        .contains("application/json"));
    assert_eq!(
        raw_on(OTHER_PORT, "GET", "/api/snapshot", &[], None).body,
        "null",
        "no snapshot yet"
    );
    drop(server);
}

// --- Events ---------------------------------------------------------------------

#[test]
fn sse_sends_the_snapshot_and_the_log_and_unsubscribes_on_close() {
    let _s = serial();
    let hub = &shared().hub;
    let follows = || shared().fake.follows.load(Ordering::SeqCst);
    let (r, stream) = events_until(PORT, "/api/events?log=pm/web", &[], |t| {
        t.contains("event: snapshot") && t.contains("event: log")
    });
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/event-stream"));
    assert!(r.body.contains(r#""crashed":0"#), "{}", r.body);
    assert!(r.body.contains(r#""reset":true"#), "{}", r.body);
    assert!(
        until(|| hub.clients() == 1 && follows() == 1),
        "counted while open"
    );
    drop(stream);
    assert!(
        until(|| hub.clients() == 0 && follows() == 0),
        "released at once on close"
    );
}

#[test]
fn snapshot_at_advances_on_an_idle_tick() {
    let _s = serial();
    let hub = &shared().hub;
    // The same picture a tick later: not sent to the streams, but the
    // snapshot route answers with the newest time (v0.1).
    let later = SNAPSHOT.replace(r#""at":1"#, r#""at":7"#);
    assert!(!hub.publish(later, SNAPSHOT.to_string()), "not a change");
    let body = get("/api/snapshot").body;
    assert!(body.contains(r#""at":7"#), "{body}");
    hub.publish(SNAPSHOT.to_string(), SNAPSHOT.to_string());
    assert!(get("/api/snapshot").body.contains(r#""at":1"#));
}

#[test]
fn sse_sends_only_on_change() {
    let _s = serial();
    let hub = &shared().hub;
    let (_, mut stream) = events_until(PORT, "/api/events", &[], |t| t.contains("event: snapshot"));
    let changed = SNAPSHOT.replace(r#""crashed":0"#, r#""crashed":1"#);
    // The same picture at a later time: not a change.
    let later = SNAPSHOT.replace(r#""at":1"#, r#""at":2"#);
    assert!(
        !hub.publish(later, SNAPSHOT.to_string()),
        "same signature, nothing sent"
    );
    assert!(
        hub.publish(changed.clone(), changed.clone()),
        "a change is sent"
    );
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut chunk = [0u8; 4096];
    while Instant::now() < deadline && !String::from_utf8_lossy(&seen).contains(r#""crashed":1"#) {
        if let Ok(n) = stream.read(&mut chunk) {
            seen.extend_from_slice(&chunk[..n]);
        }
    }
    let text = String::from_utf8_lossy(&seen);
    assert!(
        text.contains(r#""crashed":1"#),
        "the change arrived: {text}"
    );
    assert!(!text.contains(r#""at":2"#), "the unchanged picture did not");
    assert_eq!(
        text.matches("event: snapshot").count(),
        1,
        "one event: {text}"
    );
    // Restore the shared picture for the other tests.
    assert!(hub.publish(SNAPSHOT.to_string(), SNAPSHOT.to_string()));
}

#[test]
fn sse_ping_every_15s() {
    let _s = serial();
    assert_eq!(api::PING_EVERY, Duration::from_secs(15));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = start_server(
        &runtime,
        OTHER_PORT,
        Arc::new(Fake::default()),
        Arc::new(Hub::new()),
        assets(),
        Duration::from_millis(300), // stands for 15 s
    );
    let started = Instant::now();
    let (r, _stream) = events_until(OTHER_PORT, "/api/events", &[], |t| {
        t.matches(": ping").count() >= 2
    });
    assert_eq!(r.body.matches(": ping").count(), 2, "{}", r.body);
    assert!(
        started.elapsed() >= Duration::from_millis(550),
        "spaced by the interval"
    );
    drop(server);
}

#[test]
fn slow_sse_client_does_not_block_publishing() {
    let _s = serial();
    let hub = &shared().hub;
    // A client that opens the stream and never reads.
    let (_, stalled) = events_until(PORT, "/api/events", &[], |t| t.contains("event: snapshot"));
    let big = "x".repeat(64 * 1024);
    let started = Instant::now();
    for i in 0..500 {
        let json = format!(r#"{{"at":{i},"crashed":{i},"pad":"{big}"}}"#);
        hub.publish(json.clone(), json);
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "publishing took {:?}",
        started.elapsed()
    );
    drop(stalled);
    assert!(hub.publish(SNAPSHOT.to_string(), SNAPSHOT.to_string()));
}
