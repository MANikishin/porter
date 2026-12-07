//! Every piece of text the CLI prints lives here (spec §8: one strings module
//! per side). English only.

/// Program name as printed in messages.
pub const PROGRAM: &str = "porter";

/// What `porter --version` prints.
pub fn version_line(version: &str) -> String {
    format!("{PROGRAM} {version}")
}

/// `porter --help`, and the tail of every argument error.
pub fn usage() -> String {
    format!(
        "usage: {PROGRAM} <command>\n\n\
         commands:\n\
         \x20 {PROGRAM} check [file] [--json]                 validate the registry (default: the registry in use)\n\
         \x20 {PROGRAM} list [project] [--json]               projects, services and open activities with their ports\n\
         \x20 {PROGRAM} book <project> <activity> --ports N [--title T] [--json]\n\
         \x20                                                 book N free ports for a new activity\n\
         \x20 {PROGRAM} add <project> <activity> <service-id> --port N [--title T] [--env K=V]... [--health /path]\n\
         \x20     (--cwd DIR -- <command>... | --container NAME | --compose FILE --service S) [--json]\n\
         \x20                                                 describe how a booked port is started\n\
         \x20 {PROGRAM} release <project> <activity> [--json]   move an activity into the archive\n\
         \x20 {PROGRAM} history (<port> | --project P | --since YYYY-MM-DD) [--json]\n\
         \x20                                                 search the archive and the notes\n\
         \x20 {PROGRAM} adopt <path> [--id ID] [--title T] [--skip-port N]... [--json]\n\
         \x20                                                 register a project with the ports it listens on now\n\
         \x20 {PROGRAM} migrate <v1-file> [--json]            convert a v1 registry into a new v2 registry\n\
         \x20 {PROGRAM} status [--json]                       services and their state, from the daemon\n\
         \x20 {PROGRAM} start <project/service> [--json]      start a service through the daemon\n\
         \x20 {PROGRAM} stop <project/service> [--json]       stop a service through the daemon\n\
         \x20 {PROGRAM} logs <project/service> [-n N] [-f] [--json]\n\
         \x20                                                 a service's log; -f follows it\n\
         \x20 {PROGRAM} ui                                    open the panel in the browser\n\
         \x20 {PROGRAM} daemon install [--keep-env] | uninstall\n\
         \x20                                                 start the daemon at login, or stop doing so;\n\
         \x20                                                 --keep-env keeps the installed overrides\n\
         \x20 {PROGRAM} daemon run                            run the daemon and its panel in the foreground\n\
         \x20 {PROGRAM} --version                             print the version"
    )
}

/// `PathsError::NoHome`.
pub const NO_HOME_FOLDER: &str = "cannot find the home folder; set PORTER_HOME";

/// `PathsError::InvalidPort`.
pub fn invalid_port(value: &str) -> String {
    format!("PORTER_PORT={value:?} is not a port number from 1024 to 65535")
}

/// Who holds a port, in a "port is taken" message. Discovery cannot see the
/// owner of another user's socket on macOS.
pub fn holder(name: Option<&str>, pid: Option<u32>) -> String {
    match (name, pid) {
        (Some(name), Some(pid)) => format!("{name} (PID {pid})"),
        (None, Some(pid)) => format!("PID {pid}"),
        (Some(name), None) => name.to_string(),
        (None, None) => "a process this user cannot see".to_string(),
    }
}

/// `StopError::Container` when the daemon was built without a Docker stop.
pub const NO_DOCKER_STOP: &str = "Docker is not available";

/// The line Porter writes into a service log before each start.
pub fn log_header(at: &str, cmd: &[String]) -> String {
    format!("\n{LOG_HEADER} {at} · {} ──\n", cmd.join(" "))
}

/// How a start header line begins, to find the current run in a log.
pub const LOG_HEADER: &str = "── porter";

/// The problem of a crash whose log says nothing useful.
pub fn exit_problem(code: Option<i32>, signal: Option<i32>) -> String {
    match (code, signal) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(signal)) => format!("killed by signal {signal}"),
        (None, None) => "ended".to_string(),
    }
}

