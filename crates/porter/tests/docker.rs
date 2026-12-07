//! Docker through the Engine API (plan T7, spec §7.1, §10).
//!
//! The first group runs against a fake engine (`support/fake_docker.rs`) on a
//! Unix socket or a named pipe, so reconnecting and `DOCKER_HOST` are proven on
//! every platform without a real Docker. The `live_` group runs against the
//! real engine and prints `SKIPPED: <reason>` when there is none.

mod support;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use futures_util::StreamExt;
use porter::daemon::docker::{self, ContainerList, Docker, DockerError, DockerState, Target};
use support::fake_docker::{container_json, fresh_address, serve, FakeEngine};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_millis(50);

/// An environment holding only `DOCKER_HOST`, as `PorterPaths::resolve` tests
/// do: setting a real variable would leak into parallel tests.
fn env_with_host(host: &str) -> impl Fn(&str) -> Option<OsString> {
    let host = OsString::from(host);
    move |key: &str| (key == "DOCKER_HOST").then(|| host.clone())
}

/// Runs `Docker::watch` in the background, as the daemon does, and hands its
/// items over a channel: the stream must keep being polled, or the event
/// subscription is never sent.
fn spawn_watch(d: Docker) -> tokio::sync::mpsc::UnboundedReceiver<ContainerList> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut watch = Box::pin(d.watch());
        while let Some(item) = watch.next().await {
            if tx.send(item).is_err() {
                return;
            }
        }
    });
    rx
}

/// Reads watch items until `pred` holds or the wait runs out.
async fn next_matching(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<ContainerList>,
    what: &str,
    pred: impl Fn(&ContainerList) -> bool,
) -> ContainerList {
    timeout(WAIT, async {
        loop {
            let item = rx.recv().await.expect("watch stream ended");
            if pred(&item) {
                return item;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for: {what}"))
}

#[tokio::test]
async fn unavailable_docker_reports_and_continues() {
    // Nothing listens at this address.
    let address = fresh_address("gone");
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);

    assert_eq!(timeout(WAIT, d.containers()).await.unwrap(), vec![]);
    match d.state() {
        DockerState::Unavailable { reason } => {
            assert!(reason.starts_with("docker unavailable"), "{reason}");
        }
        other => panic!("expected Unavailable, got {other:?}"),
    }
    let err = timeout(WAIT, d.stop("porter-test-none"))
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.starts_with("docker unavailable"), "{err}");

    // The watch stream reports the outage instead of ending or panicking.
    let mut watch = spawn_watch(d.clone());
    let first = next_matching(&mut watch, "first answer", |_| true).await;
    assert!(!first.available);
    assert!(first.containers.is_empty());
    // And a second call still answers.
    assert_eq!(timeout(WAIT, d.containers()).await.unwrap(), vec![]);
}

#[tokio::test]
async fn docker_host_env_is_used() {
    let address = fresh_address("host");
    let engine = FakeEngine::new(serde_json::json!([container_json(
        "aaa111",
        "example-web",
        7723
    )]));
    let server = serve(engine.clone(), &address);

    let d = Docker::from_env(env_with_host(&address.host), None);
    assert_eq!(
        d.endpoint().map(|e| e.as_str()),
        Some(address.host.as_str())
    );
    let list = timeout(WAIT, d.containers()).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "example-web");
    assert_eq!(list[0].ports, vec![7723]);
    assert_eq!(d.state(), DockerState::Available);
    assert_eq!(engine.list_requests(), 1);
    server.stop();
}

#[tokio::test]
async fn docker_reconnects_after_late_start() {
    // The daemon starts before Docker does.
    let address = fresh_address("late");
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);
    let mut watch = spawn_watch(d.clone());

    let first = next_matching(&mut watch, "first answer", |_| true).await;
    assert!(!first.available, "no engine yet");

    let engine = FakeEngine::new(serde_json::json!([container_json(
        "bbb222",
        "example-late",
        7724
    )]));
    let server = serve(engine.clone(), &address);

    let up = next_matching(&mut watch, "engine available", |l| l.available).await;
    assert_eq!(up.containers.len(), 1);
    assert_eq!(up.containers[0].name, "example-late");
    assert_eq!(d.state(), DockerState::Available);

    // Docker goes away again: the stream says so and keeps going.
    server.stop();
    drop(engine);
    let down = next_matching(&mut watch, "engine gone", |l| !l.available).await;
    assert!(down.containers.is_empty());
}

