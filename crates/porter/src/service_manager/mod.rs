//! `porter daemon install` / `uninstall` (spec §10, §12): the daemon is
//! started at login and restarted after a crash by the OS service manager —
//! a launchd agent on macOS, a `systemd --user` unit on Linux, a Task
//! Scheduler task "at logon" on Windows. All three run `<porter> daemon run`
//! under the same label stem (`identity.rs`, spec §12a).
//!
//! Each file is rendered from one [`Spec`] and carries [`MARKER`]: a file or
//! task at our place without it belongs to somebody else, and install and
//! uninstall refuse to touch it. Commands (`launchctl`, `systemctl`,
//! `schtasks`) go through a [`Runner`], so the steps are tested with a fake
//! one; nothing is installed by the tests except on CI.
//!
//! Restarts: the daemon exits 4 when its port is held by another process
//! (`ExitCode::PortTaken`), which a restart cannot fix. systemd does not
//! restart on 4; launchd cannot exclude an exit code, so it waits 30 s
//! between restarts. Task Scheduler's `RestartOnFailure` restarts a task
//! that fails to launch, not one whose process exits non-zero: on Windows a
//! crashed daemon starts again at the next logon (measured by
//! `task_restart_on_failure_after_a_failing_exit`; spec open question 5).

mod launchd;
mod systemd;
mod task_scheduler;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub use launchd::render as render_launchd;
pub use systemd::render as render_systemd;
pub use task_scheduler::{render as render_task, write_file as write_task_file};

use crate::strings::service as msg;

/// In every file Porter writes, so it can tell its own from a foreign one.
pub const MARKER: &str = "written by `porter daemon install`";

/// The overrides an installed daemon gets, when set at install time
/// (spec §11.3).
pub const CARRIED_ENV: [&str; 3] = ["PORTER_HOME", "PORTER_REGISTRY", "PORTER_PORT"];

/// What the service runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// `identity::SERVICE_LABEL_STEM`.
    pub label: String,
    /// The `porter` binary, absolute.
    pub exe: PathBuf,
    /// Environment for the daemon (launchd, systemd; a Windows task has
    /// none: it gets the user's environment).
    pub env: Vec<(String, String)>,
    /// `DOMAIN\user` for the Windows task.
    pub user: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Launchd,
    Systemd,
    TaskScheduler,
}

impl Manager {
    /// This platform's service manager.
    pub fn here() -> Manager {
        if cfg!(target_os = "macos") {
            Manager::Launchd
        } else if cfg!(windows) {
            Manager::TaskScheduler
        } else {
            Manager::Systemd
        }
    }
}

