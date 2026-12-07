//! The live commands — `status`, `start`, `stop`, `logs [-n N] [-f]` and
//! `ui` — ask the running daemon over HTTP on `127.0.0.1:<PORTER_PORT>`,
//! through the same API as the panel (spec §4, §7.8). They never do anything
//! another way: without a daemon they print "daemon is not running — run
//! `porter daemon install`" and exit 3 (plan T12, "one path per action").
//!
//! The client is a few lines of HTTP/1.1 over `std::net`, one request per
//! connection (`Connection: close`); the event stream of `logs -f` comes
//! chunked and is decoded here.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

use crate::paths::daemon_port;
use crate::strings::live as msg;
use crate::ExitCode;

/// How long a connection to the daemon may take: it is on this machine, so
/// a refusal is immediate and a slow accept means it is not there.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long an answer may take: a stop waits up to 5 s for the port to be
/// free, a start for the process to be spawned.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(75);
/// Lines `logs` prints when `-n` is not given, as the daemon's own default.
const DEFAULT_LINES: usize = 200;

/// Why a request got no answer to use.
#[derive(Debug)]
enum Failure {
    /// Nothing accepts on the daemon's port.
    NotRunning,
    /// Something answered, but not as the daemon does.
    Bad(String),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        Failure::Bad(e.to_string())
    }
}

/// The daemon on this machine.
struct Daemon {
    port: u16,
}

impl Daemon {
    /// `PORTER_PORT` or 7720; an invalid value is a user error.
    fn from_env(err: &mut dyn Write) -> Result<Daemon, ExitCode> {
        match daemon_port() {
            Ok(port) => Ok(Daemon { port }),
            Err(e) => {
                let _ = writeln!(err, "{e}");
                Err((&e).into())
            }
        }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Sends one request and reads the status line and headers; the body is
    /// left in the returned reader.
    fn open(&self, method: &str, target: &str) -> Result<(u16, Body), Failure> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut stream =
            TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| Failure::NotRunning)?;
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        // The same guards as the panel's requests: the Host names the daemon,
        // and a POST carries `X-Porter: 1` and no body.
        let porter = if method == "POST" {
            "X-Porter: 1\r\nContent-Length: 0\r\n"
        } else {
            ""
        };
        write!(
            stream,
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{porter}Connection: close\r\n\r\n",
            self.port
        )?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let status = line
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| Failure::Bad(msg::not_http(line.trim())))?;
        let (mut chunked, mut length) = (false, None);
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                break;
            }
            let header = line.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                let value = value.trim();
                if name.eq_ignore_ascii_case("transfer-encoding") {
                    chunked = value.eq_ignore_ascii_case("chunked");
                } else if name.eq_ignore_ascii_case("content-length") {
                    length = value.parse::<u64>().ok();
                }
            }
        }
        let body: Box<dyn Read> = if chunked {
            Box::new(Chunked::new(reader))
        } else if let Some(length) = length {
            Box::new(reader.take(length))
        } else {
            Box::new(reader)
        };
        Ok((status, BufReader::new(body)))
    }

    /// One request whose whole answer is JSON.
    fn json(&self, method: &str, target: &str) -> Result<(u16, Value), Failure> {
        let (status, mut body) = self.open(method, target)?;
        let mut text = String::new();
        body.read_to_string(&mut text)?;
        let value = serde_json::from_str(&text)
            .map_err(|_| Failure::Bad(msg::not_json(status, text.trim())))?;
        Ok((status, value))
    }
}

type Body = BufReader<Box<dyn Read>>;

/// Reads an HTTP/1.1 chunked body as a plain stream.
struct Chunked<R> {
    inner: R,
    left: u64,
    done: bool,
}

