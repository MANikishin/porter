//! Docker through the Engine API (spec §7.1, §10, table 11.1).
//!
//! Docker is never polled. [`Docker::watch`] lists containers once when the
//! engine answers and again after container events (events that follow
//! within 50 ms are coalesced into one list); while the engine is away it reports
//! `available: false` and retries quietly. A watchdog pings an event stream
//! that has been silent for a minute, so an engine that hangs without closing
//! its connection is noticed too. Every call that fails leaves the [`Docker`]
//! in [`DockerState::Unavailable`] with a reason instead of returning an error
//! the daemon would have to stop on.
//!
//! The endpoint is found the way the `docker` CLI finds it: `DOCKER_HOST`,
//! then the docker context (`DOCKER_CONTEXT` or `currentContext` in the docker
//! config — OrbStack, Colima and Docker Desktop all use one), then the platform
//! default: `/var/run/docker.sock`, or the named pipe `//./pipe/docker_engine`
//! on Windows. TLS endpoints are refused with a clear reason.
//!
//! Client: the `bollard` crate (see `docs/architecture/c4-code.md`, "v2").

use std::collections::{BTreeMap, HashMap};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bollard::query_parameters::{
    EventsOptions, ListContainersOptions, LogsOptions, StartContainerOptions, StatsOptions,
    StopContainerOptions,
};
use futures_util::{Stream, StreamExt};
use sha2::{Digest, Sha256};

use crate::strings;

/// Default endpoint when neither `DOCKER_HOST` nor a docker context says otherwise.
#[cfg(windows)]
pub const DEFAULT_ENDPOINT: &str = "npipe:////./pipe/docker_engine";
/// Default endpoint when neither `DOCKER_HOST` nor a docker context says otherwise.
#[cfg(not(windows))]
pub const DEFAULT_ENDPOINT: &str = "unix:///var/run/docker.sock";

/// How long to wait before asking an absent engine again. Connecting to a
/// missing socket fails at once, so this costs nothing measurable.
pub const DEFAULT_RETRY: Duration = Duration::from_secs(5);

/// How long an open event stream may stay silent before the engine is pinged.
pub const DEFAULT_WATCHDOG: Duration = Duration::from_secs(60);

/// How long [`Docker::watch`] waits for more events before it lists.
const COALESCE: Duration = Duration::from_millis(50);

/// How long a ping may take before the engine counts as gone.
const PING_TIMEOUT: Duration = Duration::from_secs(5);

/// Seconds a request may wait for the engine's response headers. Streams
/// (events, logs, stats) are not cut by it.
const REQUEST_TIMEOUT_SECS: u64 = 60;

/// Seconds `stop` gives a container before the engine kills it (Docker's
/// default). The request timeout must outlast it with a margin.
const STOP_GRACE_SECS: i32 = 10;
const _: () = assert!(REQUEST_TIMEOUT_SECS as i32 > STOP_GRACE_SECS + 30);

/// How long `docker compose up -d` may run. A first run may pull images, so
/// this is generous; T9 revisits it with the supervisor's start timeout.
pub const COMPOSE_TIMEOUT: Duration = Duration::from_secs(600);

/// Container events that change what runs, under which name, or whether it
/// can serve: each one triggers a relist.
const EVENTS: [&str; 7] = [
    "start", "die", "stop", "destroy", "rename", "pause", "unpause",
];

/// Compose labels set by `docker compose` on every container it creates.
const LABEL_PROJECT: &str = "com.docker.compose.project";
const LABEL_SERVICE: &str = "com.docker.compose.service";
const LABEL_WORKING_DIR: &str = "com.docker.compose.project.working_dir";
const LABEL_CONFIG_FILES: &str = "com.docker.compose.project.config_files";

/// The engine's raw event stream.
type EventStream<'a> = futures_util::stream::BoxStream<
    'a,
    Result<bollard::models::EventMessage, bollard::errors::Error>,
>;

/// A Docker endpoint as a `DOCKER_HOST` URL: `unix://…`, `npipe://…` or `tcp://…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint(String);

impl Endpoint {
    pub fn new(host: impl Into<String>) -> Endpoint {
        Endpoint(host.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether the engine answered the last call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerState {
    Available,
    /// `reason` starts with "docker unavailable" and is shown to the user.
    Unavailable {
        reason: String,
    },
}

impl DockerState {
    pub fn is_available(&self) -> bool {
        matches!(self, DockerState::Available)
    }
}

/// Why [`Docker::check`] failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerError {
    /// Nothing answered: no socket, refused connection, timeout, bad endpoint.
    Unreachable(String),
    /// The engine answered with an error status (for example an API version
    /// it does not speak).
    Refused(String),
}

impl DockerError {
    pub fn reason(&self) -> &str {
        match self {
            DockerError::Unreachable(r) | DockerError::Refused(r) => r,
        }
    }
}

/// A running container with its published host ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    /// Without the leading `/` the engine puts in front of names.
    pub name: String,
    /// The image it runs (`example/web:1`), shown for containers outside the registry.
    pub image: String,
    /// Published host ports, sorted, each once (IPv4 and IPv6 bindings merge).
    pub ports: Vec<u16>,
    pub compose_project: Option<String>,
    pub compose_service: Option<String>,
    /// The folder `docker compose` ran in: the folder of the first `-f` file.
    pub compose_working_dir: Option<PathBuf>,
    /// The compose files the project was started from, as compose recorded them.
    pub compose_config_files: Vec<PathBuf>,
}

/// One answer of [`Docker::watch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerList {
    pub available: bool,
    pub containers: Vec<Container>,
}

/// How a `docker` service of the registry names its container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `container: <name>`.
    Name(String),
    /// `compose: { file, service }`, with `file` already absolute.
    Compose { file: PathBuf, service: String },
}

/// One sample of a container's resource use.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// Percent of one core; 0 for the first sample of a stream.
    pub cpu: f32,
    /// Memory in use, bytes, without the inactive page cache.
    pub rss: u64,
}

/// What [`compose_up_command`] would run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeCommand {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Set on top of the daemon's own environment.
    pub env: BTreeMap<String, String>,
}

/// What [`Docker::events`] yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The engine answers and events are being received.
    Connected,
    /// A container started, died, stopped, was removed, renamed, paused or unpaused.
    Container { action: String, id: String },
    /// The engine stopped answering; [`Docker::events`] keeps retrying.
    Disconnected { reason: String },
}

/// The Docker Engine API, or the reason it cannot be reached. Clones share
/// one client and one state.
#[derive(Clone)]
pub struct Docker {
    endpoint: Result<Endpoint, String>,
    /// Created, and its API version negotiated, on the first call that finds
    /// the engine, and again after every reconnect — never in `connect`:
    /// bollard refuses to create a Unix-socket client while the socket file
    /// is missing, so a client made before Docker started would stay broken
    /// for the life of the daemon (Review Focus 5).
    client: Arc<Mutex<Option<bollard::Docker>>>,
    state: Arc<Mutex<DockerState>>,
    retry: Duration,
    watchdog: Duration,
}

impl Docker {
    /// The engine named by the process environment. Never fails: an unknown
    /// or absent engine is a [`DockerState::Unavailable`].
    pub fn connect() -> Docker {
        Docker::from_env(|key| std::env::var_os(key), std::env::home_dir())
    }