/// Messages about the registry file: parsing, schema and rules.
pub mod registry {
    pub const EMPTY_FILE: &str =
        "the file is empty: a registry needs version, allocation and projects";
    pub const MANY_DOCUMENTS: &str = "the file holds several YAML documents; a registry is one";
    pub const NON_STRING_KEY: &str = "a key must be a plain string";
    pub const MERGE_KEY: &str = "merge keys (<<) are not supported: write the fields out";
    pub fn too_many_aliases(limit: usize) -> String {
        format!("aliases expand the file to more than {limit} values; write the values out")
    }
    pub const WRITE_LOCKED: &str =
        "another porter command is writing the registry; try again in a moment";
    pub const WRITE_CHANGED: &str = "registry changed during write, try again";
    pub fn lock_unusable(path: impl std::fmt::Display, error: impl std::fmt::Display) -> String {
        format!("cannot use the lock file {path}: {error}; its folder (PORTER_HOME, ~/.porter by default) must be a writable folder")
    }
    pub fn write_invalid(errors: usize) -> String {
        format!(
            "the change would make the registry invalid ({errors} error(s)); nothing was written"
        )
    }
    pub fn read_only(path: &str) -> String {
        format!("the registry {path} is read-only; make it writable to change it through porter")
    }
    pub fn at_line(line: usize, message: &str) -> String {
        format!("line {line}: {message}")
    }
    pub fn edit_no_project(id: &str) -> String {
        format!("no project \"{id}\" in the registry")
    }
    pub fn edit_no_activity(project: &str, activity: &str) -> String {
        format!("no open activity \"{activity}\" in project {project}")
    }
    pub fn edit_no_service(key: &str) -> String {
        format!("no service {key} in the registry")
    }
    pub const EMPTY_FLOW_MAPPING: &str = "an empty flow mapping";
    pub const NEW_REGISTRY_HEADER: &str =
        "Porter's port registry. Edit it by hand or with porter; `porter check` validates it.";
    pub const AVOID_PORTER: &str = "Porter itself";
    pub const AVOID_AIRPLAY: &str = "macOS ControlCenter (AirPlay)";
    pub const EDIT_THROUGH_ALIAS: &str =
        "the value is shared through a YAML alias (*name), so changing it would change other entries too";
    pub const EDIT_NOT_INTENDED: &str =
        "the patched text would read differently from the intended change";
    pub fn edit_panic(detail: &str) -> String {
        format!("the edit stopped on a bug ({detail})")
    }
    pub fn edit_empty_value(field: &str) -> String {
        format!("{field} must not be empty")
    }
    pub fn edit_unsupported(what: &str) -> String {
        format!("porter cannot edit this part of the registry automatically: {what}. Edit it by hand, or rewrite it in block style")
    }
    pub fn edit_internal(detail: &str) -> String {
        format!("internal error: an edit produced text that is not YAML ({detail}); nothing was written, please report this")
    }
    pub fn internal(pointer: &str) -> String {
        format!("internal error: the schema accepted {pointer} but its value cannot be read; please report this")
    }

    pub fn yaml_syntax(detail: &str) -> String {
        format!("YAML syntax: {detail}")
    }
    pub fn duplicate_key(key: &str) -> String {
        format!("key \"{key}\" is written twice")
    }
    pub fn unquoted_date(date: &str) -> String {
        format!(
            "unquoted date: write \"{date}\". Without quotes YAML reads it as a date, not a string"
        )
    }
    pub fn missing_field(field: &str) -> String {
        format!("missing required field \"{field}\"")
    }
    pub fn unknown_field(field: &str) -> String {
        format!("unknown field \"{field}\"")
    }
    pub fn allowed_values(field: &str, values: &str) -> String {
        format!("{field}: allowed values are {values}")
    }
    pub fn must_equal(field: &str, value: &str) -> String {
        format!("{field} must be {value}")
    }
    pub fn pattern(field: &str, pattern: &str) -> String {
        format!("{field}: value does not match the pattern {pattern}")
    }
    pub const DOCKER_TARGET: &str = "kind: docker needs exactly one of container or compose";
    pub const KIND_FIELDS: &str = "cmd, container and compose do not go with this kind";
    pub fn wrong_type(field: &str, expected: &str) -> String {
        format!("{field} must be {expected}")
    }
    pub const SCALAR: &str = "must be a string or a number";
    pub fn at_least(limit: &str) -> String {
        format!("must be at least {limit}")
    }
    pub fn at_most(limit: &str) -> String {
        format!("must be at most {limit}")
    }
    pub fn min_items(n: u64) -> String {
        format!("needs at least {n} item(s)")
    }
    pub const EMPTY_TEXT: &str = "must not be empty";
    pub const UNIQUE_ITEMS: &str = "items must not repeat";