#[tokio::test]
async fn events_trigger_relist() {
    let address = fresh_address("events");
    let engine = FakeEngine::new(serde_json::json!([container_json(
        "ccc333",
        "example-a",
        7723
    )]));
    let server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);
    let mut watch = spawn_watch(d.clone());

    let first = next_matching(&mut watch, "engine available", |l| l.available).await;
    assert_eq!(first.containers.len(), 1);
    let lists_before = engine.list_requests();

    // Wait for the event subscription, then change the engine and announce it.
    timeout(WAIT, async {
        while engine.event_subscribers() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    engine.set_containers(serde_json::json!([
        container_json("ccc333", "example-a", 7723),
        container_json("ddd444", "example-b", 7724)
    ]));
    engine.emit(serde_json::json!({
        "Type": "container", "Action": "start",
        "Actor": { "ID": "ddd444", "Attributes": { "name": "example-b" } },
        "time": 1
    }));

    let after = next_matching(&mut watch, "relist with two", |l| l.containers.len() == 2).await;
    assert!(after.containers.iter().any(|c| c.name == "example-b"));
    assert_eq!(
        engine.list_requests(),
        lists_before + 1,
        "one list per event"
    );

    // Without events nothing is listed again: Docker is not polled.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(engine.list_requests(), lists_before + 1);
    server.stop();
}

#[test]
fn compose_service_uses_up_d() {
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/made/up/bin".to_string());
    let cmd = docker::compose_up_command(
        Path::new("/made/up/project/compose.yaml"),
        "db",
        Path::new("/made/up/project"),
        &env,
    );
    assert_eq!(cmd.program, "docker");
    let args: Vec<OsString> = [
        "compose",
        "-f",
        "/made/up/project/compose.yaml",
        "up",
        "-d",
        "db",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    assert_eq!(cmd.args, args);
    assert_eq!(cmd.cwd, PathBuf::from("/made/up/project"));
    assert_eq!(cmd.env, env, "runs with the login environment it is given");
}

#[test]
fn own_container_by_name_or_compose_labels() {
    let by_compose = docker::Container {
        id: "eee555".into(),
        name: "example-db-1".into(),
        image: "example/db:1".into(),
        ports: vec![7724],
        compose_project: Some("example".into()),
        compose_service: Some("db".into()),
        compose_working_dir: Some(PathBuf::from("/made/up/example")),
        compose_config_files: vec![],
    };
    let plain = docker::Container {
        id: "fff666".into(),
        name: "example-cache".into(),
        image: "example/cache:1".into(),
        ports: vec![7725],
        compose_project: None,
        compose_service: None,
        compose_working_dir: None,
        compose_config_files: vec![],
    };

    // By name.
    assert!(docker::owns(&Target::Name("example-cache".into()), &plain));
    assert!(!docker::owns(
        &Target::Name("example-cache".into()),
        &by_compose
    ));

    // By compose labels: the service and the folder of the compose file.
    let compose = |file: &str, service: &str| Target::Compose {
        file: PathBuf::from(file),
        service: service.into(),
    };
    assert!(docker::owns(
        &compose("/made/up/example/compose.yaml", "db"),
        &by_compose
    ));
    assert!(!docker::owns(
        &compose("/made/up/example/compose.yaml", "web"),
        &by_compose
    ));
    assert!(!docker::owns(
        &compose("/made/up/other/compose.yaml", "db"),
        &by_compose
    ));
    assert!(!docker::owns(
        &compose("/made/up/example/compose.yaml", "db"),
        &plain
    ));
}

#[test]
fn compose_owns_by_config_file_when_two_files_share_a_folder() {
    // Two compose projects in one folder, both with a service "web".
    let container = |id: &str, file: &str| docker::Container {
        id: id.into(),
        name: format!("example-{id}-web-1"),
        image: "example/web:1".into(),
        ports: vec![7724],
        compose_project: Some(format!("example-{id}")),
        compose_service: Some("web".into()),
        compose_working_dir: Some(PathBuf::from("/made/up/example")),
        compose_config_files: vec![PathBuf::from(file)],
    };
    let main = container("main", "/made/up/example/compose.yaml");
    let dev = container("dev", "/made/up/example/compose.dev.yaml");
    let target = Target::Compose {
        file: PathBuf::from("/made/up/example/compose.yaml"),
        service: "web".into(),
    };
    assert!(docker::owns(&target, &main));
    assert!(
        !docker::owns(&target, &dev),
        "same folder and service, other file"
    );
}

#[test]
fn compose_args_keep_non_utf8_paths() {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let file = Path::new(std::ffi::OsStr::from_bytes(b"/made/up/\xff/compose.yaml"));
        let cmd = docker::compose_up_command(file, "web", Path::new("/made/up"), &BTreeMap::new());
        assert_eq!(cmd.args[2], file.as_os_str());
    }
    #[cfg(not(unix))]
    skip(
        "compose_args_keep_non_utf8_paths",
        "non-UTF-8 paths are a Unix case",
    );
}

/// Canary for the version handling. bollard 0.21 drops its `/v1.53` prefix
/// (it joins the prefixed URL with an absolute path), so requests go out
/// unversioned and every engine answers them in its own newest version; that
/// is why Docker 27 (API 1.47) works today. If a future bollard starts sending
/// versioned paths, this test goes red, and from then on
/// `old_engine_api_version_is_negotiated` is the real guard for old engines.
#[tokio::test]
async fn bollard_sends_unversioned_paths() {
    let address = fresh_address("paths");
    let engine = FakeEngine::new(serde_json::json!([]));
    engine.set_logs("example-paths", vec![(1, b"line\n" as &[u8])]);
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);
    let mut watch = spawn_watch(d.clone());
    next_matching(&mut watch, "engine available", |l| l.available).await;
    wait_subscribed(&engine).await;
    let _ = timeout(WAIT, d.logs("example-paths").collect::<Vec<_>>()).await;
    let _ = timeout(WAIT, d.stop("example-paths")).await;

    let paths = engine.requested_paths();
    for expected in [
        "/_ping",
        "/version",
        "/containers/json",
        "/events",
        "/containers/example-paths/logs",
    ] {
        assert!(
            paths.iter().any(|p| p == expected),
            "{expected} not requested: {paths:?}"
        );
    }
    let versioned: Vec<&String> = paths
        .iter()
        .filter(|p| {
            p.strip_prefix("/v")
                .and_then(|r| r.split_once('/'))
                .is_some_and(|(v, _)| {
                    v.contains('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.')
                })
        })
        .collect();
    assert!(
        versioned.is_empty(),
        "bollard now sends versioned paths: {versioned:?}"
    );
}