impl<R: BufRead> Chunked<R> {
    fn new(inner: R) -> Chunked<R> {
        Chunked {
            inner,
            left: 0,
            done: false,
        }
    }
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut size = String::new();
            if self.inner.read_line(&mut size)? == 0 {
                self.done = true;
                return Ok(0);
            }
            let size = size.trim().split(';').next().unwrap_or("");
            self.left = u64::from_str_radix(size, 16)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let want = buf.len().min(self.left as usize);
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 {
            self.done = true;
            return Ok(0);
        }
        self.left -= n as u64;
        if self.left == 0 {
            // The CRLF after each chunk.
            let mut crlf = String::new();
            self.inner.read_line(&mut crlf)?;
        }
        Ok(n)
    }
}

/// A query value, percent-encoded: a key holds `/` and may hold spaces.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Prints why a request failed and gives its exit code.
fn failed(e: Failure, err: &mut dyn Write) -> ExitCode {
    match e {
        Failure::NotRunning => {
            let _ = writeln!(err, "{}", msg::NOT_RUNNING);
            ExitCode::NoDaemon
        }
        Failure::Bad(reason) => {
            let _ = writeln!(err, "{}", msg::bad_answer(&reason));
            ExitCode::User
        }
    }
}

/// `porter status`: the daemon's snapshot, as a table or as its JSON.
pub fn status(json: bool, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let daemon = match Daemon::from_env(err) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let answer = daemon
        .json("GET", "/api/snapshot")
        .map(|(_, snapshot)| snapshot);
    status_from(answer, json, &super::service::legacy_note, out, err)
}

/// `status` once the daemon answered or did not. In the human view, `note`
/// (a daemon left under an older label) goes to stderr after the table, or
/// after "not running"; `--json` prints the snapshot only.
fn status_from(
    answer: Result<Value, Failure>,
    json: bool,
    note: &dyn Fn() -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let code = match answer {
        Ok(snapshot) if json => {
            let _ = writeln!(out, "{snapshot}");
            return ExitCode::Ok;
        }
        Ok(snapshot) => {
            let _ = write!(out, "{}", render_status(&snapshot));
            ExitCode::Ok
        }
        Err(e @ Failure::NotRunning) => failed(e, err),
        Err(e) => return failed(e, err),
    };
    if !json {
        if let Some(note) = note() {
            let _ = writeln!(err, "{note}");
        }
    }
    code
}