    /// The pure core of [`Docker::connect`]: `var` reads an environment
    /// variable, `home` is the user's home folder.
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>, home: Option<PathBuf>) -> Docker {
        Docker::with_endpoint(resolve_endpoint(&var, home.as_deref()))
    }

    /// A client for an endpoint resolved elsewhere.
    pub fn with_endpoint(endpoint: Result<Endpoint, String>) -> Docker {
        let reason = match &endpoint {
            Ok(_) => strings::DOCKER_NOT_CHECKED.to_string(),
            Err(err) => strings::docker_endpoint_unknown(err),
        };
        Docker {
            endpoint,
            client: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(DockerState::Unavailable { reason })),
            retry: DEFAULT_RETRY,
            watchdog: DEFAULT_WATCHDOG,
        }
    }

    /// How long [`Docker::events`] and [`Docker::watch`] wait between attempts
    /// while the engine is away.
    pub fn with_retry(mut self, every: Duration) -> Docker {
        self.retry = every;
        self
    }

    /// How long an event stream may stay silent before the engine is pinged.
    pub fn with_watchdog(mut self, after: Duration) -> Docker {
        self.watchdog = after;
        self
    }

    /// The endpoint in use, if it could be worked out.
    pub fn endpoint(&self) -> Option<&Endpoint> {
        self.endpoint.as_ref().ok()
    }

    /// The outcome of the last call to the engine.
    pub fn state(&self) -> DockerState {
        self.state.lock().unwrap().clone()
    }

    fn set_state(&self, state: DockerState) {
        *self.state.lock().unwrap() = state;
    }

    fn unavailable_reason(&self, error: &str) -> String {
        match &self.endpoint {
            Ok(e) => strings::docker_unavailable(e.as_str(), error),
            Err(err) => strings::docker_endpoint_unknown(err),
        }
    }

    fn mark_unavailable(&self, error: &str) -> String {
        let reason = self.unavailable_reason(error);
        self.set_state(DockerState::Unavailable {
            reason: reason.clone(),
        });
        reason
    }

    /// Drops the client, so the next call creates it and negotiates again.
    fn forget_client(&self) {
        *self.client.lock().unwrap() = None;
    }

    /// The client, created and version-negotiated now if there is none yet.
    async fn client(&self) -> Result<bollard::Docker, DockerError> {
        let endpoint = match &self.endpoint {
            Ok(e) => e,
            Err(err) => {
                let reason = strings::docker_endpoint_unknown(err);
                self.set_state(DockerState::Unavailable {
                    reason: reason.clone(),
                });
                return Err(DockerError::Unreachable(reason));
            }
        };
        if let Some(client) = self.client.lock().unwrap().as_ref() {
            return Ok(client.clone());
        }
        let fresh = open_client(endpoint)
            .map_err(|err| DockerError::Unreachable(self.mark_unavailable(&err)))?;
        // bollard sends its newest API version; an older engine (Docker 28
        // and earlier) may refuse it. Ask the engine and step down if needed.
        let negotiated = match fresh.negotiate_version().await {
            Ok(client) => client,
            Err(e) => return Err(self.fail(&e)),
        };
        *self.client.lock().unwrap() = Some(negotiated.clone());
        Ok(negotiated)
    }

    /// Records a failed call that leaves the engine unusable.
    fn fail(&self, e: &bollard::errors::Error) -> DockerError {
        let reason = self.mark_unavailable(&e.to_string());
        if is_engine_answer(e) {
            DockerError::Refused(reason)
        } else {
            DockerError::Unreachable(reason)
        }
    }

    /// Records a failed call on one container: an engine that answered with
    /// an error ("no such container") is still available.
    fn fail_on_container(&self, e: &bollard::errors::Error) -> String {
        if is_engine_answer(e) {
            self.set_state(DockerState::Available);
            e.to_string()
        } else {
            self.mark_unavailable(&e.to_string())
        }
    }

    /// Asks the engine whether it is there and speaks a version Porter can use.
    pub async fn check(&self) -> Result<(), DockerError> {
        let client = self.client().await?;
        match client.ping().await {
            Ok(_) => {
                self.set_state(DockerState::Available);
                Ok(())
            }
            Err(e) => Err(self.fail(&e)),
        }
    }

    /// [`Docker::check`] as a yes / no.
    pub async fn ping(&self) -> bool {
        self.check().await.is_ok()
    }

    /// [`Docker::check`] that gives up after `limit`: a hung engine is gone.
    async fn check_within(&self, limit: Duration) -> Result<(), DockerError> {
        match tokio::time::timeout(limit, self.check()).await {
            Ok(result) => result,
            Err(_) => Err(DockerError::Unreachable(
                self.mark_unavailable("no answer to ping"),
            )),
        }
    }

    /// `linux` or `windows`: which containers the engine runs.
    pub async fn os_type(&self) -> Option<String> {
        let client = self.client().await.ok()?;
        match client.version().await {
            Ok(v) => {
                self.set_state(DockerState::Available);
                v.os
            }
            Err(e) => {
                self.fail(&e);
                None
            }
        }
    }

    /// Running containers. Empty when the engine is unavailable; see [`Docker::state`].
    pub async fn containers(&self) -> Vec<Container> {
        let Ok(client) = self.client().await else {
            return Vec::new();
        };
        match client
            .list_containers(Some(ListContainersOptions::default()))
            .await
        {
            Ok(list) => {
                self.set_state(DockerState::Available);
                list.into_iter().map(container_from_summary).collect()
            }
            Err(e) => {
                self.fail(&e);
                Vec::new()
            }
        }
    }

    /// Container events, reconnecting forever: [`Event::Connected`] each time
    /// the engine is reached, [`Event::Disconnected`] once per outage.
    pub fn events(&self) -> impl Stream<Item = Event> + '_ {
        enum Phase<S> {
            Connect { reported_down: bool },
            Wait,
            Listen(S),
        }
        futures_util::stream::unfold(
            Phase::<EventStream<'_>>::Connect {
                reported_down: false,
            },
            move |mut phase| async move {
                loop {
                    match phase {
                        Phase::Wait => {
                            tokio::time::sleep(self.retry).await;
                            phase = Phase::Connect {
                                reported_down: true,
                            };
                        }
                        Phase::Connect { reported_down } => {
                            let reached = self.check_within(PING_TIMEOUT).await;
                            let client = match reached {
                                Ok(()) => self.client().await,
                                Err(e) => Err(e),
                            };
                            match client {
                                Ok(client) => {
                                    // Events since one second before now:
                                    // whatever happens while the caller lists
                                    // is replayed.
                                    let since = SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .map(|d| d.as_secs().saturating_sub(1))
                                        .unwrap_or(0);
                                    let stream = client.events(Some(events_options(since))).boxed();
                                    return Some((Event::Connected, Phase::Listen(stream)));
                                }
                                Err(e) if !reported_down => {
                                    self.forget_client();
                                    let reason = e.reason().to_string();
                                    return Some((Event::Disconnected { reason }, Phase::Wait));
                                }
                                Err(_) => {
                                    self.forget_client();
                                    phase = Phase::Wait;
                                }
                            }
                        }
                        Phase::Listen(mut stream) => {
                            let next = tokio::select! {
                                item = stream.next() => Some(item),
                                _ = tokio::time::sleep(self.watchdog) => None,
                            };
                            let reason = match next {
                                Some(Some(Ok(msg))) => {
                                    let action = msg.action.unwrap_or_default();
                                    let id = msg.actor.and_then(|a| a.id).unwrap_or_default();
                                    return Some((
                                        Event::Container { action, id },
                                        Phase::Listen(stream),
                                    ));
                                }
                                // Silent for a while: is the engine still there?
                                None => {
                                    match self.check_within(self.watchdog.min(PING_TIMEOUT)).await {
                                        Ok(()) => {
                                            phase = Phase::Listen(stream);
                                            continue;
                                        }
                                        Err(e) => e.reason().to_string(),
                                    }
                                }
                                Some(Some(Err(e))) => self.mark_unavailable(&e.to_string()),
                                Some(None) => self.mark_unavailable("event stream closed"),
                            };
                            self.forget_client();
                            return Some((Event::Disconnected { reason }, Phase::Wait));
                        }
                    }
                }
            },
        )
    }

    /// The running containers: once when the engine is reached, again after
    /// container events, and `available: false` while it is away. Events that
    /// follow within 50 ms of each other are folded into one list.
    pub fn watch(&self) -> impl Stream<Item = ContainerList> + '_ {
        let events = Box::pin(self.events());
        futures_util::stream::unfold(events, move |mut events| async move {
            let mut last = events.next().await?;
            // Fold in the events that follow within a moment (a compose
            // restart sends several): one list for the lot.
            while !matches!(last, Event::Disconnected { .. }) {
                match tokio::time::timeout(COALESCE, events.next()).await {
                    Ok(Some(event)) => last = event,
                    Ok(None) | Err(_) => break,
                }
            }
            let list = match last {
                Event::Disconnected { .. } => ContainerList {
                    available: false,
                    containers: Vec::new(),
                },
                Event::Connected | Event::Container { .. } => {
                    let containers = self.containers().await;
                    ContainerList {
                        available: self.state().is_available(),
                        containers,
                    }
                }
            };
            Some((list, events))
        })
    }

    /// `docker compose -f <file> up -d <service>` with the login environment
    /// `env` (table 11.1: `up -d` recreates a removed container, `docker start`
    /// does not). The engine API has no compose, so this runs the CLI.
    pub async fn compose_up(
        &self,
        file: &Path,
        service: &str,
        cwd: &Path,
        env: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let spec = compose_up_command(file, service, cwd, env);
        let mut cmd = super::spawn::quiet_async(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.cwd)
            .envs(&spec.env)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        let out = match tokio::time::timeout(COMPOSE_TIMEOUT, cmd.output()).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => return Err(strings::compose_failed(&e.to_string())),
            Err(_) => {
                let limit = format!("timed out after {} s", COMPOSE_TIMEOUT.as_secs());
                return Err(strings::compose_failed(&limit));
            }
        };
        if out.status.success() {
            return Ok(());
        }
        Err(strings::compose_failed(&compose_error_detail(
            &String::from_utf8_lossy(&out.stderr),
            &String::from_utf8_lossy(&out.stdout),
        )))
    }

    /// Stops a container by id or name; succeeds once the engine says it stopped.
    pub async fn stop(&self, container: &str) -> Result<(), String> {
        let client = self.client().await.map_err(|e| e.reason().to_string())?;
        let options = StopContainerOptions {
            t: Some(STOP_GRACE_SECS),
            signal: None,
        };
        match client.stop_container(container, Some(options)).await {
            Ok(()) => {
                self.set_state(DockerState::Available);
                Ok(())
            }
            Err(e) => Err(self.fail_on_container(&e)),
        }
    }

    /// Starts a stopped container by id or name (a registry service with
    /// `container: <name>`; a compose service goes through
    /// [`Docker::compose_up`]). Starting one that runs already succeeds.
    pub async fn start(&self, container: &str) -> Result<(), String> {
        let client = self.client().await.map_err(|e| e.reason().to_string())?;
        match client
            .start_container(container, None::<StartContainerOptions>)
            .await
        {
            Ok(()) => {
                self.set_state(DockerState::Available);
                Ok(())
            }
            Err(e) => Err(self.fail_on_container(&e)),
        }
    }

    /// Resource use of a container, about one sample per second, until the
    /// stream is dropped. Open it only while somebody looks (spec §7.7).
    /// Errors are items; a transport error also marks Docker unavailable.
    pub fn stats(&self, container: &str) -> impl Stream<Item = Result<Stats, String>> + '_ {
        let name = container.to_string();
        futures_util::stream::once(self.client()).flat_map(move |client| match client {
            Ok(client) => client
                .stats(
                    &name,
                    Some(StatsOptions {
                        stream: true,
                        one_shot: false,
                    }),
                )
                .map(move |r| match r {
                    Ok(s) => {
                        self.set_state(DockerState::Available);
                        Ok(stats_from_response(&s))
                    }
                    Err(e) => Err(self.fail_on_container(&e)),
                })
                .boxed(),
            Err(e) => futures_util::stream::iter([Err(e.reason().to_string())]).boxed(),
        })
    }

    /// The container's output: the last 500 lines, then new lines as they
    /// come; stdout and stderr are split into lines separately. Open it only
    /// while the log is shown (spec §7.6). Errors are items.
    pub fn logs(&self, container: &str) -> impl Stream<Item = Result<String, String>> + '_ {
        self.logs_with(container, LogsQuery::new(true, "500", 0, false))
            .map(|r| r.map(|line| line.text))
    }

    /// The last `n` lines of the container's output, then the end: the
    /// stream does not follow, so a container that never pauses still ends
    /// it (T11 review B1).
    pub fn log_tail(
        &self,
        container: &str,
        n: usize,
    ) -> impl Stream<Item = Result<String, String>> + '_ {
        self.log_tail_stamped(container, n)
            .map(|r| r.map(|line| line.text))
    }

    /// [`Docker::log_tail`] with the engine's timestamp of each line, for
    /// [`LogStart::after_tail`]. The text has no timestamp in it.
    pub fn log_tail_stamped(
        &self,
        container: &str,
        n: usize,
    ) -> impl Stream<Item = Result<LogLine, String>> + '_ {
        self.logs_with(container, LogsQuery::new(false, &n.to_string(), 0, true))
    }

    /// The lines the container prints after a tail, until the stream is
    /// dropped: from where the tail ended (see [`LogStart`]), so a line
    /// printed between the tail and this request is not lost, and a line
    /// the tail sent is not sent again (POR-35).
    pub fn log_follow(
        &self,
        container: &str,
        start: LogStart,
    ) -> impl Stream<Item = Result<String, String>> + '_ {
        let (query, overlap) = match start {
            LogStart::New => (LogsQuery::new(true, "0", 0, true), None),
            LogStart::Backlog(n) => (LogsQuery::new(true, &n.to_string(), 0, true), None),
            LogStart::After(overlap) => {
                let tail = overlap.backlog.map_or("all".to_string(), |n| n.to_string());
                (
                    LogsQuery::new(true, &tail, overlap.since, true),
                    Some(overlap),
                )
            }
        };
        self.logs_with(container, query)
            .scan(overlap, |overlap, item| {
                let keep = match (&item, overlap.as_mut()) {
                    (Ok(line), Some(o)) => o.keep(line),
                    _ => true,
                };
                futures_util::future::ready(Some(keep.then(|| item.map(|line| line.text))))
            })
            .filter_map(futures_util::future::ready)
    }

    fn logs_with(
        &self,
        container: &str,
        query: LogsQuery,
    ) -> impl Stream<Item = Result<LogLine, String>> + '_ {
        let name = container.to_string();
        let LogsQuery {
            follow,
            tail,
            since,
            timestamps,
        } = query;
        let chunks =
            futures_util::stream::once(self.client()).flat_map(move |client| match client {
                Ok(client) => client
                    .logs(
                        &name,
                        Some(LogsOptions {
                            follow,
                            stdout: true,
                            stderr: true,
                            tail: tail.clone(),
                            since,
                            timestamps,
                            ..Default::default()
                        }),
                    )
                    .map(move |r| r.map_err(|e| self.fail_on_container(&e)))
                    .boxed(),
                Err(e) => futures_util::stream::iter([Err(e.reason().to_string())]).boxed(),
            });
        chunks
            .map(Some)
            .chain(futures_util::stream::iter([None]))
            .scan(LineSplitter::new(timestamps), |lines, chunk| {
                let out: Vec<Result<LogLine, String>> = match chunk {
                    Some(Ok(output)) => lines.push(output).into_iter().map(Ok).collect(),
                    Some(Err(e)) => vec![Err(e)],
                    None => lines.finish().into_iter().map(Ok).collect(),
                };
                futures_util::future::ready(Some(futures_util::stream::iter(out)))
            })
            .flatten()
    }
}