/// Docker 27 speaks API 1.47 and refuses newer versioned paths with 400. With
/// today's bollard this passes even without version negotiation, because
/// paths are unversioned (see `bollard_sends_unversioned_paths`); once that
/// canary turns red, this test is what keeps old engines working.
#[tokio::test]
async fn old_engine_api_version_is_negotiated() {
    // Docker 27 speaks API 1.47 and refuses newer versioned paths with 400.
    let address = fresh_address("oldapi");
    let engine = FakeEngine::new(serde_json::json!([container_json(
        "a47",
        "example-old",
        7723
    )]))
    .with_max_api(1, 47);
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None);
    let list = timeout(WAIT, d.containers()).await.unwrap();
    assert_eq!(list.len(), 1, "{:?}", d.state());
    assert_eq!(d.state(), DockerState::Available);
    assert_eq!(timeout(WAIT, d.check()).await.unwrap(), Ok(()));
}

#[tokio::test]
async fn rename_event_relists_with_the_new_name() {
    let address = fresh_address("rename");
    let engine = FakeEngine::new(serde_json::json!([container_json(
        "r1",
        "example-old-name",
        7723
    )]));
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);
    let mut watch = spawn_watch(d.clone());
    next_matching(&mut watch, "engine available", |l| l.available).await;
    wait_subscribed(&engine).await;

    engine.set_containers(serde_json::json!([container_json(
        "r1",
        "example-new-name",
        7723
    )]));
    engine.emit(serde_json::json!({
        "Type": "container", "Action": "rename",
        "Actor": { "ID": "r1", "Attributes": { "name": "example-new-name", "oldName": "/example-old-name" } }
    }));
    let after = next_matching(&mut watch, "relist after rename", |l| {
        l.containers.iter().any(|c| c.name == "example-new-name")
    })
    .await;
    assert!(!after
        .containers
        .iter()
        .any(|c| c.name == "example-old-name"));
}

