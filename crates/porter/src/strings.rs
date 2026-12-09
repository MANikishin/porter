//! Every piece of text the CLI prints lives here (spec §8: one strings module
//! per side). English only.

/// Program name as printed in messages.
pub const PROGRAM: &str = "porter";

/// What `porter --version` prints.
pub fn version_line(version: &str) -> String {
    format!("{PROGRAM} {version}")
}

/// `porter --help`, and the tail of an argument error outside any command.
pub fn usage() -> String {
    help::global()
}

/// The help of each command (`porter <command> --help`, `porter help
/// <command>`) and the list `porter --help` builds from them.
pub mod help {
    use super::PROGRAM;

    /// One command's help.
    pub struct Topic {
        /// The command word, as typed after `porter`.
        pub name: &'static str,
        /// One line: what the command is for.
        pub summary: &'static str,
        /// Usage lines, each starting with `porter <name>`.
        pub usage: &'static [&'static str],
        /// `(argument, what it is)`.
        pub arguments: &'static [(&'static str, &'static str)],
        /// `(option, what it does)`.
        pub options: &'static [(&'static str, &'static str)],
        /// A paragraph after the options, or "".
        pub note: &'static str,
        /// Command lines, each a valid call of this command.
        pub examples: &'static [&'static str],
        /// What each exit code means for this command.
        pub exit: &'static str,
    }

    const JSON: (&str, &str) = ("--json", "print the result as JSON, for scripts and agents");
    const KEY: (&str, &str) = (
        "<project/service>",
        "the service's key, as porter status or porter list shows it",
    );
    const LIVE_EXIT: &str = "0 done, 1 refused, 3 the daemon is not running";

    /// In the order `porter --help` lists them.
    pub const TOPICS: &[Topic] = &[
        Topic {
            name: "check",
            summary: "validate the registry: its format and its rules",
            usage: &["porter check [file] [--json]"],
            arguments: &[(
                "[file]",
                "the file to check (default: the registry in use, registry.yaml in Porter's home, ~/.porter or PORTER_HOME, or the file PORTER_REGISTRY names)",
            )],
            options: &[JSON],
            note: "Each problem is one line: file:line, error or warning, the rule, the message.",
            examples: &["porter check", "porter check --json"],
            exit: "0 valid (warnings allowed), 1 invalid, 2 no file",
        },
        Topic {
            name: "list",
            summary: "projects, services and open activities with their ports",
            usage: &["porter list [project] [--json]"],
            arguments: &[("[project]", "show this project only")],
            options: &[JSON],
            note: "Reads the registry only: it works without the daemon. A booked port not yet described with porter add shows as reserved, named port-<n>.",
            examples: &["porter list", "porter list shop --json"],
            exit: "0 listed, 1 unknown project or a registry that cannot be read, 2 no registry",
        },
        Topic {
            name: "book",
            summary: "book free ports for a new activity: a stand, a demo, a test run",
            usage: &["porter book <project> <activity> --ports N [--title T] [--json]"],
            arguments: &[
                ("<project>", "a project id, as porter list shows it"),
                ("<activity>", "a new id for the activity, such as client-stand"),
            ],
            options: &[
                ("--ports N", "how many ports to book"),
                ("--title T", "a readable name (default: the activity id)"),
                JSON,
            ],
            note: "Then describe each port with porter add, start it with porter start, and porter release the activity when it is no longer needed.",
            examples: &[
                "porter book shop client-stand --ports 2",
                "porter book shop demo --ports 1 --title \"demo for the client\"",
            ],
            exit: "0 booked, 1 refused, 2 no registry",
        },
        Topic {
            name: "add",
            summary: "describe how a booked port of an activity is started",
            usage: &[
                "porter add <project> <activity> <service-id> --port N [options] -- <command>...",
                "porter add <project> <activity> <service-id> --port N [options] --container NAME",
                "porter add <project> <activity> <service-id> --port N [options] --compose FILE --service S",
            ],
            arguments: &[
                ("<project>", "a project id, as porter list shows it"),
                ("<activity>", "an open activity, booked with porter book"),
                ("<service-id>", "a new id for the service, such as web"),
            ],
            options: &[
                ("--port N", "one of the ports the activity booked"),
                (
                    "-- <command>...",
                    "the command that starts the service; every word after -- is the command's, its own --help and --json too",
                ),
                ("--cwd DIR", "the folder the command runs in (only with a command)"),
                ("--container NAME", "a Docker container, instead of a command"),
                ("--compose FILE", "a Docker compose file, instead of a command; needs --service"),
                ("--service S", "the service in that compose file"),
                ("--title T", "a readable name"),
                (
                    "--env K=V",
                    "an environment variable for the service; repeat for more. Keep secrets in the project's .env: every agent reads the registry",
                ),
                ("--health /path", "an HTTP path that answers while the service is healthy"),
                (
                    "--outside-block REASON",
                    "why the port is outside the project's blocks; the registry requires it for such a port",
                ),
                JSON,
            ],
            note: "Give exactly one of a command, --container or --compose. A project's own services are described with porter service.",
            examples: &[
                "porter add shop client-stand web --port 7602 --cwd ./web -- npm run dev",
                "porter add shop client-stand db --port 7603 --container shop-db",
            ],
            exit: "0 added, 1 refused, 2 no registry",
        },
        Topic {
            name: "service",
            summary: "describe how one of a project's own services starts",
            usage: &[
                "porter service <project>/<service> [options] -- <command>...",
                "porter service <project>/<service> [options] --container NAME",
                "porter service <project>/<service> [options] --compose FILE --service S",
            ],
            arguments: &[(
                "<project>/<service>",
                "the service, as porter list shows it; a new id adds a service",
            )],
            options: &[
                ("--port N", "the port of a new service, in the project's blocks; an existing service keeps its port"),
                (
                    "-- <command>...",
                    "the command that starts the service; every word after -- is the command's, its own --help and --json too",
                ),
                ("--cwd DIR", "the folder the command runs in (only with a command)"),
                ("--container NAME", "a Docker container, instead of a command"),
                ("--compose FILE", "a Docker compose file, instead of a command; needs --service"),
                ("--service S", "the service in that compose file"),
                ("--replace", "write over a service that already says how it starts"),
                (
                    "--id NEW",
                    "a new id, for a reserved service Porter has never started (porter adopt names them after the process: node, node-7601)",
                ),
                ("--title T", "a readable name (an existing service keeps its own when this is left out)"),
                (
                    "--env K=V",
                    "an environment variable for the service; repeat for more. Keep secrets in the project's .env: every agent reads the registry",
                ),
                ("--health /path", "an HTTP path that answers while the service is healthy"),
                (
                    "--outside-block REASON",
                    "why the port is outside the project's blocks; the registry requires it for such a port",
                ),
                JSON,
            ],
            note: "For the ports porter adopt reserved: it turns a reserved service into one the panel and porter start can start. Give exactly one of a command, --container or --compose. --replace writes the whole description again: repeat every --env, --health and --cwd you want to keep (the title and --outside-block stay unless given). An activity's services are described with porter add.",
            examples: &[
                "porter service demo-app/node --id web --cwd ./web -- npm run dev",
                "porter service demo-app/db --port 7603 --container demo-db",
                "porter service demo-app/web --replace -- pnpm dev",
            ],
            exit: "0 written, 1 refused (nothing written), 2 no registry",
        },
        Topic {
            name: "release",
            summary: "move an activity into the archive and free its ports",
            usage: &["porter release <project> <activity> [--json]"],
            arguments: &[
                ("<project>", "a project id, as porter list shows it"),
                ("<activity>", "an open activity"),
            ],
            options: &[JSON],
            note: "Stop its services first: release refuses while any of its ports is listening. The archive keeps the commands; porter history finds them.",
            examples: &["porter release shop client-stand"],
            exit: "0 released, 1 refused, 2 no registry",
        },
        Topic {
            name: "history",
            summary: "search the archive and the notes",
            usage: &["porter history (<port> | --project P | --since YYYY-MM-DD) [--json]"],
            arguments: &[("<port>", "activities and notes that used this port")],
            options: &[
                ("--project P", "everything archived or noted in this project"),
                ("--since YYYY-MM-DD", "everything released or noted on or after this date"),
                JSON,
            ],
            note: "Give exactly one of <port>, --project or --since.",
            examples: &["porter history 7602", "porter history --since 2026-11-01"],
            exit: "0 searched (also when nothing is found), 1 refused, 2 no registry",
        },
        Topic {
            name: "adopt",
            summary: "register a project with the ports it listens on now",
            usage: &["porter adopt <path> [--id ID] [--title T] [--skip-port N]... [--json]"],
            arguments: &[(
                "<path>",
                "the project's folder; start the project first, so its ports are found",
            )],
            options: &[
                ("--id ID", "the project id (default: the folder name as a slug: Demo App → demo-app)"),
                ("--title T", "a readable name (default: the folder name)"),
                ("--skip-port N", "a port found in the folder that is not to be adopted; repeat for more"),
                JSON,
            ],
            note: "The first adopt creates the registry.",
            examples: &[
                "porter adopt ~/code/demo-app",
                "porter adopt . --id demo --skip-port 7609",
            ],
            exit: "0 adopted, 1 refused (never 2: the registry is created)",
        },
        Topic {
            name: "migrate",
            summary: "convert a v1 registry into a new v2 registry",
            usage: &["porter migrate <v1-file> [--json]"],
            arguments: &[("<v1-file>", "the v1 registry file; it is left as it is")],
            options: &[JSON],
            note: "Writes the new registry to registry.yaml in Porter's home (~/.porter or PORTER_HOME), or to the file PORTER_REGISTRY names, and only when no file is there yet.",
            examples: &["porter migrate ~/old/port-registry.yaml"],
            exit: "0 written, 1 refused (nothing written), 2 the v1 file is not found",
        },
        Topic {
            name: "status",
            summary: "every service and whether it runs, from the daemon",
            usage: &["porter status [--json]"],
            arguments: &[],
            options: &[(
                "--json",
                "print the daemon's snapshot as JSON, the same the panel receives",
            )],
            note: "",
            examples: &["porter status"],
            exit: "0 shown, 1 a wrong answer from the daemon, 3 the daemon is not running",
        },
        Topic {
            name: "start",
            summary: "start a service through the daemon",
            usage: &["porter start <project/service> [--json]"],
            arguments: &[KEY],
            options: &[JSON],
            note: "The daemon holds the process and writes its log: see porter logs.",
            examples: &["porter start shop/web"],
            exit: LIVE_EXIT,
        },
        Topic {
            name: "stop",
            summary: "stop a service through the daemon",
            usage: &["porter stop <project/service> [--json]"],
            arguments: &[KEY],
            options: &[JSON],
            note: "Answers once the service's port is free.",
            examples: &["porter stop shop/web"],
            exit: LIVE_EXIT,
        },
        Topic {
            name: "logs",
            summary: "a service's log, from the daemon",
            usage: &["porter logs <project/service> [-n N] [-f] [--json]"],
            arguments: &[KEY],
            options: &[
                ("-n N, --lines N", "the last N lines, 1 to 5000 (default: 200)"),
                ("-f, --follow", "keep printing new lines until Ctrl+C; ends with exit 1 when the daemon stops"),
                JSON,
            ],
            note: "",
            examples: &["porter logs shop/web -n 50", "porter logs shop/web -f"],
            exit: LIVE_EXIT,
        },
        Topic {
            name: "ui",
            summary: "open the panel in the browser",
            usage: &["porter ui"],
            arguments: &[],
            options: &[],
            note: "",
            examples: &["porter ui"],
            exit: "0 opened, 1 refused or no browser could be opened, 3 the daemon is not running",
        },
        Topic {
            name: "daemon",
            summary: "run the daemon, or start it at login",
            usage: &[
                "porter daemon install [--keep-env]",
                "porter daemon uninstall",
                "porter daemon run",
            ],
            arguments: &[
                ("install", "start the daemon at login, and now"),
                ("uninstall", "stop the daemon and stop starting it at login; services it started keep running"),
                ("run", "run the daemon and its panel in this terminal"),
            ],
            options: &[(
                "--keep-env",
                "with install: PORTER_HOME, PORTER_REGISTRY and PORTER_PORT this shell leaves unset keep the installed values",
            )],
            note: "",
            examples: &["porter daemon install", "porter daemon uninstall"],
            exit: "0 done, 1 refused, 4 (run) the daemon's port is held by another process",
        },
    ];

    /// The topic of `name`, if it is a command.
    pub fn topic(name: &str) -> Option<&'static Topic> {
        TOPICS.iter().find(|t| t.name == name)
    }

    /// `porter --help`: every command on one line.
    pub fn global() -> String {
        let width = TOPICS.iter().map(|t| t.name.len()).max().unwrap_or(0);
        let mut text = format!(
            "{PROGRAM} — ports and dev services on this computer\n\n\
             usage: {PROGRAM} <command> [arguments] [options]\n\n\
             commands:\n"
        );
        for t in TOPICS {
            text.push_str(&format!("  {PROGRAM} {:<width$}  {}\n", t.name, t.summary));
        }
        text.push_str(&format!(
            "\n{PROGRAM} <command> --help (or {PROGRAM} help <command>) explains one command, with examples.\n\
             {PROGRAM} --version prints the version.\n\n\
             exit codes: 0 done, 1 refused or a mistake in the arguments, 2 no registry,\n\
             \x20 3 the daemon is not running, 4 the daemon's port is held by another process"
        ));
        text
    }

    /// `porter <name> --help`, or `None` for a word that is not a command.
    pub fn command(name: &str) -> Option<String> {
        let t = topic(name)?;
        let mut text = format!("{PROGRAM} {} — {}\n\n", t.name, t.summary);
        for (i, line) in t.usage.iter().enumerate() {
            let head = if i == 0 { "usage:" } else { "      " };
            text.push_str(&format!("{head} {line}\n"));
        }
        let rows = t.arguments.iter().chain(t.options);
        let width = rows.clone().map(|(name, _)| name.len()).max().unwrap_or(0);
        for (title, list) in [("arguments", t.arguments), ("options", t.options)] {
            if list.is_empty() {
                continue;
            }
            text.push_str(&format!("\n{title}:\n"));
            for (name, what) in list {
                text.push_str(&format!("  {name:<width$}  {what}\n"));
            }
        }
        if !t.note.is_empty() {
            text.push_str(&format!("\n{}\n", t.note));
        }
        text.push_str("\nexamples:\n");
        for example in t.examples {
            text.push_str(&format!("  {example}\n"));
        }
        text.push_str(&format!(
            "\nexit codes: {}\n\nall commands: {PROGRAM} --help",
            t.exit
        ));
        Some(text)
    }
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
    pub fn anchor_used_elsewhere(name: &str) -> String {
        format!("the entry defines the anchor &{name}, which other entries use (*{name}); replacing it would break them. Write their values out instead of *{name}")
    }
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
        format!("port {port} is outside the blocks of {project}: give the reason in outside_block (--outside-block REASON with porter add or porter service)")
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
    /// An argument error: the message, then `help` (the command's own help,
    /// or the usage of every command).
    pub fn bad_arguments(detail: impl Display, help: &str) -> String {
        format!("{detail}\n\n{help}")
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
    pub fn starts_with(cmd: &str, cwd: Option<&str>) -> String {
        match cwd {
            Some(cwd) => format!("starts with {cmd} (in {cwd})"),
            None => format!("starts with {cmd}"),
        }
    }
    pub fn starts_container(name: &str) -> String {
        format!("starts the Docker container {name}")
    }
    pub fn starts_compose(service: &str, file: &str) -> String {
        format!("starts compose service {service} of {file}")
    }
    pub const STARTS_NOTHING: &str = "is only reserved";
    pub fn service_created(key: &str, port: u16, how: &str) -> String {
        format!("added {key} on port {port}: it {how}")
    }
    pub fn service_now(key: &str, port: u16, how: &str) -> String {
        format!("{key} on port {port} now {how}")
    }
    pub fn service_replaced(key: &str, port: u16, how: &str) -> String {
        format!(
            "{key} on port {port} now {how}; if it runs, the change takes effect at its next start"
        )
    }
    pub fn renamed(old: &str, new: &str) -> String {
        format!("renamed {old} to {new}")
    }
    pub fn start_it(key: &str) -> String {
        format!("start it: porter start {key}")
    }
    pub fn service_in_activity(key: &str, project: &str, activity: &str, id: &str) -> String {
        format!("{key} is a service of the activity {activity}: describe it with porter add {project} {activity} {id} …")
    }
    pub fn service_needs_port(key: &str) -> String {
        format!("{key} is not in the registry: give --port N (a free port of the project's blocks) to add it")
    }
    pub fn service_port_differs(key: &str, port: u16) -> String {
        format!("{key} is on port {port}: leave out --port, or give {port}. To move it to another port, edit it in the panel")
    }
    pub fn service_described(key: &str, how: &str) -> String {
        format!("{key} already {how}; add --replace to write over it")
    }
    pub fn rename_missing(key: &str) -> String {
        format!("--id renames a service of the registry, and {key} is not there: leave out --id and give the id you want")
    }
    pub fn rename_described(key: &str) -> String {
        format!("--id renames only a reserved service: {key} already says how it starts, and its logs use the name")
    }
    pub fn rename_has_log(key: &str, log: impl Display) -> String {
        format!("--id renames only a service Porter has never started: {key} has a log under this name ({log})")
    }
    /// Before `adopt_hint` lines.
    pub const ADOPT_NEXT: &str = "next, say how each one starts, with the command you use to start it (Porter sees only the process on the port):";
    pub fn adopt_hint(key: &str, listening_now: Option<&str>) -> String {
        match listening_now {
            Some(cmd) => format!("  porter service {key} -- <command>    (listening now: {cmd})"),
            None => format!("  porter service {key} -- <command>"),
        }
    }
    pub fn id_has_log(key: &str, log: impl Display) -> String {
        format!("{key} has a log from an earlier service with this id ({log}); the new one would take it over. Pick another id, or delete that log first")
    }
    pub fn port_booked_by(port: u16, holder: &str, activity: Option<&str>) -> String {
        match activity {
            Some(activity) => format!("port {port} is already booked by {holder} (activity {activity}); pick a free port of the project's blocks"),
            None => format!("port {port} is already booked by {holder}; pick a free port of the project's blocks"),
        }
    }
    pub fn not_an_id(value: &str) -> String {
        format!("{value:?} is not an id: lowercase letters, digits and dashes, starting with a letter or a digit")
    }
    pub fn add_takes_an_activity(key: &str) -> String {
        format!("add takes <project> <activity> <service-id>, for an activity's booked port; for a project's own service use porter service {key}")
    }
    pub fn not_a_service_key(value: &str) -> String {
        format!("give the service as <project>/<service>, as porter list shows it, not {value:?}")
    }
    pub const NEEDS_TARGET: &str =
        "say how the service starts: -- <command>..., --container NAME, or --compose FILE --service S";
    pub const ONE_TARGET: &str = "give only one of -- <command>..., --container, --compose";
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