/// The parameters of one `/containers/<name>/logs` request.
struct LogsQuery {
    follow: bool,
    tail: String,
    /// Whole seconds since 1970; 0 = from the start.
    since: i32,
    timestamps: bool,
}

impl LogsQuery {
    fn new(follow: bool, tail: &str, since: i32, timestamps: bool) -> LogsQuery {
        LogsQuery {
            follow,
            tail: tail.to_string(),
            since,
            timestamps,
        }
    }
}

/// One line of a container's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// The engine's timestamp of the line, nanoseconds since 1970, when the
    /// request asked for timestamps and the line had one.
    pub at: Option<i128>,
    /// The line without its timestamp and line end.
    pub text: String,
}

/// Where a follow starts after a tail (POR-35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStart {
    /// From the second of the tail's newest line (`since`), dropping what
    /// the tail has sent already.
    After(Overlap),
    /// The tail was empty: either the log was, or the engine sent nothing
    /// before the tail's deadline. The follow sends up to this many lines of
    /// backlog first, which covers both.
    Backlog(usize),
    /// The tail had lines but no timestamps: new lines only, as before
    /// POR-35.
    New,
}

impl LogStart {
    /// Where to follow from after a tail of `n` lines that gave `tail`
    /// (oldest first; all of it or, if its deadline fired, the older part).
    pub fn after_tail(tail: &[LogLine], n: usize) -> LogStart {
        if tail.is_empty() {
            return LogStart::Backlog(n);
        }
        let Some(newest) = tail.iter().filter_map(|l| l.at).max() else {
            return LogStart::New;
        };
        // `since` takes whole seconds (bollard sends an i32, and API 1.47
        // engines take no fraction either): the follow starts at the
        // beginning of the newest line's second and sends that part of the
        // backlog again, which the overlap check drops. A time that does
        // not fit an i32 (past 2038) cannot be sent: the follow then sends
        // the last `n` lines instead, checked the same way.
        match i32::try_from(newest.div_euclid(1_000_000_000)) {
            Ok(since) if since > 0 => LogStart::After(Overlap::new(
                tail,
                since,
                None,
                i128::from(since) * 1_000_000_000,
            )),
            _ => LogStart::After(Overlap::new(tail, 0, Some(n), i128::MIN)),
        }
    }
}