/// The human view of a snapshot: registry problems first, then one row per
/// service with fixed columns.
pub fn render_status(snapshot: &Value) -> String {
    let mut text = String::new();
    if snapshot["registry"]["ok"] == false {
        for issue in snapshot["registry"]["errors"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let line = issue["line"]
                .as_u64()
                .map(|l| format!(" (line {l})"))
                .unwrap_or_default();
            text.push_str(&msg::registry_issue(
                issue["message"].as_str().unwrap_or(""),
                &line,
            ));
            text.push('\n');
        }
    }
    let services = snapshot["services"].as_array().cloned().unwrap_or_default();
    if snapshot["dockerOk"] == false && services.iter().any(|s| s["kind"] == "docker") {
        text.push_str(msg::DOCKER_DOWN);
        text.push('\n');
    }
    if services.is_empty() {
        text.push_str(msg::NO_SERVICES);
        text.push('\n');
        return text;
    }
    let key_width = services
        .iter()
        .map(|s| s["key"].as_str().unwrap_or("").chars().count())
        .max()
        .unwrap_or(0);
    for s in &services {
        let key = s["key"].as_str().unwrap_or("");
        let status = s["status"].as_str().unwrap_or("?");
        let mut detail = Vec::new();
        if let Some(pid) = s["pid"].as_u64() {
            detail.push(format!("pid {pid}"));
        }
        for field in ["holder", "container", "problem"] {
            if let Some(v) = s[field].as_str() {
                detail.push(v.to_string());
            }
        }
        let line = format!(
            "{key:<key_width$}  {port:>5}  {status:<15}  {detail}",
            port = s["port"].as_u64().unwrap_or(0),
            detail = detail.join(" · ")
        );
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// `porter start` and `porter stop`: one action, its result as the daemon
/// gives it (v0.1's `{ "ok": …, "error": … }`).
pub fn action(
    start: bool,
    key: &str,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let daemon = match Daemon::from_env(err) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let route = if start { "/api/start" } else { "/api/stop" };
    let (_, answer) = match daemon.json("POST", &format!("{route}?key={}", encode(key))) {
        Ok(answer) => answer,
        Err(e) => return failed(e, err),
    };
    let ok = answer["ok"] == true;
    if json {
        let _ = writeln!(out, "{answer}");
    } else if ok {
        let _ = writeln!(
            out,
            "{}",
            if start {
                msg::started(key)
            } else {
                msg::stopped(key)
            }
        );
    } else {
        let _ = writeln!(err, "{}", answer["error"].as_str().unwrap_or("?"));
    }
    if ok {
        ExitCode::Ok
    } else {
        ExitCode::User
    }
}

/// `porter logs`: the last `lines` lines, or with `follow` those and then
/// every new line until interrupted.
pub fn logs(
    key: &str,
    lines: Option<usize>,
    follow: bool,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let daemon = match Daemon::from_env(err) {
        Ok(d) => d,
        Err(code) => return code,
    };
    // The daemon serves logs of registry keys only; an unknown key would
    // give an empty log, and an empty stream that never ends.
    let snapshot = match daemon.json("GET", "/api/snapshot") {
        Ok((_, snapshot)) => snapshot,
        Err(e) => return failed(e, err),
    };
    let known = snapshot["services"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s["key"] == key);
    if !known {
        let _ = writeln!(err, "{}", msg::no_service(key));
        return ExitCode::User;
    }
    let n = lines.unwrap_or(DEFAULT_LINES);
    if !follow {
        let (_, answer) = match daemon.json("GET", &format!("/api/logs?key={}&n={n}", encode(key)))
        {
            Ok(answer) => answer,
            Err(e) => return failed(e, err),
        };
        if json {
            let _ = writeln!(out, "{answer}");
        } else {
            for line in answer["lines"].as_array().into_iter().flatten() {
                let _ = writeln!(out, "{}", line.as_str().unwrap_or(""));
            }
        }
        return ExitCode::Ok;
    }
    let (_, mut stream) = match daemon.open("GET", &format!("/api/events?log={}", encode(key))) {
        Ok(stream) => stream,
        Err(e) => return failed(e, err),
    };
    let (mut event, mut line) = (String::new(), String::new());
    loop {
        line.clear();
        match stream.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let field = line.trim_end_matches(['\r', '\n']);
        if let Some(name) = field.strip_prefix("event: ") {
            event = name.to_string();
        } else if let Some(data) = field.strip_prefix("data: ") {
            if event == "log" {
                let Ok(batch) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                let mut lines: Vec<&str> = batch["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                // The first batch is the tail the stream starts with.
                if batch["reset"] == true {
                    lines = lines.split_off(lines.len().saturating_sub(n));
                }
                if json {
                    let _ = writeln!(out, "{}", serde_json::json!({ "lines": lines }));
                } else {
                    for l in lines {
                        let _ = writeln!(out, "{l}");
                    }
                }
                let _ = out.flush();
            }
        } else if field.is_empty() {
            event.clear();
        }
    }
    let _ = writeln!(err, "{}", msg::STREAM_ENDED);
    ExitCode::User
}

/// `porter ui`: opens the panel in the default browser, once the daemon
/// answers.
pub fn ui(out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let daemon = match Daemon::from_env(err) {
        Ok(d) => d,
        Err(code) => return code,
    };
    if let Err(e) = daemon.json("GET", "/api/snapshot") {
        return failed(e, err);
    }
    let url = daemon.url();
    let (program, args) = opener(std::env::consts::OS, &url);
    match std::process::Command::new(&program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {
            let _ = writeln!(out, "{}", msg::opened(&url));
            ExitCode::Ok
        }
        Ok(_) | Err(_) => {
            let _ = writeln!(err, "{}", msg::cannot_open(&url));
            ExitCode::User
        }
    }
}

/// The command that opens `url` in the default browser on `os`
/// (`std::env::consts::OS`): `open` on macOS, `cmd /C start "" <url>` on
/// Windows (the empty first argument is the window title, so the URL is not
/// taken for one), `xdg-open` elsewhere.
pub fn opener(os: &str, url: &str) -> (String, Vec<String>) {
    match os {
        "macos" => ("open".into(), vec![url.into()]),
        "windows" => (
            "cmd".into(),
            vec!["/C".into(), "start".into(), String::new(), url.into()],
        ),
        _ => ("xdg-open".into(), vec![url.into()]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_text(
        answer: Result<Value, Failure>,
        json: bool,
        note: Option<&str>,
    ) -> (ExitCode, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let note = || note.map(str::to_string);
        let code = status_from(answer, json, &note, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    /// The old-label note: on stderr after the table and after "not
    /// running", never with `--json`, never for a bad answer.
    #[test]
    fn status_prints_the_old_label_note_in_the_human_view_only() {
        let snapshot = serde_json::json!({ "services": [] });
        let note = Some("note: old label");
        let (code, out, err) = status_text(Ok(snapshot.clone()), false, note);
        assert_eq!(code, ExitCode::Ok);
        assert!(out.contains(msg::NO_SERVICES), "{out}");
        assert_eq!(err, "note: old label\n");

        let (code, out, err) = status_text(Ok(snapshot.clone()), true, note);
        assert_eq!(code, ExitCode::Ok);
        assert_eq!(out.trim(), snapshot.to_string());
        assert!(err.is_empty(), "{err}");

        let (code, _, err) = status_text(Err(Failure::NotRunning), false, note);
        assert_eq!(code, ExitCode::NoDaemon);
        assert_eq!(err, format!("{}\nnote: old label\n", msg::NOT_RUNNING));

        let (code, _, err) = status_text(Err(Failure::NotRunning), true, note);
        assert_eq!(code, ExitCode::NoDaemon);
        assert_eq!(err, format!("{}\n", msg::NOT_RUNNING));

        let (_, _, err) = status_text(Err(Failure::Bad("x".into())), false, note);
        assert!(!err.contains("old label"), "{err}");

        let (_, _, err) = status_text(Ok(snapshot), false, None);
        assert!(err.is_empty(), "{err}");
    }

    #[test]
    fn keys_are_percent_encoded() {
        assert_eq!(encode("my project/web"), "my%20project%2Fweb");
        assert_eq!(encode("demo/web-1_a.b~"), "demo%2Fweb-1_a.b~");
        assert_eq!(encode("демо/x"), "%D0%B4%D0%B5%D0%BC%D0%BE%2Fx");
    }

    #[test]
    fn a_chunked_body_reads_as_one_stream() {
        let wire = b"5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\n\r\n";
        let mut text = String::new();
        Chunked::new(&wire[..]).read_to_string(&mut text).unwrap();
        assert_eq!(text, "hello, world");
    }

    #[test]
    fn status_rows_keep_their_columns() {
        let snapshot = serde_json::json!({
            "registry": { "ok": false, "errors": [{ "message": "port booked twice", "line": 7 }] },
            "dockerOk": false,
            "services": [
                { "key": "demo/web", "port": 7722, "kind": "process", "status": "running", "pid": 4242 },
                { "key": "demo/database", "port": 41001, "kind": "docker", "status": "docker-down" },
                { "key": "shop/api", "port": 7600, "kind": "process", "status": "conflict",
                  "pid": 4343, "holder": "example-server" }
            ]
        });
        let text = render_status(&snapshot);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "registry: port booked twice (line 7)");
        assert_eq!(lines[1], msg::DOCKER_DOWN);
        let rows = &lines[2..];
        assert_eq!(rows.len(), 3);
        // The port and status columns start at the same place in every row.
        let col = |row: &str, word: &str| row.find(word).unwrap();
        assert_eq!(col(rows[0], "7722"), col(rows[2], "7600"));
        assert_eq!(
            col(rows[1], "41001") + 5,
            col(rows[0], "7722") + 4,
            "right-aligned"
        );
        assert_eq!(col(rows[0], "running"), col(rows[1], "docker-down"));
        assert!(
            rows[2].ends_with("pid 4343 · example-server"),
            "{}",
            rows[2]
        );
    }
}
