//! The command line: arguments → a [`Command`] → the code that runs it.
//! `local` holds the commands that only touch the registry and never need
//! the daemon (spec §4).
//!
//! Parsing uses `lexopt`, which prints nothing of its own: every message comes
//! from `crate::strings`. One loop collects positionals, value options and the
//! arguments after `--` (the command of `porter add`); each command then
//! takes what it accepts and refuses the rest.

pub mod local;
pub mod remote;
pub mod service;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use lexopt::{Arg, Parser, ValueExt};

use crate::registry::history::Query;
use crate::registry::model::{DockerTarget, Health, Service, ServiceKind};
use crate::strings::{self, cli as msg};
use crate::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Version,
    /// `porter --help` (`None`), or one command's help.
    Help(Option<&'static str>),
    Check {
        file: Option<PathBuf>,
        json: bool,
    },
    List {
        project: Option<String>,
        json: bool,
    },
    Book {
        project: String,
        activity: String,
        ports: usize,
        title: Option<String>,
        json: bool,
    },
    Add {
        project: String,
        activity: String,
        service: Service,
        json: bool,
    },
    Release {
        project: String,
        activity: String,
        json: bool,
    },
    History {
        query: Query,
        json: bool,
    },
    Adopt {
        path: PathBuf,
        id: Option<String>,
        title: Option<String>,
        /// Ports found in the folder that are not to be adopted.
        skip: Vec<u16>,
        json: bool,
    },
    Migrate {
        file: Option<PathBuf>,
        json: bool,
    },
    /// `porter daemon run`: the daemon in the foreground.
    DaemonRun,
    /// `porter daemon install [--keep-env]`.
    DaemonInstall {
        /// Overrides this shell leaves unset come from the installed entry.
        keep_env: bool,
    },
    DaemonUninstall,
    Status {
        json: bool,
    },
    Start {
        key: String,
        json: bool,
    },
    Stop {
        key: String,
        json: bool,
    },
    Logs {
        key: String,
        lines: Option<usize>,
        follow: bool,
        json: bool,
    },
    Ui,
    /// `porter service <project>/<service> …` (POR-47).
    Service {
        project: String,
        id: String,
        port: Option<u16>,
        new_id: Option<String>,
        replace: bool,
        /// Its `port` is 0 until the registry gives it one.
        service: Service,
        json: bool,
    },
}

/// What one command line holds, before the command picks from it.
#[derive(Default)]
struct Parts {
    json: bool,
    /// `-f` / `--follow` (`porter logs`).
    follow: bool,
    /// `--keep-env` (`porter daemon install`).
    keep_env: bool,
    /// `--replace` (`porter service`).
    replace: bool,
    positional: Vec<String>,
    options: BTreeMap<String, Vec<String>>,
    /// Everything after `--`.
    tail: Vec<String>,
}

impl Parts {
    /// The value of `--name`, at most once.
    fn one(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.options.remove(name) {
            None => Ok(None),
            Some(mut values) if values.len() == 1 => Ok(values.pop()),
            Some(_) => Err(msg::given_twice(name)),
        }
    }
    fn many(&mut self, name: &str) -> Vec<String> {
        self.options.remove(name).unwrap_or_default()
    }
    /// Exactly `names.len()` positionals.
    fn positionals(&mut self, names: &[&str]) -> Result<Vec<String>, String> {
        if self.positional.len() < names.len() {
            return Err(msg::missing_argument(names[self.positional.len()]));
        }
        if self.positional.len() > names.len() {
            return Err(msg::unexpected_argument(&self.positional[names.len()]));
        }
        Ok(std::mem::take(&mut self.positional))
    }
    /// Refuses whatever this command did not take.
    fn done(self) -> Result<(), String> {
        if self.follow {
            return Err(msg::unknown_short('f'));
        }
        if self.keep_env {
            return Err(msg::unknown_long("keep-env"));
        }
        if self.replace {
            return Err(msg::unknown_long("replace"));
        }
        if let Some(name) = self.options.keys().next() {
            return Err(msg::unknown_long(name));
        }
        if let Some(arg) = self.tail.first() {
            return Err(msg::unexpected_argument(arg));
        }
        Ok(())
    }
}

/// Long options that take no value. `-f` is `--follow`, `-h` is `--help`.
const FLAG_OPTIONS: &[&str] = &["json", "follow", "keep-env", "replace", "help"];

/// Long options that take a value. `-n N` is `--lines N`.
const VALUE_OPTIONS: &[&str] = &[
    "lines",
    "ports",
    "title",
    "port",
    "cwd",
    "env",
    "health",
    "container",
    "compose",
    "service",
    "project",
    "since",
    "id",
    "skip-port",
    "outside-block",
];