#[tokio::test]
async fn silent_engine_is_noticed_by_the_watchdog() {
    let address = fresh_address("silent");
    let engine = FakeEngine::new(serde_json::json!([container_json("s1", "example-s", 7723)]));
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None)
        .with_retry(RETRY)
        .with_watchdog(Duration::from_millis(200));
    let mut watch = spawn_watch(d.clone());
    next_matching(&mut watch, "engine available", |l| l.available).await;
    wait_subscribed(&engine).await;
    let lists = engine.list_requests();

    // The engine stops answering but keeps every connection open.
    engine.freeze(true);
    next_matching(&mut watch, "silence noticed", |l| !l.available).await;

    engine.freeze(false);
    let back = next_matching(&mut watch, "engine back", |l| l.available).await;
    assert_eq!(back.containers.len(), 1);
    assert!(engine.list_requests() > lists, "reconnecting lists again");
}

#[tokio::test]
async fn burst_of_events_is_listed_once() {
    let address = fresh_address("burst");
    let engine = FakeEngine::new(serde_json::json!([]));
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None).with_retry(RETRY);
    let mut watch = spawn_watch(d.clone());
    next_matching(&mut watch, "engine available", |l| l.available).await;
    wait_subscribed(&engine).await;
    let before = engine.list_requests();

    engine.set_containers(serde_json::json!([container_json("b1", "example-b", 7723)]));
    for action in ["destroy", "start", "die", "start", "stop", "start"] {
        engine.emit(
            serde_json::json!({ "Type": "container", "Action": action, "Actor": { "ID": "b1" } }),
        );
    }
    next_matching(&mut watch, "relist after the burst", |l| {
        l.containers.len() == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let relists = engine.list_requests() - before;
    assert!(
        relists < 6,
        "six queued events coalesce, got {relists} lists"
    );
}

#[tokio::test]
async fn logs_keep_stdout_and_stderr_apart_and_flush_the_tail() {
    let address = fresh_address("logs");
    let engine = FakeEngine::new(serde_json::json!([]));
    engine.set_logs(
        "example-logs",
        vec![
            (1, b"out-1\nout-" as &[u8]),
            (2, b"err-1\n"),
            (1, b"2\n"),
            (2, b"err-tail-without-newline"),
        ],
    );
    let _server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None);
    let lines: Vec<String> = timeout(WAIT, d.logs("example-logs").collect::<Vec<_>>())
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.expect("log line"))
        .collect();
    assert_eq!(
        lines,
        vec!["out-1", "err-1", "out-2", "err-tail-without-newline"]
    );
}