/// The lines of a tail a follow from `since` sends again: each is dropped
/// once, matched by its exact timestamp and text, which tells two lines
/// apart even when they share a timestamp. Lines the follow sends from
/// before the tail's oldest line (the same second, older than the tail's
/// window) are dropped too. Once every tail line in the window has come
/// again, or a line stamped more than a second after the tail's newest one
/// has come, nothing more is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    since: i32,
    /// Set when `since` could not be used: the follow sends this backlog.
    backlog: Option<usize>,
    oldest: Option<i128>,
    newest: Option<i128>,
    left: HashMap<(i128, String), usize>,
    pending: usize,
}

/// How far a followed line may be stamped past the tail's newest line and
/// still be one the tail sent: stdout and stderr are stamped apart, so
/// their lines can reach the log slightly out of order.
const OVERLAP_SKEW_NS: i128 = 1_000_000_000;

impl Overlap {
    /// `from_ns`: the time from which the follow sends lines again.
    fn new(tail: &[LogLine], since: i32, backlog: Option<usize>, from_ns: i128) -> Overlap {
        let mut left: HashMap<(i128, String), usize> = HashMap::new();
        let mut pending = 0;
        for line in tail {
            if let Some(at) = line.at.filter(|&at| at >= from_ns) {
                *left.entry((at, line.text.clone())).or_default() += 1;
                pending += 1;
            }
        }
        Overlap {
            since,
            backlog,
            oldest: tail.iter().filter_map(|l| l.at).min(),
            newest: tail.iter().filter_map(|l| l.at).max(),
            left,
            pending,
        }
    }

    /// Whether a line of the follow is new.
    fn keep(&mut self, line: &LogLine) -> bool {
        if self.pending == 0 {
            return true;
        }
        let Some(at) = line.at else {
            return true;
        };
        // Past the tail: a tail line that has not come again never will
        // (rotated away, the container recreated, a part of a long line
        // sent whole), and a check left on would hide lines stamped earlier
        // after a backward clock step, for the life of the stream.
        if self
            .newest
            .is_some_and(|newest| at > newest + OVERLAP_SKEW_NS)
        {
            self.pending = 0;
            return true;
        }
        if self.oldest.is_some_and(|oldest| at < oldest) {
            return false;
        }
        match self.left.get_mut(&(at, line.text.clone())) {
            Some(count) if *count > 0 => {
                *count -= 1;
                self.pending -= 1;
                false
            }
            _ => true,
        }
    }
}

/// How much of a line the engine keeps in one message: a longer line comes
/// as several, each with its own timestamp.
const PARTIAL_MESSAGE: usize = 16 * 1024;

/// Splits stdout and stderr into lines separately, so a line half-written on
/// one stream is not glued to a line of the other. Lines are joined as bytes
/// and decoded once whole, so a character the engine cut in two survives.
///
/// With timestamps, the engine puts one before every message, and a line
/// over 16 KB comes as several messages. A line keeps the timestamp of its
/// first message and loses the others: in a multiplexed stream each message
/// is a frame of its own, so a timestamp is looked for at the start of each
/// frame and after each line end; a TTY container's raw stream has no frames
/// and may be cut anywhere, so its lines are taken whole and a timestamp is
/// looked for after every 16 KB of a line (POR-35 review S1).
struct LineSplitter {
    stamped: bool,
    /// A stamped raw TTY stream has been seen: its lines are taken whole.
    raw_tty: bool,
    stdout: Part,
    stderr: Part,
}

#[derive(Default)]
struct Part {
    bytes: Vec<u8>,
    at: Option<i128>,
}

impl Part {
    fn line(&mut self) -> LogLine {
        let bytes = std::mem::take(&mut self.bytes);
        let text = String::from_utf8_lossy(&bytes);
        LogLine {
            at: self.at.take(),
            text: text.trim_end_matches('\r').to_string(),
        }
    }
}

impl LineSplitter {
    fn new(stamped: bool) -> LineSplitter {
        LineSplitter {
            stamped,
            raw_tty: false,
            stdout: Part::default(),
            stderr: Part::default(),
        }
    }