/// Turns the arguments (without the program name) into a command, or into the
/// message to print before the usage.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    let tail: Vec<OsString> = match args.iter().position(|a| a == "--") {
        Some(i) => {
            let tail = args.split_off(i + 1);
            args.pop();
            tail
        }
        None => Vec::new(),
    };
    if let Some(help) = help_request(&args) {
        return help;
    }
    let mut p = Parser::from_args(args);
    let name = match p.next().map_err(describe)? {
        None => return Ok(Command::Help(None)),
        Some(Arg::Short('V')) | Some(Arg::Long("version")) => return Ok(Command::Version),
        Some(Arg::Value(v)) => v.string().map_err(describe)?,
        Some(other) => return Err(unexpected(other)),
    };
    let mut parts = Parts {
        tail: tail
            .into_iter()
            .map(|a| a.string().map_err(describe))
            .collect::<Result<_, _>>()?,
        ..Parts::default()
    };
    while let Some(arg) = p.next().map_err(describe)? {
        match arg {
            Arg::Short('f') => parts.follow = true,
            // Reached only through a bundle such as `-fh`, which the help
            // pre-scan does not take apart.
            Arg::Short('h') => return help_topic(&name),
            Arg::Long(flag) if FLAG_OPTIONS.contains(&flag) => match flag {
                "json" => parts.json = true,
                "follow" => parts.follow = true,
                "keep-env" => parts.keep_env = true,
                "replace" => parts.replace = true,
                "help" => return help_topic(&name),
                other => unreachable!("flag --{other} has no field"),
            },
            // `-n N` of `porter logs`, kept under its long name.
            Arg::Short('n') => {
                let value = p.value().map_err(describe)?.string().map_err(describe)?;
                parts.options.entry("lines".into()).or_default().push(value);
            }
            Arg::Long(option) if VALUE_OPTIONS.contains(&option) => {
                let option = option.to_string();
                let value = p.value().map_err(describe)?.string().map_err(describe)?;
                parts.options.entry(option).or_default().push(value);
            }
            Arg::Value(v) => parts.positional.push(v.string().map_err(describe)?),
            other => return Err(unexpected(other)),
        }
    }
    let json = parts.json;
    let command = match name.as_str() {
        "check" => {
            let file = optional_positional(&mut parts)?;
            Command::Check {
                file: file.map(PathBuf::from),
                json,
            }
        }
        "migrate" => {
            let file = optional_positional(&mut parts)?;
            Command::Migrate {
                file: file.map(PathBuf::from),
                json,
            }
        }
        "list" => Command::List {
            project: optional_positional(&mut parts)?,
            json,
        },
        "book" => {
            let [project, activity]: [String; 2] = parts
                .positionals(&["project", "activity"])?
                .try_into()
                .expect("two");
            let ports = parts
                .one("ports")?
                .ok_or_else(|| msg::missing_option("--ports"))?;
            let ports = ports
                .parse::<usize>()
                .map_err(|_| msg::not_a_count(&ports))?;
            Command::Book {
                project,
                activity,
                ports,
                title: parts.one("title")?,
                json,
            }
        }
        "add" => {
            // `porter add shop/web`: a project's own service.
            if let Some(key) = parts.positional.first().filter(|k| k.contains('/')) {
                return Err(msg::add_takes_an_activity(key));
            }
            let [project, activity, id]: [String; 3] = parts
                .positionals(&["project", "activity", "service-id"])?
                .try_into()
                .expect("three");
            let port = parts
                .one("port")?
                .ok_or_else(|| msg::missing_option("--port"))?;
            let service = service_spec(&mut parts, id, Some(port))?;
            Command::Add {
                project,
                activity,
                service,
                json,
            }
        }
        "service" => {
            let [key]: [String; 1] = parts
                .positionals(&["project/service"])?
                .try_into()
                .expect("one");
            let Some((project, id)) = key
                .split_once('/')
                .filter(|(p, s)| !p.is_empty() && !s.is_empty() && !s.contains('/'))
            else {
                return Err(msg::not_a_service_key(&key));
            };
            let (project, id) = (project.to_string(), id.to_string());
            // A bad `--id` is named before anything else is checked.
            let new_id = parts.one("id")?;
            if let Some(new_id) = new_id
                .as_deref()
                .filter(|n| !crate::registry::adopt::is_id(n))
            {
                return Err(msg::not_an_id(new_id));
            }
            let port = parts.one("port")?;
            let service = service_spec(&mut parts, id.clone(), port)?;
            Command::Service {
                project,
                port: (service.port != 0).then_some(service.port),
                id,
                new_id,
                replace: std::mem::take(&mut parts.replace),
                service,
                json,
            }
        }
        "release" => {
            let [project, activity]: [String; 2] = parts
                .positionals(&["project", "activity"])?
                .try_into()
                .expect("two");
            Command::Release {
                project,
                activity,
                json,
            }
        }
        "history" => {
            let port = optional_positional(&mut parts)?;
            let project = parts.one("project")?;
            let since = parts.one("since")?;
            let query = match (port, project, since) {
                (Some(port), None, None) => {
                    Query::Port(port.parse().map_err(|_| msg::not_a_port(&port))?)
                }
                (None, Some(project), None) => Query::Project(project),
                (None, None, Some(since)) => {
                    if !is_date(&since) {
                        return Err(msg::not_a_date(&since));
                    }
                    Query::Since(since)
                }
                _ => return Err(msg::HISTORY_ONE_QUERY.into()),
            };
            Command::History { query, json }
        }
        "adopt" => {
            let [path]: [String; 1] = parts.positionals(&["path"])?.try_into().expect("one");
            let mut skip = Vec::new();
            for port in parts.many("skip-port") {
                skip.push(port.parse::<u16>().map_err(|_| msg::not_a_port(&port))?);
            }
            Command::Adopt {
                path: PathBuf::from(path),
                id: parts.one("id")?,
                title: parts.one("title")?,
                skip,
                json,
            }
        }
        "daemon" => {
            if json {
                return Err(msg::unknown_long("json"));
            }
            match std::mem::take(&mut parts.positional).as_slice() {
                [sub] if sub == "run" => Command::DaemonRun,
                [sub] if sub == "install" => Command::DaemonInstall {
                    keep_env: std::mem::take(&mut parts.keep_env),
                },
                [sub] if sub == "uninstall" => Command::DaemonUninstall,
                [] => return Err(msg::needs_subcommand("daemon")),
                [other, ..] => return Err(msg::unexpected_argument(other)),
            }
        }
        "status" => {
            parts.positionals(&[])?;
            Command::Status { json }
        }
        "start" | "stop" => {
            let [key]: [String; 1] = parts
                .positionals(&["project/service"])?
                .try_into()
                .expect("one");
            if name == "start" {
                Command::Start { key, json }
            } else {
                Command::Stop { key, json }
            }
        }
        "logs" => {
            let [key]: [String; 1] = parts
                .positionals(&["project/service"])?
                .try_into()
                .expect("one");
            let lines = match parts.one("lines")? {
                Some(n) => Some(
                    n.parse::<usize>()
                        .ok()
                        .filter(|n| (1..=5000).contains(n))
                        .ok_or_else(|| msg::not_a_line_count(&n))?,
                ),
                None => None,
            };
            Command::Logs {
                key,
                lines,
                follow: std::mem::take(&mut parts.follow),
                json,
            }
        }
        "ui" => {
            if json {
                return Err(msg::unknown_long("json"));
            }
            parts.positionals(&[])?;
            Command::Ui
        }
        other => return Err(msg::unknown_command(other)),
    };
    parts.done()?;
    Ok(command)
}

