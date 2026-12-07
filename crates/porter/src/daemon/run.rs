//! `porter daemon run`: the daemon in the foreground, as launchd, systemd or
//! a test starts it. It honours `PORTER_PORT`, `PORTER_REGISTRY` and
//! `PORTER_HOME` (spec §11.3), so the v0.1 end-to-end tests run against it
//! unchanged.
//!
//! A taken port ends it at once with the holder named: no retry loop, so a
//! service manager that restarts it backs off on its own rules.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;

use super::api::{self, Backend, Options};
use super::docker::Docker;
use super::embed::Assets;
use super::health::Health;
use super::login_env;
use super::supervisor::holder_of;
use super::tick::{Daemon, DaemonOptions, TICK_EVERY};
use crate::paths::{daemon_port, PorterPaths};
use crate::strings::daemon as msg;
use crate::ExitCode;

/// The runtime's worker threads. Measured idle (T11 review N3, a 12-core
/// Mac, 60 s): 14 threads → 4, CPU the same, 0.11 s per minute.
const RUNTIME_WORKERS: usize = 2;

/// How long an own service may take to open its port.
const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Runs until SIGINT or SIGTERM (Ctrl+C or Ctrl+Break on Windows). Problems
/// go to `err`.
pub fn run(err: &mut dyn Write) -> ExitCode {
    #[cfg(windows)]
    let left_console = leave_own_console();
    let paths = match PorterPaths::from_env() {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return (&e).into();
        }
    };
    let port = match daemon_port() {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return (&e).into();
        }
    };
    // From here on, every message also goes to daemon.log: under a service
    // manager nobody reads stderr.
    super::log::to_file(paths.daemon_log.clone());
    let mut say = Say {
        err,
        file: paths.daemon_log.clone(),
    };
    #[cfg(windows)]
    if left_console {
        say.line(msg::LEFT_CONSOLE);
    }
    let file = paths.daemon_log.clone();
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        super::log::append(&file, &format!("panic: {info}"));
        default_hook(info);
    }));
    // Two workers are plenty for one user's panel: the tick and every
    // backend call run on the blocking pool, and an always-on daemon should
    // not hold a thread per core.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(RUNTIME_WORKERS)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            say.line(&e.to_string());
            return ExitCode::User;
        }
    };
    let _guard = runtime.enter();
    // The handlers come before the port: once it accepts a connection, a
    // SIGTERM from a service manager or a test is handled, not fatal.
    let mut stop = match Stop::install() {
        Ok(stop) => stop,
        Err(e) => {
            say.line(&msg::no_signals(&e.to_string()));
            return ExitCode::User;
        }
    };
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                say.line(&msg::port_held(port, &holder_of(port).to_string()));
            } else {
                say.line(&msg::cannot_listen(port, &e.to_string()));
            }
            return bind_refusal(e.kind());
        }
    };
    // Logged as soon as the port is ours, before anything can answer on it:
    // a daemon killed right after its first answer has logged its start.
    say.line(&msg::started_on(env!("CARGO_PKG_VERSION"), port));
    let env = match login_env::login_env() {
        Ok(env) => env,
        Err(e) => {
            say.line(&msg::own_env(&e.to_string()));
            std::env::vars().collect()
        }
    };
    let daemon = match Daemon::new(DaemonOptions {
        paths,
        home: std::env::home_dir(),
        env,
        docker: Docker::connect(),
        health: Health::http(),
        start_timeout: START_TIMEOUT,
    }) {
        Ok(d) => d,
        Err(e) => {
            say.line(&e.to_string());
            return ExitCode::User;
        }
    };
    // Services an earlier daemon started that still run: they are ours again.
    let (readopted, broken) = daemon.adopt();
    for key in readopted {
        say.line(&msg::readopted(&key));
    }
    if let Some(b) = broken {
        say.line(&msg::state_set_aside(
            &b.path.display().to_string(),
            &b.reason,
        ));
    }
    // The first snapshot is ready before the first request, with Docker's
    // containers in it.
    daemon.load_containers();
    daemon.tick();
    let backend: Arc<dyn Backend> = daemon.clone();
    let server = match api::serve(
        listener,
        backend,
        daemon.hub(),
        Assets::embedded(),
        Options {
            port,
            ping_every: api::PING_EVERY,
        },
    ) {
        Ok(s) => s,
        Err(e) => {
            say.line(&msg::cannot_listen(port, &e.to_string()));
            return ExitCode::User;
        }
    };
    let running = daemon.run(TICK_EVERY);
    let signal = runtime.block_on(stop.wait());
    say.line(&msg::stopping_on(signal));
    say.line(msg::STOPPED);
    // Own services keep running: the next daemon adopts them from state.json.
    drop(running);
    drop(server);
    ExitCode::Ok
}

/// Leaves the console when this process is its only one: a console made
/// for the daemon, as a Task Scheduler logon task makes, with a window on
/// the user's desktop. Started from a terminal, the terminal's shell shares
/// the console and the daemon stays. Services get windowless consoles of
/// their own either way (`supervisor::windows::prepare`).
#[cfg(windows)]
fn leave_own_console() -> bool {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut ids = [0u32; 2];
    // SAFETY: a buffer of the length given; FreeConsole is a plain call.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 && FreeConsole() != 0 }
}

/// What the daemon says: to stderr, and timestamped to `daemon.log`.
struct Say<'a> {
    err: &'a mut dyn Write,
    file: PathBuf,
}

impl Say<'_> {
    fn line(&mut self, text: &str) {
        let _ = writeln!(self.err, "{text}");
        super::log::append(&self.file, text);
    }
}

/// SIGINT and SIGTERM (Ctrl+C and Ctrl+Break on Windows), registered when
/// installed: a signal that arrives before [`Stop::wait`] is kept, not lost.
#[cfg(unix)]
struct Stop {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Stop {
    fn install() -> std::io::Result<Stop> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Stop {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    /// Which signal arrived.
    async fn wait(&mut self) -> &'static str {
        tokio::select! {
            _ = self.interrupt.recv() => "SIGINT",
            _ = self.terminate.recv() => "SIGTERM",
        }
    }
}

#[cfg(windows)]
struct Stop {
    ctrl_c: tokio::signal::windows::CtrlC,
    ctrl_break: tokio::signal::windows::CtrlBreak,
}

#[cfg(windows)]
impl Stop {
    fn install() -> std::io::Result<Stop> {
        Ok(Stop {
            ctrl_c: tokio::signal::windows::ctrl_c()?,
            ctrl_break: tokio::signal::windows::ctrl_break()?,
        })
    }

    /// Which event arrived.
    async fn wait(&mut self) -> &'static str {
        tokio::select! {
            _ = self.ctrl_c.recv() => "Ctrl+C",
            _ = self.ctrl_break.recv() => "Ctrl+Break",
        }
    }
}

/// The exit code for a port the daemon cannot bind: 4 when another
/// process holds it, or when the system refuses it (`PermissionDenied`: on
/// Windows a port in an excluded range, or bound exclusively by another
/// process) — a restart cannot help either; 1 otherwise.
fn bind_refusal(kind: std::io::ErrorKind) -> ExitCode {
    match kind {
        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied => ExitCode::PortTaken,
        _ => ExitCode::User,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn a_port_held_or_refused_is_exit_4() {
        assert_eq!(bind_refusal(ErrorKind::AddrInUse), ExitCode::PortTaken);
        assert_eq!(
            bind_refusal(ErrorKind::PermissionDenied),
            ExitCode::PortTaken
        );
        assert_eq!(bind_refusal(ErrorKind::AddrNotAvailable), ExitCode::User);
    }
}