    // Rules (spec §5.3).
    pub fn block_overlap(range: &str, project: &str, other_range: &str, other: &str) -> String {
        format!("block {range} ({project}) overlaps block {other_range} ({other})")
    }
    pub fn port_duplicate(port: u16, owner: &str) -> String {
        format!("port {port} is already booked by {owner}")
    }
    pub fn port_outside_block(port: u16, project: &str) -> String {
        format!("port {port} is outside the blocks of {project}: add outside_block with the reason")
    }
    pub fn port_in_foreign_block(port: u16, range: &str, project: &str) -> String {
        format!("port {port} is inside block {range} of project {project}: that is someone else's booking")
    }
    pub fn port_in_avoid(port: u16, reason: &str) -> String {
        format!("port {port} is on the avoid list: {reason}")
    }
    pub fn project_id_duplicate(id: &str) -> String {
        format!("project id \"{id}\" is already taken")
    }
    pub fn service_id_duplicate(id: &str, project: &str) -> String {
        format!("service id \"{id}\" already exists in {project} (services and open activities share ids)")
    }
    pub fn activity_id_duplicate(id: &str, project: &str) -> String {
        format!("activity id \"{id}\" already exists in {project} (open or archived)")
    }
    pub fn env_secret(key: &str) -> String {
        format!("env key \"{key}\" looks like a secret: keep secrets in the project's .env, every agent reads the registry")
    }
    pub fn path_missing(path: &str) -> String {
        format!("folder {path} does not exist on this computer")
    }
}

/// Messages of the command line itself.
pub mod cli {
    use std::fmt::Display;

    /// Spec review focus 2: the first run has no registry.
    pub const NO_REGISTRY: &str =
        "no registry — run `porter adopt <path>` or `porter migrate <v1-file>`";

    pub fn looked_for(path: impl Display) -> String {
        format!("looked for: {path}")
    }
    pub fn no_file(path: impl Display) -> String {
        format!("no file {path}")
    }
    pub fn cannot_read(path: impl Display, error: impl Display) -> String {
        format!("cannot read {path}: {error}")
    }
    pub fn bad_arguments(detail: impl Display) -> String {
        format!("{detail}\n\n{}", super::usage())
    }
    pub fn unknown_short(c: char) -> String {
        format!("unknown option -{c}")
    }
    pub fn unknown_long(name: &str) -> String {
        format!("unknown option --{name}")
    }
    pub fn not_a_line_count(value: &str) -> String {
        format!("-n takes a number of lines from 1 to 5000, not {value:?}")
    }
    pub fn needs_subcommand(command: &str) -> String {
        format!("{command} needs a subcommand")
    }
    pub fn unexpected_argument(value: &str) -> String {
        format!("unexpected argument \"{value}\"")
    }
    pub fn takes_no_value(option: &str) -> String {
        format!("{option} takes no value")
    }
    pub fn needs_value(option: &str) -> String {
        format!("{option} needs a value")
    }
    pub fn not_text(value: &str) -> String {
        format!("not valid text: {value}")
    }
    pub fn unknown_command(name: &str) -> String {
        format!("unknown command \"{name}\"")
    }
    pub fn no_project(id: &str) -> String {
        format!("no project \"{id}\" in the registry")
    }
    pub fn line(file: impl Display, line: usize, level: &str, rule: &str, message: &str) -> String {
        format!("{file}:{line}  {level}  {rule}  {message}")
    }
    pub const ERROR: &str = "error";
    pub const WARNING: &str = "warning";
    /// The rule name printed for a YAML or schema error.
    pub const SCHEMA_RULE: &str = "schema";

    fn plural(n: usize, word: &str) -> String {
        if n == 1 {
            format!("{n} {word}")
        } else {
            format!("{n} {word}s")
        }
    }
    pub fn check_ok(projects: usize, services: usize, warnings: usize) -> String {
        let base = format!(
            "OK: {}, {}",
            plural(projects, "project"),
            plural(services, "service")
        );
        if warnings == 0 {
            base
        } else {
            format!("{base}, {}", plural(warnings, "warning"))
        }
    }
    pub fn check_invalid(errors: usize, warnings: usize) -> String {
        format!(
            "INVALID: {}, {}",
            plural(errors, "error"),
            plural(warnings, "warning")
        )
    }
    pub fn list_has_errors(errors: usize) -> String {
        format!(
            "note: the registry has {}; run `porter check`",
            plural(errors, "error")
        )
    }
    pub fn blocks(ranges: &str) -> String {
        format!("blocks {ranges}")
    }
    pub fn activity(id: &str, opened: &str, title: &str) -> String {
        format!("activity {id} (opened {opened}): {title}")
    }
    pub const NO_PROJECTS: &str = "no projects in the registry";

