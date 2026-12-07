//! Every process the daemon starts for itself (`docker compose`, the login
//! shell) — not a service — is built here. On Windows it gets
//! `CREATE_NO_WINDOW`: a daemon that left its console (a logon task's), or
//! one attached for a moment to a service's console while stopping it,
//! would otherwise open a console window for each. Services are started by
//! the supervisor with flags of their own. `tests/daemon_sources.rs` checks
//! that no other `Command::new` appears in the daemon.

use std::ffi::OsStr;

/// `CREATE_NO_WINDOW`, from `Win32::System::Threading`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A blocking command with no console window.
pub fn quiet(program: impl AsRef<OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// An async command with no console window.
pub fn quiet_async(program: impl AsRef<OsStr>) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut command = tokio::process::Command::new(program);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}