/// Where the files go.
#[derive(Debug, Clone)]
pub struct Target {
    pub manager: Manager,
    /// The user's home folder (`~/Library/LaunchAgents`).
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME` or `~/.config` (`systemd/user`).
    pub config_home: PathBuf,
    /// Porter's own folder, where the task's XML is written for schtasks.
    pub porter_home: PathBuf,
    /// The user id for `launchctl … gui/<uid>`.
    pub uid: u32,
    /// How long an uninstall waits for launchd to let go of a booted-out
    /// job ([`STOP_WAIT`]; shorter in tests).
    pub stop_wait: std::time::Duration,
}

/// How long install and uninstall wait for an old job to go and for its
/// port to be released.
pub const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The outcome of one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub ok: bool,
    /// Its standard output and error, for messages.
    pub output: String,
}

/// Runs the service manager's commands.
pub trait Runner {
    fn run(&self, program: &str, args: &[String]) -> io::Result<Ran>;
}

/// The real commands.
pub struct System;

impl Runner for System {
    fn run(&self, program: &str, args: &[String]) -> io::Result<Ran> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()?;
        let mut output = String::from_utf8_lossy(&out.stdout).into_owned();
        output.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(Ran {
            ok: out.status.success(),
            output,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// A file or task at Porter's place that Porter did not write.
    Foreign(String),
    /// A command failed.
    Command {
        line: String,
        output: String,
    },
    /// The service is still loaded or active after its stop: its file is
    /// kept. Holds the label.
    StillRunning(String),
    /// The old daemon `label` was removed but still holds the daemon's port
    /// when the wait ends; the new one is not started.
    PortHeld {
        label: String,
        port: u16,
        holder: String,
    },
    Io(String),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::Foreign(what) => f.write_str(&msg::foreign(what)),
            InstallError::Command { line, output } => {
                f.write_str(&msg::command_failed(line, output.trim()))
            }
            InstallError::StillRunning(label) => f.write_str(&msg::still_running(label)),
            InstallError::PortHeld {
                label,
                port,
                holder,
            } => f.write_str(&msg::old_port_held(label, *port, holder)),
            InstallError::Io(e) => f.write_str(e),
        }
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e.to_string())
    }
}

/// What an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The agent, unit or (removed) task XML file.
    pub file: PathBuf,
    /// What was installed, as the user should look for it: the agent or
    /// unit file, or `task \<label>`.
    pub place: String,
}

/// What an uninstall did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstalled {
    pub was_installed: bool,
    pub file: PathBuf,
}

/// Writes the service and starts it now; replaces Porter's own earlier
/// install, refuses a foreign one.
pub fn install(
    target: &Target,
    spec: &Spec,
    runner: &dyn Runner,
) -> Result<Installed, InstallError> {
    match target.manager {
        Manager::Launchd => launchd::install(target, spec, runner),
        Manager::Systemd => systemd::install(target, spec, runner),
        Manager::TaskScheduler => task_scheduler::install(target, spec, runner),
    }
}

/// Stops the service and removes it; refuses a foreign one.
pub fn uninstall(
    target: &Target,
    label: &str,
    runner: &dyn Runner,
) -> Result<Uninstalled, InstallError> {
    match target.manager {
        Manager::Launchd => launchd::uninstall(target, label, runner),
        Manager::Systemd => systemd::uninstall(target, label, runner),
        Manager::TaskScheduler => task_scheduler::uninstall(target, label, runner),
    }
}

/// The overrides an installed entry carries, for
/// `porter daemon install --keep-env`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledEnv {
    /// The agent or unit they were read from.
    pub file: PathBuf,
    /// [`CARRIED_ENV`] names with their values; of two assignments of one
    /// name, the last.
    pub env: Vec<(String, String)>,
    /// Environment lines the reader could not undo (an entry edited by
    /// hand): their values are not kept.
    pub unreadable: Vec<String>,
}

/// The overrides in the entry Porter installed under `label`. `None` when
/// there is no entry or it is not Porter's, and always on Windows: a task
/// carries no environment of its own. An entry without overrides is
/// `Some` with none.
pub fn installed_env(target: &Target, label: &str) -> Result<Option<InstalledEnv>, InstallError> {
    type Reader = fn(&str) -> (Vec<(String, String)>, Vec<String>);
    let (file, read): (PathBuf, Reader) = match target.manager {
        Manager::Launchd => (launchd::file(target, label), launchd::env_of),
        Manager::Systemd => (systemd::file(target, label), systemd::env_of),
        Manager::TaskScheduler => return Ok(None),
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(InstallError::Io(format!("{}: {e}", file.display()))),
    };
    if !text.contains(MARKER) {
        return Ok(None);
    }
    let (pairs, unreadable) = read(&text);
    let mut env: Vec<(String, String)> = Vec::new();
    for (name, value) in pairs {
        if !CARRIED_ENV.contains(&name.as_str()) {
            continue;
        }
        match env.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => env.push((name, value)),
        }
    }
    Ok(Some(InstalledEnv {
        file,
        env,
        unreadable,
    }))
}

/// What sits at a label's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    Absent,
    /// A file or task Porter wrote.
    Ours,
    /// Somebody else's, named as the user should look for it.
    Foreign(String),
}

/// Whether a service is installed under `label`, and whose it is.
pub fn presence(
    target: &Target,
    label: &str,
    runner: &dyn Runner,
) -> Result<Presence, InstallError> {
    let file = match target.manager {
        Manager::Launchd => launchd::file(target, label),
        Manager::Systemd => systemd::file(target, label),
        Manager::TaskScheduler => {
            return Ok(match task_scheduler::existing(label, runner)? {
                None => Presence::Absent,
                Some(true) => Presence::Ours,
                Some(false) => Presence::Foreign(format!("task {}", task_scheduler::name(label))),
            })
        }
    };
    Ok(match refuse_foreign(&file) {
        Ok(true) => Presence::Ours,
        Ok(false) => Presence::Absent,
        Err(InstallError::Foreign(what)) => Presence::Foreign(what),
        Err(e) => return Err(e),
    })
}

/// The labels in `legacy` Porter's own service is installed under: the
/// same daemon from before a label change (`identity::LEGACY_SERVICE_LABEL_STEMS`).
pub fn legacy_installed(
    target: &Target,
    legacy: &[&str],
    runner: &dyn Runner,
) -> Result<Vec<String>, InstallError> {
    let mut found = Vec::new();
    for label in legacy {
        if presence(target, label, runner)? == Presence::Ours {
            found.push(label.to_string());
        }
    }
    Ok(found)
}

/// Stops and removes Porter's own services under the `legacy` labels;
/// another program's file or task under such a label is left alone. On an
/// error, what was removed before it comes with it.
fn remove_legacy(
    target: &Target,
    keep: &str,
    legacy: &[&str],
    runner: &dyn Runner,
) -> Result<Vec<String>, ReplaceError> {
    let mut removed = Vec::new();
    for label in legacy.iter().filter(|l| **l != keep) {
        let step = presence(target, label, runner).and_then(|p| {
            if p == Presence::Ours {
                uninstall(target, label, runner).map(|_| true)
            } else {
                Ok(false)
            }
        });
        match step {
            Ok(true) => removed.push(label.to_string()),
            Ok(false) => {}
            Err(cause) => return Err(ReplaceError { removed, cause }),
        }
    }
    Ok(removed)
}

/// Whether a port is taken, and by whom: the daemon's port, which an old
/// daemon must release before the new one starts.
pub trait Ports {
    fn listening(&self, port: u16) -> bool;
    /// Who holds it, for the message.
    fn holder(&self, port: u16) -> String;
}

/// The port the daemon of `spec` listens on: its `PORTER_PORT`, or the
/// default.
fn daemon_port(spec: &Spec) -> u16 {
    let value = spec
        .env
        .iter()
        .find(|(name, _)| name == "PORTER_PORT")
        .map(|(_, v)| std::ffi::OsString::from(v));
    crate::paths::resolve_daemon_port(value).unwrap_or(crate::paths::DEFAULT_DAEMON_PORT)
}

/// Pause between probes of the old daemon's port.
const PORT_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);

/// A failed [`install_replacing`]: the old labels already removed, and why
/// it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceError {
    pub removed: Vec<String>,
    pub cause: InstallError,
}

/// [`install`] after a label change: Porter's service under an older label
/// is the same daemon on the same port, so it is stopped and removed
/// first, and the new one starts only once the daemon's port is free
/// (`wait` at most). A foreign file or task at the new place is refused
/// before the old service is touched. Returns the old labels removed.
pub fn install_replacing(
    target: &Target,
    spec: &Spec,
    legacy: &[&str],
    runner: &dyn Runner,
    ports: &dyn Ports,
    wait: std::time::Duration,
) -> Result<(Installed, Vec<String>), ReplaceError> {
    let fail = |removed: &[String], cause| ReplaceError {
        removed: removed.to_vec(),
        cause,
    };
    match presence(target, &spec.label, runner) {
        Ok(Presence::Foreign(what)) => return Err(fail(&[], InstallError::Foreign(what))),
        Ok(_) => {}
        Err(e) => return Err(fail(&[], e)),
    }
    let removed = remove_legacy(target, &spec.label, legacy, runner)?;
    if let Some(label) = removed.last() {
        let port = daemon_port(spec);
        let deadline = std::time::Instant::now() + wait;
        while ports.listening(port) {
            if std::time::Instant::now() >= deadline {
                let cause = InstallError::PortHeld {
                    label: label.clone(),
                    port,
                    holder: ports.holder(port),
                };
                return Err(fail(&removed, cause));
            }
            std::thread::sleep(PORT_PAUSE);
        }
    }
    match install(target, spec, runner) {
        Ok(done) => Ok((done, removed)),
        Err(cause) => Err(fail(&removed, cause)),
    }
}

/// [`uninstall`] of `label` and of Porter's services under the `legacy`
/// labels. Returns the old labels removed.
pub fn uninstall_replacing(
    target: &Target,
    label: &str,
    legacy: &[&str],
    runner: &dyn Runner,
) -> Result<(Uninstalled, Vec<String>), ReplaceError> {
    let done = uninstall(target, label, runner).map_err(|cause| ReplaceError {
        removed: Vec::new(),
        cause,
    })?;
    let removed = remove_legacy(target, label, legacy, runner)?;
    Ok((done, removed))
}

/// Runs a command that must succeed.
fn must(runner: &dyn Runner, program: &str, args: &[String]) -> Result<Ran, InstallError> {
    let ran = runner.run(program, args)?;
    if ran.ok {
        Ok(ran)
    } else {
        Err(InstallError::Command {
            line: format!("{program} {}", args.join(" ")),
            output: ran.output,
        })
    }
}

/// Runs a command whose failure is expected and harmless (stopping what
/// may not be running).
fn may(runner: &dyn Runner, program: &str, args: &[String]) -> Result<(), InstallError> {
    runner.run(program, args)?;
    Ok(())
}

/// Errors when `file` exists and is not one Porter wrote.
fn refuse_foreign(file: &Path) -> Result<bool, InstallError> {
    match std::fs::read_to_string(file) {
        Ok(text) if text.contains(MARKER) => Ok(true),
        Ok(_) => Err(InstallError::Foreign(file.display().to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        // Unreadable, or not text: not ours either.
        Err(_) => Err(InstallError::Foreign(file.display().to_string())),
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Undoes [`xml_escape`].
fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// `&`, `<`, `>`, `"` and `'` as XML entities.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}