    // Arguments.
    pub fn given_twice(option: &str) -> String {
        format!("--{option} is given twice")
    }
    pub fn missing_argument(name: &str) -> String {
        format!("missing <{name}>")
    }
    pub fn missing_option(option: &str) -> String {
        format!("missing {option}")
    }
    pub fn not_a_count(value: &str) -> String {
        format!("--ports: \"{value}\" is not a number")
    }
    pub fn not_a_port(value: &str) -> String {
        format!("\"{value}\" is not a port number")
    }
    pub fn not_a_date(value: &str) -> String {
        format!("\"{value}\" is not a date; write YYYY-MM-DD")
    }
    pub const HISTORY_ONE_QUERY: &str =
        "history takes one of: a port, --project P, --since YYYY-MM-DD";
    pub fn bad_env(value: &str) -> String {
        format!("--env \"{value}\": write KEY=VALUE")
    }
    pub const ADD_NEEDS_TARGET: &str =
        "add needs how the service starts: -- <command>..., --container NAME, or --compose FILE --service S";
    pub const ADD_ONE_TARGET: &str = "add takes one of -- <command>..., --container, --compose";
    pub const CWD_ONLY_PROCESS: &str =
        "--cwd goes with a command (-- <command>...), not with docker";

    // Results and refusals.
    pub fn finding_line(level: &str, rule: &str, message: &str) -> String {
        format!("{level}  {rule}  {message}")
    }
    pub fn booked(activity: &str, ports: &str) -> String {
        format!("booked {activity}: {ports}")
    }
    pub fn blocks_added(blocks: &str) -> String {
        format!("new block(s) for the project: {blocks}")
    }
    pub fn activity_exists(project: &str, activity: &str) -> String {
        format!("project {project} already has an activity \"{activity}\" (open or archived); choose another id")
    }
    pub const PORTS_AT_LEAST_ONE: &str = "--ports must be at least 1";
    pub fn no_free_ports(wanted: usize) -> String {
        format!("not enough free ports for {wanted}: the port range is used up")
    }
    pub fn added(key: &str, port: u16, activity: &str) -> String {
        format!("added {key} on port {port} to activity {activity}")
    }
    pub fn port_outside_activity(port: u16, activity: &str, ports: &str) -> String {
        format!("port {port} is not booked by activity {activity}; its ports: {ports}. Book more with porter book")
    }
    pub fn port_in_use(port: u16, service: &str) -> String {
        format!("port {port} already belongs to service {service} of this activity")
    }
    pub fn release_listening(ports: &str) -> String {
        format!("port(s) {ports} of the activity are listening right now; stop them first, then release")
    }
    pub fn released(activity: &str, ports: &str) -> String {
        format!("released {activity} into the archive (ports {ports})")
    }
    pub const NOTHING_IN_HISTORY: &str = "nothing in the archive or the notes matches";
    pub fn history_archived(
        date: &str,
        project: &str,
        id: &str,
        title: &str,
        opened: &str,
    ) -> String {
        format!("{date}  {project}  released {id}: {title} (opened {opened})")
    }
    pub fn history_note(date: &str, project: &str, note: &str) -> String {
        format!("{date}  {project}  note: {note}")
    }
    pub fn no_folder(path: impl Display) -> String {
        format!("no folder {path}")
    }
    pub fn discovery_failed(detail: &str) -> String {
        format!("cannot read which ports are listening: {detail}")
    }
    pub fn bad_project_id(id: &str) -> String {
        format!("\"{id}\" is not a usable project id (lowercase letters, digits, dashes); give one with --id")
    }
    pub fn already_adopted(path: &str, project: &str) -> String {
        format!("{path} is already registered as project {project}")
    }
    pub fn project_id_taken(id: &str) -> String {
        format!("project id \"{id}\" is taken; give another with --id")
    }
    pub const NO_FREE_BLOCK: &str = "no free block is left for the project";
    pub fn port_booked_elsewhere(port: u16, project: &str) -> String {
        format!("port {port} is booked by project {project} — stop it there, or run adopt with --skip-port {port}")
    }
    pub fn registry_created(path: impl Display) -> String {
        format!("created the registry {path}")
    }
    pub fn adopted(id: &str, blocks: &str, ports: &str) -> String {
        if ports.is_empty() {
            format!("adopted {id}: block(s) {blocks}; nothing listens in the folder right now")
        } else {
            format!("adopted {id}: block(s) {blocks}; ports {ports}")
        }
    }
}