/// `porter help [command]`, or `-h` / `--help` anywhere before `--` (after
/// it, the words are the command of `porter add`). Found before the full
/// parse, so a mistake elsewhere on the line does not hide the help. A value
/// of an option (`--title --help`) is not a request for help. `None` when the
/// line asks for no help.
fn help_request(args: &[OsString]) -> Option<Result<Command, String>> {
    let words: Vec<&str> = args.iter().map(|a| a.to_str().unwrap_or("")).collect();
    let mut flag = false;
    let mut positional = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match words[i] {
            "-h" | "--help" => flag = true,
            "-n" => i += 1,
            w if w
                .strip_prefix("--")
                .is_some_and(|name| VALUE_OPTIONS.contains(&name)) =>
            {
                i += 1
            }
            w if !w.starts_with('-') => positional.push(w),
            _ => {}
        }
        i += 1;
    }
    let topic = help_topic;
    if words.first() == Some(&"help") {
        return Some(match positional.as_slice() {
            [_] => Ok(Command::Help(None)),
            [_, name] => topic(name),
            [_, _, extra, ..] => Err(msg::unexpected_argument(extra)),
            [] => unreachable!("\"help\" is the first word"),
        });
    }
    if !flag {
        return None;
    }
    Some(match positional.first() {
        None => Ok(Command::Help(None)),
        Some(name) => topic(name),
    })
}