    fn push(&mut self, output: bollard::container::LogOutput) -> Vec<LogLine> {
        if self.stamped && matches!(output, bollard::container::LogOutput::Console { .. }) {
            self.raw_tty = true;
        }
        let raw_tty = self.raw_tty;
        let part = match &output {
            bollard::container::LogOutput::StdErr { .. } => &mut self.stderr,
            _ => &mut self.stdout,
        };
        let chunk = output.into_bytes();
        let mut lines = Vec::new();
        if raw_tty {
            part.bytes.extend_from_slice(&chunk);
            while let Some(i) = part.bytes.iter().position(|&b| b == b'\n') {
                let rest = part.bytes.split_off(i + 1);
                let mut raw = std::mem::replace(&mut part.bytes, rest);
                raw.pop();
                lines.push(unstamp_tty_line(&raw));
            }
            return lines;
        }
        let mut rest: &[u8] = &chunk;
        while !rest.is_empty() {
            if self.stamped {
                if let Some((at, len)) = split_stamp(rest) {
                    if part.bytes.is_empty() {
                        part.at = Some(at);
                    }
                    rest = &rest[len..];
                }
            }
            match rest.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    part.bytes.extend_from_slice(&rest[..i]);
                    lines.push(part.line());
                    rest = &rest[i + 1..];
                }
                None => {
                    part.bytes.extend_from_slice(rest);
                    rest = &[];
                }
            }
        }
        lines
    }

    /// The unterminated tails, when the stream ends.
    fn finish(&mut self) -> Vec<LogLine> {
        let raw_tty = self.raw_tty;
        [&mut self.stdout, &mut self.stderr]
            .into_iter()
            .filter(|part| !part.bytes.is_empty())
            .map(|part| {
                if raw_tty {
                    unstamp_tty_line(&std::mem::take(&mut part.bytes))
                } else {
                    part.line()
                }
            })
            .collect()
    }
}

/// One whole line of a TTY container's raw stream with timestamps: the
/// first one is the line's, and the one after every 16 KB of text (a
/// message the engine split off) is dropped. Text that only looks like a
/// timestamp elsewhere stays.
fn unstamp_tty_line(raw: &[u8]) -> LogLine {
    let mut part = Part::default();
    let mut rest = raw;
    if let Some((at, len)) = split_stamp(rest) {
        part.at = Some(at);
        rest = &rest[len..];
    }
    while rest.len() > PARTIAL_MESSAGE {
        let (message, after) = rest.split_at(PARTIAL_MESSAGE);
        part.bytes.extend_from_slice(message);
        rest = match split_stamp(after) {
            Some((_, len)) => &after[len..],
            None => after,
        };
    }
    part.bytes.extend_from_slice(rest);
    part.line()
}

/// A leading engine timestamp (`2026-01-01T00:00:00.000001000Z `) as
/// nanoseconds since 1970, and its length with the space after it.
fn split_stamp(bytes: &[u8]) -> Option<(i128, usize)> {
    // Docker's form is 30 bytes; a zone offset makes it longer.
    let head = &bytes[..bytes.len().min(40)];
    let space = head.iter().position(|&b| b == b' ')?;
    let stamp = std::str::from_utf8(&head[..space]).ok()?;
    let at: jiff::Timestamp = stamp.parse().ok()?;
    Some((at.as_nanosecond(), space + 1))
}

/// Does this registry `docker` service own this container? By name; or by
/// the compose service label plus the compose file — the file must be one of
/// the project's `config_files`, and only when compose did not record them
/// does the folder of the file decide (v0.1's rule). So a second compose file
/// in the same folder, or any foreign container on the port, stays somebody
/// else's.
pub fn owns(target: &Target, container: &Container) -> bool {
    match target {
        Target::Name(name) => container.name == *name,
        Target::Compose { file, service } => {
            if container.compose_service.as_deref() != Some(service.as_str()) {
                return false;
            }
            if !container.compose_config_files.is_empty() {
                return container
                    .compose_config_files
                    .iter()
                    .any(|f| same_path(f, file));
            }
            match (file.parent(), container.compose_working_dir.as_deref()) {
                (Some(dir), Some(working)) => same_path(dir, working),
                _ => false,
            }
        }
    }
}

/// Equal as written, or equal after resolving symlinks (`/var` → `/private/var`).
fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

/// The command [`Docker::compose_up`] runs.
pub fn compose_up_command(
    file: &Path,
    service: &str,
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> ComposeCommand {
    let args: Vec<OsString> = [
        OsStr::new("compose"),
        OsStr::new("-f"),
        file.as_os_str(),
        OsStr::new("up"),
        OsStr::new("-d"),
        OsStr::new(service),
    ]
    .iter()
    .map(|a| a.to_os_string())
    .collect();
    ComposeCommand {
        program: "docker".into(),
        args,
        cwd: cwd.to_path_buf(),
        env: env.clone(),
    }
}

/// The line of compose's output worth showing: the first one that names an
/// error, otherwise the first three lines.
fn compose_error_detail(stderr: &str, stdout: &str) -> String {
    let text = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if let Some(line) = lines.iter().find(|l| {
        let low = l.to_lowercase();
        low.contains("error") || low.contains("unknown")
    }) {
        return line.to_string();
    }
    lines.into_iter().take(3).collect::<Vec<_>>().join(" / ")
}

/// Works out the endpoint the `docker` CLI would use: `DOCKER_HOST`, then the
/// docker context, then [`DEFAULT_ENDPOINT`]. `home` is the user's home
/// folder; the docker config lives in `DOCKER_CONFIG` or `~/.docker`. TLS
/// endpoints and an unreadable docker config are errors.
pub fn resolve_endpoint(
    var: &dyn Fn(&str) -> Option<OsString>,
    home: Option<&Path>,
) -> Result<Endpoint, String> {
    let set = |key: &str| {
        var(key)
            .filter(|v| !v.is_empty())
            .map(|v| v.to_string_lossy().into_owned())
    };
    if set("DOCKER_TLS_VERIFY").is_some() || set("DOCKER_CERT_PATH").is_some() {
        return Err(strings::DOCKER_TLS_UNSUPPORTED.into());
    }
    if let Some(host) = set("DOCKER_HOST") {
        return Ok(Endpoint(host));
    }
    let config_dir = set("DOCKER_CONFIG")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".docker")));
    let context = match set("DOCKER_CONTEXT") {
        Some(name) => Some(name),
        None => match &config_dir {
            Some(dir) => current_context(&dir.join("config.json"))?,
            None => None,
        },
    };
    let Some(name) = context.filter(|n| n != "default") else {
        return Ok(Endpoint(DEFAULT_ENDPOINT.into()));
    };
    let Some(dir) = config_dir else {
        return Err(strings::docker_context_not_found(&name));
    };
    let id = hex(&Sha256::digest(name.as_bytes()));
    let meta = std::fs::read_to_string(dir.join("contexts/meta").join(&id).join("meta.json"))
        .map_err(|_| strings::docker_context_not_found(&name))?;
    let json: serde_json::Value =
        serde_json::from_str(&meta).map_err(|_| strings::docker_context_not_found(&name))?;
    let docker = json.pointer("/Endpoints/docker");
    let skip_verify = docker
        .and_then(|d| d.get("SkipTLSVerify"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if skip_verify || dir.join("contexts/tls").join(&id).exists() {
        return Err(strings::DOCKER_TLS_UNSUPPORTED.into());
    }
    docker
        .and_then(|d| d.get("Host"))
        .and_then(|h| h.as_str())
        .filter(|h| !h.is_empty())
        .map(|h| Endpoint(h.to_string()))
        .ok_or_else(|| strings::docker_context_without_host(&name))
}

/// `currentContext` of a docker config file. A missing file means "no
/// context"; a file that cannot be read or parsed is an error.
fn current_context(config: &Path) -> Result<Option<String>, String> {
    let shown = config.display().to_string();
    let text = match std::fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(strings::docker_config_unreadable(&shown, &e.to_string())),
    };
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| strings::docker_config_unreadable(&shown, &e.to_string()))?;
    Ok(json
        .get("currentContext")
        .and_then(|c| c.as_str())
        .filter(|c| !c.is_empty())
        .map(str::to_string))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn open_client(endpoint: &Endpoint) -> Result<bollard::Docker, String> {
    let host = endpoint.as_str();
    let version = bollard::API_DEFAULT_VERSION;
    let client = if host.starts_with("tcp://") || host.starts_with("http://") {
        bollard::Docker::connect_with_http(host, REQUEST_TIMEOUT_SECS, version)
    } else {
        #[cfg(unix)]
        let local = host.starts_with("unix://");
        #[cfg(windows)]
        let local = host.starts_with("npipe://");
        if !local {
            return Err(format!("unsupported endpoint {host:?}"));
        }
        bollard::Docker::connect_with_local(host, REQUEST_TIMEOUT_SECS, version)
    };
    client.map_err(|e| e.to_string())
}