/// Docker could not be reached (spec §7.1). The panel shows docker services as
/// "docker unavailable"; this is the reason behind it.
pub fn docker_unavailable(endpoint: &str, error: &str) -> String {
    format!("docker unavailable at {endpoint}: {error}")
}

/// The Docker endpoint could not be worked out from the environment.
pub fn docker_endpoint_unknown(error: &str) -> String {
    format!("docker unavailable: {error}")
}

/// `DOCKER_CONTEXT` or `currentContext` names a context that does not exist.
pub fn docker_context_not_found(name: &str) -> String {
    format!("docker context {name:?} not found")
}

/// The docker context file exists but has no Docker endpoint.
pub fn docker_context_without_host(name: &str) -> String {
    format!("docker context {name:?} has no docker endpoint")
}

/// Docker has not been asked anything yet.
pub const DOCKER_NOT_CHECKED: &str = "docker unavailable: not checked yet";

/// `docker compose up -d` failed; `detail` is its last line of output.
pub fn compose_failed(detail: &str) -> String {
    format!("docker compose up failed: {detail}")
}

/// A TLS-protected Docker endpoint (`DOCKER_TLS_VERIFY`, `DOCKER_CERT_PATH`,
/// or a docker context with TLS material): Porter talks to local engines only.
pub const DOCKER_TLS_UNSUPPORTED: &str =
    "TLS endpoints are not supported: Porter talks to a local Docker engine over its socket";

/// The docker config file exists but cannot be read or parsed.
pub fn docker_config_unreadable(path: &str, error: &str) -> String {
    format!("cannot read the docker config {path}: {error}")
}

/// Texts of the snapshot that `reconcile` builds (spec §7.2). The panel shows
/// them as they are.
pub mod reconcile {
    /// The holder of a port when no process can be seen: discovery shows no
    /// owner (another user's process on macOS), or only a connect probe
    /// answered.
    pub const UNKNOWN_HOLDER: &str = "an unknown process";

    /// A port held by somebody else; `holder` is a process or a container.
    pub fn port_held_by(holder: &str) -> String {
        format!("port held by {holder}")
    }

    /// A container holding a port.
    pub fn docker_holder(container: &str) -> String {
        format!("docker {container}")
    }

    /// A process holding a port: name, PID and working folder (`?` when the
    /// folder cannot be read).
    pub fn process_holder(name: &str, pid: u32, cwd: &str) -> String {
        format!("{name} {pid} · {cwd}")
    }

    /// An own process that is alive, but its port does not answer.
    pub fn no_port(port: u16) -> String {
        format!("the process is alive but port {port} does not answer")
    }

    /// An own process that ended on its own, with no problem line in its log.
    pub fn exited(code: Option<i32>, signal: Option<i32>) -> String {
        match (code, signal) {
            (Some(code), _) => format!("exited with code {code}"),
            (None, Some(signal)) => format!("ended by signal {signal}"),
            (None, None) => "exited".to_string(),
        }
    }
}

/// Errors of the daemon's HTTP API, in v0.1's `{ "error": … }` shape. The
/// guard refusals answer with the name of the guard (`host`, `origin`,
/// `preflight`, `sec-fetch-site`, `x-porter`), as v0.1 did.
pub mod api {
    pub const METHOD_NOT_ALLOWED: &str = "method not allowed";
    pub const NO_BODY: &str = "a request body is not accepted: commands are named by a service key";
    pub const NEED_KEY: &str = "a key <project>/<service> is needed";
    pub const NO_ACTION: &str = "no such action";
    pub const NO_ROUTE: &str = "no such address";
    pub const ONE_TARGET: &str = "exactly one target is needed: pid or container";
    pub const BAD_PID: &str = "pid must be a whole number above 1";
    pub const EMPTY_CONTAINER: &str = "empty container";
    pub const INTERNAL: &str = "internal error";
    pub const BAD_PATH: &str = "malformed path";
    pub const NO_PANEL: &str = "the panel is not built";
    pub const NO_FILE: &str = "no such file";
    pub const EDIT_ONLY: &str = "the panel edits only titles, ports and activities: \
        commands, folders and environment are changed in the registry file";
    pub const ONE_VALUE: &str = "each parameter is given once";
    pub fn need_param(name: &str) -> String {
        format!("parameter {name} is needed")
    }
    pub const NOTHING_TO_CHANGE: &str = "nothing to change: give a title or a port";
    pub const BAD_PORT: &str = "port must be a number from 1 to 65535";
}