#[tokio::test]
async fn stream_errors_are_items_and_transport_errors_mark_unavailable() {
    let address = fresh_address("streams");
    let engine = FakeEngine::new(serde_json::json!([]));
    let server = serve(engine.clone(), &address);
    let d = Docker::from_env(env_with_host(&address.host), None);
    assert!(d.ping().await);

    // The engine answers "no such container": an error item, Docker stays available.
    let first = timeout(WAIT, Box::pin(d.logs("porter-test-none")).next())
        .await
        .unwrap();
    assert!(matches!(first, Some(Err(_))), "{first:?}");
    let stats = timeout(WAIT, Box::pin(d.stats("porter-test-none")).next())
        .await
        .unwrap();
    assert!(matches!(stats, Some(Err(_))), "{stats:?}");
    assert_eq!(d.state(), DockerState::Available);

    // The engine is gone: an error item, and Docker is unavailable.
    server.stop();
    let gone = timeout(WAIT, Box::pin(d.logs("porter-test-none")).next())
        .await
        .unwrap();
    assert!(matches!(gone, Some(Err(_))), "{gone:?}");
    assert!(!d.state().is_available());
}

#[cfg(unix)]
#[tokio::test]
async fn compose_failure_names_the_error_line() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("compose-stub");
    let stub = dir.0.join("docker");
    std::fs::write(
        &stub,
        "#!/bin/sh\necho ' web Pulling' >&2\necho 'Error response from daemon: pull access denied for example/web' >&2\necho ' trailing noise' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), dir.0.display().to_string());
    let d = Docker::from_env(env_with_host("unix:///made/up/none.sock"), None);
    let err = d
        .compose_up(&dir.0.join("compose.yaml"), "web", &dir.0, &env)
        .await
        .unwrap_err();
    assert!(
        err.contains("Error response from daemon: pull access denied for example/web"),
        "{err}"
    );
}

#[cfg(not(unix))]
#[test]
fn compose_failure_names_the_error_line() {
    skip(
        "compose_failure_names_the_error_line",
        "the stub `docker` is a shell script",
    );
}

/// Waits until the watch stream holds an `/events` subscription.
async fn wait_subscribed(engine: &FakeEngine) {
    timeout(WAIT, async {
        while engine.event_subscribers() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("event subscription");
}

/// A temporary folder removed when the test ends, even on failure.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(unique(tag));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir.canonicalize().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ── Live tests against the real engine ──────────────────────────────────────

/// Says why a live test is skipped. Written to stderr directly: libtest
/// captures `eprintln!` of passing tests, and a skip must never be a silent
/// green (spec §10).
fn skip(test: &str, reason: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "SKIPPED {test}: {reason}");
}

/// The real engine, or why the live test is skipped. Only an engine that
/// cannot be reached is a skip; an engine that answers with an error (an API
/// version it refuses, for example) fails the test.
async fn live_engine(test: &str, need_linux: bool) -> Option<Docker> {
    let d = Docker::connect();
    match d.check().await {
        Ok(()) => {}
        Err(DockerError::Unreachable(reason)) => {
            skip(test, &reason);
            return None;
        }
        Err(DockerError::Refused(reason)) => panic!("the engine answered with an error: {reason}"),
    }
    if need_linux {
        let os = d.os_type().await.unwrap_or_default();
        if os != "linux" {
            skip(
                test,
                &format!("the engine runs {os:?} containers, the test image is Linux-only"),
            );
            return None;
        }
    }
    Some(d)
}

/// Removes a test container even when the test fails.
struct Cleanup(Vec<String>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for args in &self.0 {
            let args: Vec<&str> = args.split('\u{1f}').collect();
            let _ = Command::new("docker").args(&args).output();
        }
    }
}