fn events_options(since: u64) -> EventsOptions {
    let mut filters = HashMap::new();
    filters.insert("type".to_string(), vec!["container".to_string()]);
    filters.insert(
        "event".to_string(),
        EVENTS.iter().map(|e| e.to_string()).collect(),
    );
    EventsOptions {
        since: Some(since.to_string()),
        until: None,
        filters: Some(filters),
    }
}

/// The engine answered, but with an error status (no such container, …).
fn is_engine_answer(e: &bollard::errors::Error) -> bool {
    matches!(e, bollard::errors::Error::DockerResponseServerError { .. })
}

fn container_from_summary(c: bollard::models::ContainerSummary) -> Container {
    let labels = c.labels.unwrap_or_default();
    let mut ports: Vec<u16> = c
        .ports
        .unwrap_or_default()
        .iter()
        .filter_map(|p| p.public_port)
        .collect();
    ports.sort_unstable();
    ports.dedup();
    let name = c
        .names
        .unwrap_or_default()
        .first()
        .map(|n| n.trim_start_matches('/').to_string())
        .unwrap_or_default();
    let compose_config_files = labels
        .get(LABEL_CONFIG_FILES)
        .map(|files| {
            files
                .split(',')
                .filter(|f| !f.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    Container {
        id: c.id.unwrap_or_default(),
        name,
        image: c.image.unwrap_or_default(),
        ports,
        compose_project: labels.get(LABEL_PROJECT).cloned(),
        compose_service: labels.get(LABEL_SERVICE).cloned(),
        compose_working_dir: labels.get(LABEL_WORKING_DIR).map(PathBuf::from),
        compose_config_files,
    }
}

fn stats_from_response(s: &bollard::models::ContainerStatsResponse) -> Stats {
    let total = |c: &Option<bollard::models::ContainerCpuStats>| {
        c.as_ref()
            .and_then(|c| c.cpu_usage.as_ref())
            .and_then(|u| u.total_usage)
    };
    let system = |c: &Option<bollard::models::ContainerCpuStats>| {
        c.as_ref().and_then(|c| c.system_cpu_usage)
    };
    // The first sample has no previous reading: report 0 rather than the
    // container's whole lifetime as if it were one second.
    let cpu = match (
        total(&s.cpu_stats),
        total(&s.precpu_stats),
        system(&s.cpu_stats),
        system(&s.precpu_stats),
    ) {
        (Some(now), Some(before), Some(sys_now), Some(sys_before)) if sys_now > sys_before => {
            let cpus = s
                .cpu_stats
                .as_ref()
                .and_then(|c| c.online_cpus)
                .unwrap_or(1)
                .max(1) as f64;
            (now.saturating_sub(before) as f64 / (sys_now - sys_before) as f64 * cpus * 100.0)
                as f32
        }
        _ => 0.0,
    };
    let rss = s
        .memory_stats
        .as_ref()
        .map(|m| {
            // Linux: usage minus the inactive page cache (cgroup v2
            // `inactive_file`, cgroup v1 `total_inactive_file`), as
            // `docker stats` shows it. Windows: the private working set.
            let inactive = m
                .stats
                .as_ref()
                .and_then(|st| {
                    st.get("inactive_file")
                        .or_else(|| st.get("total_inactive_file"))
                })
                .copied()
                .unwrap_or(0);
            m.usage
                .unwrap_or(0)
                .saturating_sub(inactive)
                .max(m.privateworkingset.unwrap_or(0))
        })
        .unwrap_or(0);
    Stats { cpu, rss }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up environment: real variables would leak between parallel tests.
    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    /// A made-up home folder, removed when the test ends (even on failure).
    struct Home(PathBuf);

    impl std::ops::Deref for Home {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_home(tag: &str) -> Home {
        let home =
            std::env::temp_dir().join(format!("porter-test-ctx-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        Home(home)
    }

    /// A made-up home folder with a docker config naming `context`, and that
    /// context's metadata pointing at `host`.
    fn home_with_context(tag: &str, context: &str, host: &str) -> Home {
        let home = temp_home(tag);
        let docker = home.join(".docker");
        let meta = docker
            .join("contexts/meta")
            .join(hex(&Sha256::digest(context.as_bytes())));
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::write(
            docker.join("config.json"),
            format!(r#"{{"auths":{{}},"currentContext":"{context}"}}"#),
        )
        .unwrap();
        std::fs::write(
            meta.join("meta.json"),
            format!(r#"{{"Name":"{context}","Metadata":{{}},"Endpoints":{{"docker":{{"Host":"{host}","SkipTLSVerify":false}}}}}}"#),
        )
        .unwrap();
        home
    }

    #[test]
    fn docker_host_wins_over_context() {
        let home = home_with_context("host-wins", "example-vm", "unix:///made/up/vm.sock");
        let got = resolve_endpoint(
            &env(&[("DOCKER_HOST", "tcp://127.0.0.1:7725")]),
            Some(&home),
        );
        assert_eq!(got, Ok(Endpoint::new("tcp://127.0.0.1:7725")));
    }

    #[test]
    fn docker_context_from_config_is_used() {
        let home = home_with_context("config", "example-vm", "unix:///made/up/vm.sock");
        let got = resolve_endpoint(&env(&[]), Some(&home));
        assert_eq!(got, Ok(Endpoint::new("unix:///made/up/vm.sock")));
    }

    #[test]
    fn docker_context_env_overrides_config() {
        let home = home_with_context("ctx-env", "example-vm", "unix:///made/up/vm.sock");
        // A second context next to the first one.
        let other = home
            .join(".docker/contexts/meta")
            .join(hex(&Sha256::digest(b"example-other")));
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            other.join("meta.json"),
            r#"{"Name":"example-other","Endpoints":{"docker":{"Host":"unix:///made/up/other.sock"}}}"#,
        )
        .unwrap();
        let got = resolve_endpoint(&env(&[("DOCKER_CONTEXT", "example-other")]), Some(&home));
        assert_eq!(got, Ok(Endpoint::new("unix:///made/up/other.sock")));
    }

    #[test]
    fn docker_config_env_moves_the_config_folder() {
        let home = home_with_context("cfg-env", "example-vm", "unix:///made/up/vm.sock");
        let config = home.join(".docker").to_string_lossy().into_owned();
        let got = resolve_endpoint(&env(&[("DOCKER_CONFIG", &config)]), None);
        assert_eq!(got, Ok(Endpoint::new("unix:///made/up/vm.sock")));
    }

    #[test]
    fn default_context_and_no_config_use_the_platform_default() {
        let home = home_with_context("default", "default", "unix:///never/used.sock");
        assert_eq!(
            resolve_endpoint(&env(&[]), Some(&home)),
            Ok(Endpoint::new(DEFAULT_ENDPOINT))
        );
        let empty = temp_home("noctx");
        assert_eq!(
            resolve_endpoint(&env(&[]), Some(&empty)),
            Ok(Endpoint::new(DEFAULT_ENDPOINT))
        );
        assert_eq!(
            resolve_endpoint(&env(&[]), None),
            Ok(Endpoint::new(DEFAULT_ENDPOINT))
        );
    }

    #[test]
    fn missing_context_is_reported_not_guessed() {
        let home = home_with_context("missing", "example-vm", "unix:///made/up/vm.sock");
        let got = resolve_endpoint(&env(&[("DOCKER_CONTEXT", "example-gone")]), Some(&home));
        assert_eq!(got, Err(strings::docker_context_not_found("example-gone")));
        let d = Docker::from_env(
            env(&[("DOCKER_CONTEXT", "example-gone")]),
            Some(home.to_path_buf()),
        );
        assert!(d.endpoint().is_none());
        assert!(!d.state().is_available());
    }

    #[tokio::test]
    async fn unsupported_endpoint_is_unavailable_not_a_panic() {
        let d = Docker::from_env(env(&[("DOCKER_HOST", "ssh://example@made.up")]), None);
        assert!(!d.ping().await);
        match d.state() {
            DockerState::Unavailable { reason } => {
                assert!(reason.starts_with("docker unavailable"), "{reason}");
                assert!(reason.contains("unsupported endpoint"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn tls_environment_is_refused_clearly() {
        let tls = Err(strings::DOCKER_TLS_UNSUPPORTED.to_string());
        let host = ("DOCKER_HOST", "tcp://127.0.0.1:7725");
        assert_eq!(
            resolve_endpoint(&env(&[host, ("DOCKER_TLS_VERIFY", "1")]), None),
            tls
        );
        assert_eq!(
            resolve_endpoint(&env(&[host, ("DOCKER_CERT_PATH", "/made/up/certs")]), None),
            tls
        );
        // An empty value is unset, as for every other variable.
        assert!(resolve_endpoint(&env(&[host, ("DOCKER_TLS_VERIFY", "")]), None).is_ok());
    }

    #[test]
    fn tls_context_is_refused_clearly() {
        let tls = Err(strings::DOCKER_TLS_UNSUPPORTED.to_string());
        // SkipTLSVerify: true in the context metadata.
        let home = home_with_context("tls-skip", "example-remote", "tcp://made.up:2376");
        let meta = home
            .join(".docker/contexts/meta")
            .join(hex(&Sha256::digest(b"example-remote")))
            .join("meta.json");
        let text = std::fs::read_to_string(&meta)
            .unwrap()
            .replace(r#""SkipTLSVerify":false"#, r#""SkipTLSVerify":true"#);
        std::fs::write(&meta, text).unwrap();
        assert_eq!(resolve_endpoint(&env(&[]), Some(&home)), tls);

        // TLS material stored for the context.
        let home = home_with_context("tls-files", "example-remote", "tcp://made.up:2376");
        let tls_dir = home
            .join(".docker/contexts/tls")
            .join(hex(&Sha256::digest(b"example-remote")))
            .join("docker");
        std::fs::create_dir_all(&tls_dir).unwrap();
        std::fs::write(tls_dir.join("ca.pem"), "made-up").unwrap();
        assert_eq!(resolve_endpoint(&env(&[]), Some(&home)), tls);
    }

    #[test]
    fn corrupt_docker_config_is_an_error_not_no_context() {
        let home = temp_home("corrupt");
        std::fs::create_dir_all(home.join(".docker")).unwrap();
        std::fs::write(home.join(".docker/config.json"), "{ not json").unwrap();
        let got = resolve_endpoint(&env(&[]), Some(&home));
        let err = got.unwrap_err();
        assert!(err.starts_with("cannot read the docker config"), "{err}");
    }

    #[test]
    fn first_stats_sample_has_zero_cpu() {
        // The first sample of a stream carries no previous reading.
        let s: bollard::models::ContainerStatsResponse = serde_json::from_value(serde_json::json!({
            "cpu_stats": { "cpu_usage": { "total_usage": 300 }, "system_cpu_usage": 2000, "online_cpus": 4 },
            "precpu_stats": {},
            "memory_stats": { "usage": 5000, "stats": { "inactive_file": 1000 } }
        }))
        .unwrap();
        let st = stats_from_response(&s);
        assert_eq!(st.cpu, 0.0, "{st:?}");
        assert_eq!(st.rss, 4000);
    }

    #[test]
    fn stats_rss_uses_cgroup_v1_inactive_file_too() {
        let s: bollard::models::ContainerStatsResponse =
            serde_json::from_value(serde_json::json!({
                "memory_stats": { "usage": 5000, "stats": { "total_inactive_file": 1500 } }
            }))
            .unwrap();
        assert_eq!(stats_from_response(&s).rss, 3500);
    }

    #[test]
    fn container_ports_merge_ipv4_and_ipv6_bindings() {
        let summary: bollard::models::ContainerSummary =
            serde_json::from_value(serde_json::json!({
                "Id": "abc", "Names": ["/example-db"],
                "Ports": [
                    { "IP": "0.0.0.0", "PrivatePort": 5432, "PublicPort": 7725, "Type": "tcp" },
                    { "IP": "::", "PrivatePort": 5432, "PublicPort": 7725, "Type": "tcp" },
                    { "PrivatePort": 9999, "Type": "tcp" }
                ],
                "Labels": {
                    "com.docker.compose.project": "example",
                    "com.docker.compose.service": "db",
                    "com.docker.compose.project.working_dir": "/made/up/example"
                }
            }))
            .unwrap();
        let c = container_from_summary(summary);
        assert_eq!(c.name, "example-db");
        assert_eq!(c.ports, vec![7725], "unpublished ports are not host ports");
        assert_eq!(c.compose_service.as_deref(), Some("db"));
        assert_eq!(
            c.compose_working_dir,
            Some(PathBuf::from("/made/up/example"))
        );
    }

    #[test]
    fn stats_cpu_is_percent_of_one_core() {
        let s: bollard::models::ContainerStatsResponse = serde_json::from_value(serde_json::json!({
            "cpu_stats": { "cpu_usage": { "total_usage": 300 }, "system_cpu_usage": 2000, "online_cpus": 4 },
            "precpu_stats": { "cpu_usage": { "total_usage": 100 }, "system_cpu_usage": 1000 },
            "memory_stats": { "usage": 5000, "stats": { "inactive_file": 1000 } }
        }))
        .unwrap();
        let st = stats_from_response(&s);
        assert!((st.cpu - 80.0).abs() < 0.01, "{st:?}");
        assert_eq!(st.rss, 4000);
    }

    fn out(bytes: &str) -> bollard::container::LogOutput {
        bollard::container::LogOutput::StdOut {
            message: bytes::Bytes::from(bytes.to_string()),
        }
    }

    const T: &str = "2026-01-01T00:00:00.000001000Z";
    const T_NS: i128 = 1_767_225_600_000_001_000;

    fn line(at: Option<i128>, text: &str) -> LogLine {
        LogLine {
            at,
            text: text.to_string(),
        }
    }

    #[test]
    fn stamped_lines_lose_their_timestamp() {
        let mut s = LineSplitter::new(true);
        let got = s.push(out(&format!("{T} hello world\r\n")));
        assert_eq!(got, [line(Some(T_NS), "hello world")]);
    }

    #[test]
    fn a_long_line_in_parts_keeps_the_first_timestamp_only() {
        // The engine stamps every part of a line over 16 KB.
        let mut s = LineSplitter::new(true);
        assert!(s.push(out(&format!("{T} first half "))).is_empty());
        let got = s.push(out("2026-01-01T00:00:00.000002000Z second half\n"));
        assert_eq!(got, [line(Some(T_NS), "first half second half")]);
    }

    #[test]
    fn several_stamped_lines_in_one_chunk_are_all_split() {
        // A TTY container's raw stream can bring several messages at once.
        let mut s = LineSplitter::new(true);
        let got = s.push(out(&format!("{T} a\n2026-01-01T00:00:00.000002000Z b\n")));
        assert_eq!(got, [line(Some(T_NS), "a"), line(Some(T_NS + 1000), "b")]);
    }

    #[test]
    fn an_unstamped_log_keeps_a_line_that_looks_stamped() {
        let mut s = LineSplitter::new(false);
        let got = s.push(out(&format!("{T} text\n")));
        assert_eq!(got, [line(None, &format!("{T} text"))]);
    }

    #[test]
    fn a_follow_after_2038_sends_the_backlog_and_drops_the_overlap() {
        let past_i32 = (i128::from(i32::MAX) + 10) * 1_000_000_000;
        let tail = [line(Some(past_i32), "a"), line(Some(past_i32 + 1), "b")];
        let LogStart::After(mut overlap) = LogStart::after_tail(&tail, 500) else {
            panic!("follows after the tail");
        };
        assert_eq!((overlap.since, overlap.backlog), (0, Some(500)));
        assert!(!overlap.keep(&line(Some(past_i32 - 1), "older")));
        assert!(!overlap.keep(&tail[0]));
        assert!(!overlap.keep(&tail[1]));
        assert!(overlap.keep(&line(Some(past_i32 + 2), "new")));
    }

    #[test]
    fn a_tail_without_timestamps_follows_new_lines_only() {
        assert_eq!(LogStart::after_tail(&[line(None, "x")], 500), LogStart::New);
        assert_eq!(LogStart::after_tail(&[], 500), LogStart::Backlog(500));
    }

    fn console(bytes: &[u8]) -> bollard::container::LogOutput {
        bollard::container::LogOutput::Console {
            message: bytes::Bytes::copy_from_slice(bytes),
        }
    }

    /// A TTY container's line of 20000 bytes as the engine sends it with
    /// timestamps: stamped again after every 16384 bytes, one raw stream
    /// with no frames (measured on Docker 29.9.2, POR-35 review S1).
    fn tty_long_line() -> Vec<u8> {
        let mut raw = format!("{T} ").into_bytes();
        raw.extend(std::iter::repeat_n(b'a', 16384));
        raw.extend_from_slice(b"2026-01-01T00:00:00.000002000Z ");
        raw.extend(std::iter::repeat_n(b'a', 20000 - 16384));
        raw.extend_from_slice(b"\r\n");
        raw
    }

    #[test]
    fn a_long_tty_line_loses_every_timestamp() {
        let mut s = LineSplitter::new(true);
        let got = s.push(console(&tty_long_line()));
        assert_eq!(got, [line(Some(T_NS), &"a".repeat(20000))]);
    }

    #[test]
    fn a_long_tty_line_in_arbitrary_chunks_loses_every_timestamp() {
        // Over TCP bollard hands the raw stream on as it arrives: a chunk
        // can end anywhere, inside a timestamp too.
        let raw = tty_long_line();
        for cut in [1, 31, 16000, 16400, 16420, raw.len() - 1] {
            let mut s = LineSplitter::new(true);
            let mut got = s.push(console(&raw[..cut]));
            got.extend(s.push(console(&raw[cut..])));
            assert_eq!(got, [line(Some(T_NS), &"a".repeat(20000))], "cut at {cut}");
        }
    }

    #[test]
    fn a_tty_line_keeps_text_that_only_looks_like_a_timestamp() {
        let mut s = LineSplitter::new(true);
        let text = format!("at {T} done");
        let got = s.push(console(format!("{T} {text}\r\n").as_bytes()));
        assert_eq!(got, [line(Some(T_NS), &text)]);
    }

    #[test]
    fn a_character_cut_by_a_partial_message_is_joined() {
        // The engine cuts a long line by bytes, so a character can end up
        // on both sides of the second timestamp.
        let mut raw = format!("{T} ").into_bytes();
        raw.extend(std::iter::repeat_n(b'a', 16383));
        raw.push(0xC3); // first byte of "é"
        raw.extend_from_slice(b"2026-01-01T00:00:00.000002000Z ");
        raw.push(0xA9);
        raw.extend_from_slice(b"\n");
        let mut s = LineSplitter::new(true);
        let got = s.push(console(&raw));
        assert_eq!(got, [line(Some(T_NS), &format!("{}é", "a".repeat(16383)))]);
    }

    fn overlap_after(tail: &[LogLine]) -> Overlap {
        match LogStart::after_tail(tail, 500) {
            LogStart::After(o) => o,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_line_the_tail_had_twice_is_dropped_twice_and_kept_the_third_time() {
        // `y` is still to come, so the check is on for the third `x`.
        let tail = [
            line(Some(T_NS), "x"),
            line(Some(T_NS), "x"),
            line(Some(T_NS + 1), "y"),
        ];
        let mut o = overlap_after(&tail);
        let x = line(Some(T_NS), "x");
        let kept = [o.keep(&x), o.keep(&x), o.keep(&x), o.keep(&tail[2])];
        assert_eq!(kept, [false, false, true, false]);
    }

    #[test]
    fn the_overlap_check_ends_when_the_follow_is_past_the_tail() {
        // `b` never comes again (rotated away, or the container was
        // recreated): the check must not stay on for the life of the
        // stream, or a later backward clock step would hide lines.
        const S: i128 = 1_000_000_000;
        let tail = [line(Some(T_NS), "a"), line(Some(T_NS + 10), "b")];
        let mut o = overlap_after(&tail);
        assert!(!o.keep(&tail[0]));
        // Within a second of the tail's newest line: stdout and stderr can
        // be stamped slightly out of order, so the check is still on.
        assert!(o.keep(&line(Some(T_NS + S / 2), "skewed")));
        assert!(!o.keep(&line(Some(T_NS - 1), "older")));
        // Past it: the check ends, and a line stamped earlier is kept.
        assert!(o.keep(&line(Some(T_NS + 10 + 2 * S), "later")));
        assert!(o.keep(&line(Some(T_NS - 60 * S), "clock stepped back")));
        assert!(o.keep(&tail[1]), "nothing is dropped any more");
    }
}