/// `porter daemon install` / `uninstall` (plan T12).
pub mod service {
    pub fn foreign(what: &str) -> String {
        format!("{what} exists and was not written by porter: not touching it; remove it yourself if it is stale")
    }
    pub fn command_failed(line: &str, output: &str) -> String {
        format!("`{line}` failed: {output}")
    }
    pub fn installed(label: &str, manager: &str, file: &str) -> String {
        format!("installed {label} as a {manager} ({file}); it starts at login and now")
    }
    pub fn uninstalled(label: &str) -> String {
        format!("stopped and removed {label}; services it started keep running")
    }
    pub fn not_installed(label: &str) -> String {
        format!("{label} is not installed")
    }
    pub fn kept_env(names: &str) -> String {
        format!("kept {names} from the installed entry")
    }
    pub fn kept_port_invalid(value: &str) -> String {
        format!("kept PORTER_PORT={value} is not a port")
    }
    pub fn unreadable_env(file: &str, line: &str) -> String {
        format!("note: {file}: cannot read `{line}`; that value is not kept")
    }
    pub fn still_running(label: &str) -> String {
        format!("{label} is still running after its stop: its file is kept; try again, or stop it with the service manager")
    }
    pub fn old_port_held(label: &str, port: u16, holder: &str) -> String {
        format!(
            "port {port} is still held by {holder} after {label} was removed: the new daemon is not started"
        )
    }
    pub const INSTALL_AGAIN: &str = "run `porter daemon install` again";
    pub fn legacy_removed(old: &str) -> String {
        format!("stopped and removed {old}, the daemon under its old label")
    }
    pub fn legacy_left(old: &str, label: &str) -> String {
        format!("note: the daemon is installed under its old label {old}; `porter daemon install` moves it to {label}")
    }
    pub fn task_env(names: &str) -> String {
        format!("note: a Windows task gets the user's environment, not this shell's; set {names} as user variables (`setx`) for the daemon to see them")
    }
}

/// The live commands (`status`, `start`, `stop`, `logs`, `ui`), which ask the
/// running daemon (plan T12).
pub mod live {
    /// Spec §4: no other path when the daemon is down; exit 3.
    pub const NOT_RUNNING: &str = "daemon is not running — run `porter daemon install`";
    pub fn bad_answer(reason: &str) -> String {
        format!("the daemon gave an answer porter cannot read: {reason}")
    }
    pub fn not_http(line: &str) -> String {
        format!("not an HTTP answer: {line:?}")
    }
    pub fn not_json(status: u16, body: &str) -> String {
        let body: String = body.chars().take(200).collect();
        format!("HTTP {status}, not JSON: {body:?}")
    }
    pub fn registry_issue(message: &str, line: &str) -> String {
        format!("registry: {message}{line}")
    }
    pub const DOCKER_DOWN: &str = "docker: not reachable — Docker services show as docker-down";
    pub const NO_SERVICES: &str = "no services in the registry";
    pub fn started(key: &str) -> String {
        format!("started {key}")
    }
    pub fn stopped(key: &str) -> String {
        format!("stopped {key}")
    }
    pub fn no_service(key: &str) -> String {
        format!("no service {key}")
    }
    pub const STREAM_ENDED: &str = "the daemon ended the log stream";
    pub fn opened(url: &str) -> String {
        format!("opened {url}")
    }
    pub fn cannot_open(url: &str) -> String {
        format!("cannot open a browser: open {url} yourself")
    }
}