/// The help of command `name`; `porter help help` is the list of commands.
fn help_topic(name: &str) -> Result<Command, String> {
    if name == "help" {
        return Ok(Command::Help(None));
    }
    match strings::help::topic(name) {
        Some(t) => Ok(Command::Help(Some(t.name))),
        None => Err(msg::unknown_command(name)),
    }
}

fn optional_positional(parts: &mut Parts) -> Result<Option<String>, String> {
    match parts.positional.len() {
        0 => Ok(None),
        1 => Ok(parts.positional.pop()),
        _ => Err(msg::unexpected_argument(&parts.positional[1])),
    }
}

/// A real calendar date written `YYYY-MM-DD` (`2026-02-30` is not one).
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && s.parse::<jiff::civil::Date>().is_ok()
}

/// The service of `porter add` and `porter service`: `port` (the value of
/// `--port`, 0 when there is none), one of `-- <cmd>…`, `--container`,
/// `--compose` with `--service`, and the optional fields.
fn service_spec(parts: &mut Parts, id: String, port: Option<String>) -> Result<Service, String> {
    let port = match port {
        Some(port) => port
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or_else(|| msg::not_a_port(&port))?,
        None => 0,
    };
    let title = parts.one("title")?;
    let outside_block = parts.one("outside-block")?;
    let cwd = parts.one("cwd")?;
    let health = parts.one("health")?.map(|http| Health { http });
    let mut env = BTreeMap::new();
    for pair in parts.many("env") {
        let (k, v) = pair
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .ok_or_else(|| msg::bad_env(&pair))?;
        env.insert(k.to_string(), v.to_string());
    }
    let cmd = std::mem::take(&mut parts.tail);
    let container = parts.one("container")?;
    let compose = parts.one("compose")?;
    let compose_service = parts.one("service")?;
    let kind = match (cmd.is_empty(), container, compose, compose_service) {
        (false, None, None, None) => ServiceKind::Process {
            cmd,
            cwd: cwd.clone(),
        },
        (true, Some(name), None, None) => ServiceKind::Docker(DockerTarget::Container(name)),
        (true, None, Some(file), Some(service)) => {
            ServiceKind::Docker(DockerTarget::Compose { file, service })
        }
        (true, None, Some(_), None) => return Err(msg::missing_option("--service")),
        (true, None, None, None) => return Err(msg::NEEDS_TARGET.into()),
        _ => return Err(msg::ONE_TARGET.into()),
    };
    if cwd.is_some() && !matches!(kind, ServiceKind::Process { .. }) {
        return Err(msg::CWD_ONLY_PROCESS.into());
    }
    Ok(Service {
        port,
        id,
        title,
        kind,
        env,
        health,
        outside_block,
    })
}

fn unexpected(arg: Arg<'_>) -> String {
    match arg {
        Arg::Short(c) => msg::unknown_short(c),
        Arg::Long(name) => msg::unknown_long(name),
        Arg::Value(v) => msg::unexpected_argument(&v.to_string_lossy()),
    }
}

fn describe(e: lexopt::Error) -> String {
    match e {
        lexopt::Error::UnexpectedValue { option, .. } => msg::takes_no_value(&option),
        lexopt::Error::NonUnicodeValue(v) => msg::not_text(&v.to_string_lossy()),
        lexopt::Error::MissingValue { option } => msg::needs_value(&option.unwrap_or_default()),
        lexopt::Error::UnexpectedOption(o) => msg::unknown_long(o.trim_start_matches('-')),
        lexopt::Error::UnexpectedArgument(v) => msg::unexpected_argument(&v.to_string_lossy()),
        // Only produced by parser features this module does not use.
        other => other.to_string(),
    }
}