fn unique(tag: &str) -> String {
    format!(
        "porter-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    )
}

fn docker_cli(args: &[&str]) -> std::process::Output {
    Command::new("docker")
        .args(args)
        .output()
        .expect("run docker")
}

#[tokio::test]
async fn live_engine_answers_on_the_default_endpoint() {
    // On windows-latest this goes through the named pipe.
    let Some(d) = live_engine("live_engine_answers_on_the_default_endpoint", false).await else {
        return;
    };
    let _ = d.containers().await;
    assert_eq!(d.state(), DockerState::Available);
}

#[tokio::test]
async fn live_container_seen_with_port_events_stats_and_logs() {
    let test = "live_container_seen_with_port_events_stats_and_logs";
    let Some(d) = live_engine(test, true).await else {
        return;
    };
    let name = unique("live");
    let _cleanup = Cleanup(vec![format!("rm\u{1f}-f\u{1f}{name}")]);
    let mut watch = spawn_watch(d.clone());
    next_matching(&mut watch, "engine available", |l| l.available).await;

    let out = docker_cli(&[
        "run",
        "-d",
        "--name",
        &name,
        "-p",
        "127.0.0.1:7723:8080",
        "busybox:1.36",
        "sh",
        "-c",
        "echo porter-test-hello; exec httpd -f -p 8080",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let seen = next_matching(&mut watch, "test container listed", |l| {
        l.containers.iter().any(|c| c.name == name)
    })
    .await;
    let c = seen.containers.iter().find(|c| c.name == name).unwrap();
    assert_eq!(c.ports, vec![7723]);
    assert!(docker::owns(&Target::Name(name.clone()), c));

    let mut logs = Box::pin(d.logs(&name));
    let line = timeout(WAIT, logs.next())
        .await
        .unwrap()
        .expect("a log line")
        .expect("no log error");
    assert_eq!(line, "porter-test-hello");

    let mut stats = Box::pin(d.stats(&name));
    let sample = timeout(Duration::from_secs(30), stats.next())
        .await
        .unwrap()
        .expect("a stats sample")
        .expect("no stats error");
    assert!(sample.rss > 0, "{sample:?}");

    d.stop(&name).await.expect("stop");
    next_matching(&mut watch, "test container gone", |l| {
        !l.containers.iter().any(|c| c.name == name)
    })
    .await;
}

#[tokio::test]
async fn live_log_follow_after_a_tail_loses_and_repeats_nothing() {
    // The real engine's timestamp format and `since` (POR-35): a container
    // that prints a numbered line every 50 ms; the lines printed between
    // the tail and the follow must come once, and the tail's must not.
    let test = "live_log_follow_after_a_tail_loses_and_repeats_nothing";
    let Some(d) = live_engine(test, true).await else {
        return;
    };
    let name = unique("livelog");
    let _cleanup = Cleanup(vec![format!("rm\u{1f}-f\u{1f}{name}")]);
    let out = docker_cli(&[
        "run",
        "-d",
        "--name",
        &name,
        "busybox:1.36",
        "sh",
        "-c",
        "i=0; while true; do echo n-$i; i=$((i+1)); sleep 0.05; done",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let number = |text: &str| -> u64 {
        text.strip_prefix("n-")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("a numbered line without a timestamp: {text:?}"))
    };
    let mut tail = Vec::new();
    for _ in 0..100 {
        tail = timeout(WAIT, d.log_tail_stamped(&name, 1000).collect::<Vec<_>>())
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.expect("no log error"))
            .collect();
        if tail.len() >= 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(tail.len() >= 5, "{tail:?}");
    assert!(tail.iter().all(|l| l.at.is_some()), "{tail:?}");
    let last = number(&tail.last().unwrap().text);
    let start = docker::LogStart::after_tail(&tail, 1000);
    assert!(matches!(start, docker::LogStart::After(_)), "{start:?}");
    // The container prints about ten lines before the follow opens.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut follow = Box::pin(d.log_follow(&name, start));
    let mut got = Vec::new();
    while got.last().is_none_or(|&n| n < last + 20) {
        let text = timeout(WAIT, follow.next())
            .await
            .expect("a new line in time")
            .expect("the follow goes on")
            .expect("no log error");
        got.push(number(&text));
    }
    let want: Vec<u64> = (last + 1..=last + 20).collect();
    assert_eq!(got, want, "after n-{last}: none lost, none twice");
}

#[tokio::test]
async fn live_long_lines_lose_every_timestamp() {
    // A line over 16 KB is stamped again after every 16 KB, in a TTY
    // container's raw stream as in a multiplexed one; none of the stamps
    // may reach the text (POR-35 review S1).
    let test = "live_long_lines_lose_every_timestamp";
    let Some(d) = live_engine(test, true).await else {
        return;
    };
    for tty in [true, false] {
        let name = unique(if tty { "livetty" } else { "livemux" });
        let _cleanup = Cleanup(vec![format!("rm\u{1f}-f\u{1f}{name}")]);
        let mut args = vec!["run", "-d", "--name", &name];
        if tty {
            args.push("-t");
        }
        args.extend([
            "busybox:1.36",
            "sh",
            "-c",
            "head -c 40000 /dev/zero | tr '\\0' a; echo; echo end; exec sleep 3600",
        ]);
        let out = docker_cli(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut tail = Vec::new();
        for _ in 0..100 {
            tail = timeout(WAIT, d.log_tail_stamped(&name, 10).collect::<Vec<_>>())
                .await
                .unwrap()
                .into_iter()
                .map(|r| r.expect("no log error"))
                .collect();
            if tail.iter().any(|l| l.text == "end") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let texts: Vec<String> = tail
            .iter()
            .map(|l| {
                if l.text.len() > 40 {
                    format!("{}… ({} bytes)", &l.text[..40], l.text.len())
                } else {
                    l.text.clone()
                }
            })
            .collect();
        assert!(
            tail.len() == 2 && tail[0].text == "a".repeat(40000) && tail[1].text == "end",
            "tty={tty}: {texts:?}"
        );
        assert!(tail.iter().all(|l| l.at.is_some()), "tty={tty}");
    }
}

#[tokio::test]
async fn live_compose_up_d_recreates_a_removed_container() {
    let test = "live_compose_up_d_recreates_a_removed_container";
    let Some(d) = live_engine(test, true).await else {
        return;
    };
    if !docker_cli(&["compose", "version"]).status.success() {
        skip(test, "`docker compose` is not installed");
        return;
    }
    let tmp = TempDir::new("compose");
    let dir = tmp.0.clone();
    let file = dir.join("compose.yaml");
    std::fs::write(
        &file,
        "services:\n  web:\n    image: busybox:1.36\n    command: [\"httpd\", \"-f\", \"-p\", \"8080\"]\n    ports: [\"127.0.0.1:7724:8080\"]\n",
    )
    .unwrap();
    let _cleanup = Cleanup(vec![format!(
        "compose\u{1f}-f\u{1f}{}\u{1f}down\u{1f}--timeout\u{1f}1",
        file.display()
    )]);
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let target = Target::Compose {
        file: file.clone(),
        service: "web".into(),
    };

    d.compose_up(&file, "web", &dir, &env)
        .await
        .expect("compose up");
    let own = |list: &[docker::Container]| list.iter().find(|c| docker::owns(&target, c)).cloned();
    let first = own(&d.containers().await).expect("compose container is found by its labels");
    assert_eq!(first.ports, vec![7724]);
    assert!(
        first.compose_config_files.contains(&file),
        "compose lists the file it used: {:?}",
        first.compose_config_files
    );

    // `docker start` could not bring a removed container back; `up -d` can.
    assert!(docker_cli(&["rm", "-f", &first.id]).status.success());
    d.compose_up(&file, "web", &dir, &env)
        .await
        .expect("compose up again");
    let second = own(&d.containers().await).expect("container recreated");
    assert_ne!(second.id, first.id);
}