/// Results of the daemon's actions, in v0.1's `{ "ok": false, "error": … }`.
pub mod daemon {
    pub fn no_service(key: &str) -> String {
        format!("no service {key}")
    }
    pub fn no_path(project: &str) -> String {
        format!("project {project} has no path: nowhere to start")
    }
    pub const RESERVED: &str = "a reservation without a command: nothing to start";
    pub fn not_a_process(key: &str) -> String {
        format!("{key} is a Docker service")
    }
    pub fn no_command(key: &str) -> String {
        format!("service {key} has no cmd: nothing to start")
    }
    pub const ALREADY_RUNNING: &str = "already running";
    pub fn port_taken(port: u16, holder: &str) -> String {
        format!("port {port} is taken: {holder}")
    }
    pub fn cannot_log(e: &str) -> String {
        format!("cannot open the log: {e}")
    }
    pub fn did_not_start(e: &str) -> String {
        format!("did not start: {e}")
    }
    pub const NOT_OURS: &str =
        "the service was not started by porter: stop it as a foreign process";
    pub const NOT_ITSELF: &str = "porter does not stop itself";
    pub fn port_still_taken(port: u16) -> String {
        format!("port {port} is still taken")
    }
    pub const NOT_THE_SAME: &str = "the process changed since the snapshot: look again";
    pub const STILL_RUNNING: &str = "the process did not end";
    pub const NOT_STOPPABLE: &str = "porter does not stop this process";
    pub const ALREADY_GONE: &str = "the process is already gone";
    pub fn port_held(port: u16, holder: &str) -> String {
        format!("port {port} is held by {holder}: stop it or set PORTER_PORT")
    }
    pub fn cannot_listen(port: u16, e: &str) -> String {
        format!("cannot listen on port {port}: {e}")
    }
    pub fn own_env(e: &str) -> String {
        format!("{e}; services start with the daemon's own environment")
    }
    pub fn no_signals(e: &str) -> String {
        format!("cannot watch for SIGINT and SIGTERM: {e}")
    }
    pub fn started_on(version: &str, port: u16) -> String {
        format!("porter {version} started on 127.0.0.1:{port}")
    }
    pub fn stopping_on(signal: &str) -> String {
        format!("{signal} received: stopping")
    }
    pub const STOPPED: &str = "stopped; services it started keep running";
    pub fn rotate_failed(log: &str, e: &str) -> String {
        format!("rotating {log} failed: {e}")
    }
    pub fn follow_failed(e: &str) -> String {
        format!("following a log failed: {e}")
    }
    pub fn api_failed(e: &str) -> String {
        format!("HTTP connection: {e}")
    }
    pub const LEFT_CONSOLE: &str =
        "left the console window it was started with; it runs in the background";
    pub fn readopted(key: &str) -> String {
        format!("re-adopted {key}")
    }
    pub fn state_set_aside(path: &str, reason: &str) -> String {
        format!("{path} was set aside: {reason}")
    }
}

/// Texts of `porter migrate` (spec §5.7).
pub mod migrate {
    use std::fmt::Display;

    /// The second line of the new file.
    pub fn header(source: &str, today: &str) -> String {
        format!("Migrated by `porter migrate` from {source} on {today} (UTC). The v1 file is left in place.")
    }

    /// The note that keeps a v1 project's `booked` date, which v2 has no field for.
    pub fn booked_note(blocks: &str) -> String {
        format!("blocks {blocks} booked")
    }

    /// The rendered text did not read back as the intended registry.
    pub const NOT_INTENDED: &str = "the v2 text does not read back as the migrated registry";

    pub fn target_exists(path: impl Display) -> String {
        format!("{path} already exists: migrate writes a new registry and never replaces one. Move it away first, or keep using it")
    }

    pub fn v1_invalid(count: usize) -> String {
        format!("not a valid v1 registry: {count} error(s); nothing written")
    }

    pub fn v2_schema_invalid(count: usize) -> String {
        format!("a valid v1 registry that the v2 schema does not allow: {count} error(s); nothing written. Fix these lines in the v1 file and run migrate again")
    }

    pub fn result_invalid(count: usize) -> String {
        format!("the migrated registry breaks {count} rule(s); nothing written. Fix the v1 file and run migrate again")
    }

    pub fn internal(detail: impl Display) -> String {
        format!("migrate failed: {detail}; nothing written. Please report this")
    }

    pub fn cannot_write(path: impl Display, error: impl Display) -> String {
        format!("cannot write {path}: {error}")
    }

    pub fn done(target: impl Display, projects: usize, services: usize, notes: usize) -> String {
        format!(
            "migrated {projects} projects, {services} services and {notes} notes to {target}\nthe v1 file is left in place and its comments are not carried over; move temporary services into activities with an agent or by hand"
        )
    }

    pub const NEEDS_FILE: &str = "migrate needs the v1 registry file: porter migrate <v1-file>";
}