/// Runs one command. Output goes to `out`, problems to `err`.
pub fn run(
    args: impl IntoIterator<Item = OsString>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let args: Vec<OsString> = args.into_iter().collect();
    let command = match parse_args(args.iter().cloned()) {
        Ok(c) => c,
        Err(message) => {
            // A mistake in a known command shows that command's help.
            let help = args
                .first()
                .and_then(|a| a.to_str())
                .and_then(strings::help::command)
                .unwrap_or_else(strings::usage);
            let _ = writeln!(err, "{}", msg::bad_arguments(message, &help));
            return ExitCode::User;
        }
    };
    match command {
        Command::Version => {
            let _ = writeln!(out, "{}", strings::version_line(env!("CARGO_PKG_VERSION")));
            ExitCode::Ok
        }
        Command::Help(topic) => {
            let text = match topic {
                Some(name) => strings::help::command(name).unwrap_or_else(strings::usage),
                None => strings::usage(),
            };
            let _ = writeln!(out, "{text}");
            ExitCode::Ok
        }
        Command::Check { file, json } => local::check(file, json, out, err),
        Command::List { project, json } => local::list(project.as_deref(), json, out, err),
        Command::Book {
            project,
            activity,
            ports,
            title,
            json,
        } => local::book(&project, &activity, ports, title, json, out, err),
        Command::Add {
            project,
            activity,
            service,
            json,
        } => local::add(&project, &activity, service, json, out, err),
        Command::Release {
            project,
            activity,
            json,
        } => local::release(&project, &activity, json, out, err),
        Command::History { query, json } => local::history(&query, json, out, err),
        Command::Adopt {
            path,
            id,
            title,
            skip,
            json,
        } => local::adopt(&path, id, title, &skip, json, out, err),
        Command::Migrate { file, json } => local::migrate(file, json, out, err),
        Command::DaemonRun => crate::daemon::run::run(err),
        Command::DaemonInstall { keep_env } => service::install(keep_env, out, err),
        Command::DaemonUninstall => service::uninstall(out, err),
        Command::Status { json } => remote::status(json, out, err),
        Command::Start { key, json } => remote::action(true, &key, json, out, err),
        Command::Stop { key, json } => remote::action(false, &key, json, out, err),
        Command::Logs {
            key,
            lines,
            follow,
            json,
        } => remote::logs(&key, lines, follow, json, out, err),
        Command::Ui => remote::ui(out, err),
        Command::Service {
            project,
            id,
            port,
            new_id,
            replace,
            service,
            json,
        } => local::service(
            crate::registry::service::Request {
                project,
                id,
                port,
                new_id,
                replace,
                service,
                logged: Vec::new(),
            },
            json,
            out,
            err,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_daemon_install_with_keep_env() {
        assert_eq!(
            parse_args(args(&["daemon", "install"])),
            Ok(Command::DaemonInstall { keep_env: false })
        );
        assert_eq!(
            parse_args(args(&["daemon", "install", "--keep-env"])),
            Ok(Command::DaemonInstall { keep_env: true })
        );
        for other in [
            &["daemon", "run", "--keep-env"][..],
            &["list", "--keep-env"],
        ] {
            assert_eq!(
                parse_args(args(other)),
                Err(msg::unknown_long("keep-env")),
                "{other:?}"
            );
        }
    }

    #[test]
    fn parses_check_and_list() {
        assert_eq!(
            parse_args(args(&["check"])),
            Ok(Command::Check {
                file: None,
                json: false
            })
        );
        assert_eq!(
            parse_args(args(&["check", "--json", "my registry.yaml"])),
            Ok(Command::Check {
                file: Some("my registry.yaml".into()),
                json: true
            })
        );
        assert_eq!(
            parse_args(args(&["list", "demo", "--json"])),
            Ok(Command::List {
                project: Some("demo".into()),
                json: true
            })
        );
        assert_eq!(parse_args(args(&[])), Ok(Command::Help(None)));
        assert_eq!(parse_args(args(&["-V"])), Ok(Command::Version));
    }

    #[test]
    fn parses_the_registry_commands() {
        assert_eq!(
            parse_args(args(&[
                "book", "shop", "stand", "--ports", "2", "--title", "a stand", "--json"
            ])),
            Ok(Command::Book {
                project: "shop".into(),
                activity: "stand".into(),
                ports: 2,
                title: Some("a stand".into()),
                json: true
            })
        );
        let Ok(Command::Add { service, .. }) = parse_args(args(&[
            "add", "shop", "stand", "web", "--port", "41001", "--cwd", "./web", "--env", "A=1",
            "--env", "B=x=y", "--", "npm", "run", "--json",
        ])) else {
            panic!()
        };
        // After `--` everything is the command, `--json` included.
        assert_eq!(
            service.kind,
            ServiceKind::Process {
                cmd: vec!["npm".into(), "run".into(), "--json".into()],
                cwd: Some("./web".into())
            }
        );
        assert_eq!(service.env.get("B").map(String::as_str), Some("x=y"));
        let Ok(Command::Add { service, .. }) = parse_args(args(&[
            "add",
            "shop",
            "stand",
            "db",
            "--port",
            "41002",
            "--compose",
            "compose.yaml",
            "--service",
            "db",
        ])) else {
            panic!()
        };
        assert_eq!(
            service.kind,
            ServiceKind::Docker(DockerTarget::Compose {
                file: "compose.yaml".into(),
                service: "db".into()
            })
        );
        assert_eq!(
            parse_args(args(&["history", "41005"])),
            Ok(Command::History {
                query: Query::Port(41005),
                json: false
            })
        );
        assert_eq!(
            parse_args(args(&["history", "--since", "2026-11-01"])),
            Ok(Command::History {
                query: Query::Since("2026-11-01".into()),
                json: false
            })
        );
        assert_eq!(
            parse_args(args(&["adopt", "~/code/x", "--id", "x"])),
            Ok(Command::Adopt {
                path: "~/code/x".into(),
                id: Some("x".into()),
                title: None,
                skip: vec![],
                json: false
            })
        );
    }

    #[test]
    fn adopt_takes_repeated_skip_ports() {
        assert_eq!(
            parse_args(args(&[
                "adopt",
                "~/code/x",
                "--skip-port",
                "3001",
                "--skip-port",
                "3002"
            ])),
            Ok(Command::Adopt {
                path: "~/code/x".into(),
                id: None,
                title: None,
                skip: vec![3001, 3002],
                json: false
            })
        );
        assert_eq!(
            parse_args(args(&["adopt", "x", "--skip-port", "no"])),
            Err(msg::not_a_port("no"))
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        assert_eq!(
            parse_args(args(&["check", "--x"])),
            Err("unknown option --x".into())
        );
        assert_eq!(
            parse_args(args(&["list", "a", "b"])),
            Err("unexpected argument \"b\"".into())
        );
        assert_eq!(
            parse_args(args(&["check", "--json=yes"])),
            Err("--json takes no value".into())
        );
        assert_eq!(
            parse_args(args(&["nope"])),
            Err("unknown command \"nope\"".into())
        );
        assert_eq!(
            parse_args(args(&["book", "shop"])),
            Err("missing <activity>".into())
        );
        assert_eq!(
            parse_args(args(&["book", "shop", "s", "--ports", "x"])),
            Err("--ports: \"x\" is not a number".into())
        );
        assert_eq!(
            parse_args(args(&["release", "a", "b", "--title", "t"])),
            Err("unknown option --title".into())
        );
        assert_eq!(
            parse_args(args(&["list", "--", "x"])),
            Err("unexpected argument \"x\"".into())
        );
        assert_eq!(
            parse_args(args(&["history", "41005", "--project", "p"])),
            Err(msg::HISTORY_ONE_QUERY.into())
        );
        assert_eq!(
            parse_args(args(&["history", "--since", "26-11-01"])),
            Err(msg::not_a_date("26-11-01"))
        );
        assert!(parse_args(args(&[
            "add",
            "p",
            "a",
            "s",
            "--port",
            "1",
            "--container",
            "c",
            "--",
            "x"
        ]))
        .is_err());
        assert_eq!(
            parse_args(args(&[
                "add",
                "p",
                "a",
                "s",
                "--port",
                "1",
                "--container",
                "c",
                "--cwd",
                "."
            ])),
            Err(msg::CWD_ONLY_PROCESS.into())
        );
        assert_eq!(
            parse_args(args(&[
                "add", "p", "a", "s", "--port", "1", "--env", "=x", "--", "x"
            ])),
            Err(msg::bad_env("=x"))
        );
        assert_eq!(
            parse_args(args(&["history", "--since", "2026-02-30"])),
            Err(msg::not_a_date("2026-02-30"))
        );
        assert_eq!(
            parse_args(args(&["history", "--since", "2026-13-01"])),
            Err(msg::not_a_date("2026-13-01"))
        );
    }

    #[test]
    fn every_command_has_help_of_its_own() {
        for topic in strings::help::TOPICS {
            let name = topic.name;
            for form in [
                &[name, "--help"][..],
                &[name, "-h"],
                &["help", name],
                &["-h", name],
            ] {
                assert_eq!(
                    parse_args(args(form)),
                    Ok(Command::Help(Some(name))),
                    "{form:?}"
                );
            }
        }
        for global in [&[][..], &["--help"], &["-h"], &["help"]] {
            assert_eq!(parse_args(args(global)), Ok(Command::Help(None)));
        }
    }

    #[test]
    fn help_anywhere_before_the_double_dash_is_the_commands() {
        for form in [
            &["book", "shop", "--help"][..],
            &["book", "shop", "s", "--ports", "2", "-h"],
            // An argument error before the flag does not hide the help.
            &["book", "--frobnicate", "--help"],
            &["book", "--ports", "x", "--help"],
        ] {
            assert_eq!(
                parse_args(args(form)),
                Ok(Command::Help(Some("book"))),
                "{form:?}"
            );
        }
        assert_eq!(
            parse_args(args(&["daemon", "install", "--help"])),
            Ok(Command::Help(Some("daemon")))
        );
        assert_eq!(
            parse_args(args(&["logs", "a/b", "-n", "5", "--help"])),
            Ok(Command::Help(Some("logs")))
        );
    }

    #[test]
    fn help_that_is_a_value_or_after_the_double_dash_is_not_help() {
        // The value of an option.
        assert_eq!(
            parse_args(args(&[
                "book", "shop", "s", "--ports", "1", "--title", "--help"
            ])),
            Ok(Command::Book {
                project: "shop".into(),
                activity: "s".into(),
                ports: 1,
                title: Some("--help".into()),
                json: false
            })
        );
        // After `--` it belongs to the command of `porter add` (AGENTS.md).
        let Ok(Command::Add { service, .. }) = parse_args(args(&[
            "add", "shop", "stand", "web", "--port", "7602", "--", "npm", "run", "dev", "--help",
            "-h",
        ])) else {
            panic!()
        };
        assert_eq!(
            service.kind,
            ServiceKind::Process {
                cmd: vec![
                    "npm".into(),
                    "run".into(),
                    "dev".into(),
                    "--help".into(),
                    "-h".into()
                ],
                cwd: None
            }
        );
    }

    #[test]
    fn help_for_an_unknown_command_is_an_error() {
        assert_eq!(
            parse_args(args(&["help", "nope"])),
            Err(msg::unknown_command("nope"))
        );
        assert_eq!(
            parse_args(args(&["nope", "--help"])),
            Err(msg::unknown_command("nope"))
        );
        assert_eq!(
            parse_args(args(&["help", "book", "list"])),
            Err(msg::unexpected_argument("list"))
        );
    }

    /// Splits an example line the way a shell would, for the simple quoting
    /// the examples use.
    fn words(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        let mut started = false;
        for c in line.chars() {
            match c {
                '"' => {
                    quoted = !quoted;
                    started = true;
                }
                ' ' if !quoted => {
                    if started {
                        words.push(std::mem::take(&mut word));
                        started = false;
                    }
                }
                c => {
                    word.push(c);
                    started = true;
                }
            }
        }
        if started {
            words.push(word);
        }
        words
    }

    #[test]
    fn every_example_in_the_help_parses_as_its_command() {
        for topic in strings::help::TOPICS {
            assert!(!topic.examples.is_empty(), "{}", topic.name);
            for example in topic.examples {
                let words = words(example);
                assert_eq!(words[0], "porter", "{example}");
                assert_eq!(words[1], topic.name, "{example}");
                let parsed = parse_args(words[1..].iter().map(OsString::from));
                assert!(
                    matches!(parsed, Ok(ref c) if !matches!(c, Command::Help(_))),
                    "{example}: {parsed:?}"
                );
            }
        }
    }

    /// Whether `command` (its first example) accepts `--option`.
    fn accepts(topic: &strings::help::Topic, option: &str) -> bool {
        let example = words(topic.examples[0]);
        let mut line = vec![example[1].clone(), format!("--{option}")];
        if VALUE_OPTIONS.contains(&option) {
            line.push("x".into());
        }
        line.extend(example[2..].iter().cloned());
        !matches!(
            parse_args(line.iter().map(OsString::from)),
            Err(ref e) if e.starts_with("unknown option")
        )
    }

    /// The options a topic's rows name, as exact tokens (`-n N, --lines N`
    /// names `--lines`).
    fn rows(topic: &strings::help::Topic) -> Vec<String> {
        topic
            .options
            .iter()
            .flat_map(|(name, _)| name.split([' ', ',']))
            .filter(|w| w.len() > 2 && w.starts_with("--"))
            .map(|w| w.trim_start_matches("--").to_string())
            .collect()
    }

    #[test]
    fn every_option_a_command_takes_has_a_row_in_its_help() {
        for topic in strings::help::TOPICS {
            let rows = rows(topic);
            for option in VALUE_OPTIONS.iter().chain(FLAG_OPTIONS) {
                if *option == "help" {
                    continue;
                }
                let accepted = accepts(topic, option);
                assert_eq!(
                    accepted,
                    rows.iter().any(|r| r == option),
                    "porter {}: the parser {} --{option}, but its help {}",
                    topic.name,
                    if accepted { "takes" } else { "refuses" },
                    if accepted {
                        "has no row for it"
                    } else {
                        "has a row for it"
                    },
                );
            }
            // A row for an option the parser does not know at all.
            for row in &rows {
                assert!(
                    VALUE_OPTIONS.contains(&row.as_str()) || FLAG_OPTIONS.contains(&row.as_str()),
                    "porter {}: --{row}",
                    topic.name
                );
            }
        }
    }

    #[test]
    fn bundled_short_flags_still_ask_for_help() {
        assert_eq!(
            parse_args(args(&["logs", "a/b", "-fh"])),
            Ok(Command::Help(Some("logs")))
        );
        assert_eq!(
            parse_args(args(&["nope", "-fh"])),
            Err(msg::unknown_command("nope"))
        );
    }

    #[test]
    fn help_help_is_the_list() {
        assert_eq!(parse_args(args(&["help", "help"])), Ok(Command::Help(None)));
        // Options after `help` are ignored; `--json` does not change help.
        for form in [
            &["help", "book", "--json"][..],
            &["book", "--help", "--json"],
        ] {
            assert_eq!(
                parse_args(args(form)),
                Ok(Command::Help(Some("book"))),
                "{form:?}"
            );
        }
    }

    #[test]
    fn parses_service() {
        let Ok(Command::Service {
            project,
            id,
            port,
            new_id,
            replace,
            service,
            json,
        }) = parse_args(args(&[
            "service",
            "shop/node",
            "--id",
            "web",
            "--replace",
            "--cwd",
            "./web",
            "--json",
            "--",
            "npm",
            "run",
            "dev",
            "--help",
        ]))
        else {
            panic!()
        };
        assert_eq!((project.as_str(), id.as_str()), ("shop", "node"));
        assert_eq!(
            (port, new_id.as_deref(), replace, json),
            (None, Some("web"), true, true)
        );
        assert_eq!(
            service.kind,
            ServiceKind::Process {
                cmd: vec!["npm".into(), "run".into(), "dev".into(), "--help".into()],
                cwd: Some("./web".into())
            }
        );
        let Ok(Command::Service { port, service, .. }) = parse_args(args(&[
            "service",
            "shop/db",
            "--port",
            "7603",
            "--container",
            "shop-db",
        ])) else {
            panic!()
        };
        assert_eq!(port, Some(7603));
        assert_eq!(
            service.kind,
            ServiceKind::Docker(DockerTarget::Container("shop-db".into()))
        );
    }

    #[test]
    fn service_and_add_point_to_each_other() {
        for bad in ["shop", "shop/", "/web", "shop/web/x"] {
            assert_eq!(
                parse_args(args(&["service", bad, "--", "x"])),
                Err(msg::not_a_service_key(bad)),
                "{bad}"
            );
        }
        assert_eq!(
            parse_args(args(&["service", "shop/web"])),
            Err(msg::NEEDS_TARGET.into())
        );
        // A bad `--id` is named first, before the missing target.
        for bad in ["", "Web", "-web", "a b"] {
            assert_eq!(
                parse_args(args(&["service", "shop/web", "--id", bad])),
                Err(msg::not_an_id(bad)),
                "{bad:?}"
            );
        }
        let Ok(Command::Add { service, .. }) = parse_args(args(&[
            "add",
            "shop",
            "stand",
            "w",
            "--port",
            "7601",
            "--outside-block",
            "why",
            "--",
            "x",
        ])) else {
            panic!()
        };
        assert_eq!(service.outside_block.as_deref(), Some("why"));
        assert_eq!(
            parse_args(args(&["service", "shop/web", "--port", "0", "--", "x"])),
            Err(msg::not_a_port("0"))
        );
        assert_eq!(
            parse_args(args(&["add", "shop/web", "--port", "7601", "--", "x"])),
            Err(msg::add_takes_an_activity("shop/web"))
        );
        // `--replace` and `--id` belong to `service` (and `--id` to adopt).
        assert_eq!(
            parse_args(args(&[
                "add",
                "shop",
                "stand",
                "web",
                "--port",
                "1",
                "--replace",
                "--",
                "x"
            ])),
            Err(msg::unknown_long("replace"))
        );
    }

    #[test]
    fn parses_daemon_run() {
        assert_eq!(parse_args(args(&["daemon", "run"])), Ok(Command::DaemonRun));
        assert_eq!(
            parse_args(args(&["daemon"])),
            Err("daemon needs a subcommand".into())
        );
        assert_eq!(
            parse_args(args(&["daemon", "stop"])),
            Err("unexpected argument \"stop\"".into())
        );
        assert_eq!(
            parse_args(args(&["daemon", "run", "--json"])),
            Err("unknown option --json".into())
        );
        assert_eq!(
            parse_args(args(&["daemon", "run", "--title", "x"])),
            Err("unknown option --title".into())
        );
    }
}
