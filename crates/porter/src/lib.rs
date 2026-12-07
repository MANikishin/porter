//! Porter v2: one binary for the CLI and the daemon. See
//! `docs/architecture/c3-components.md`, section "v2".

pub mod cli;
pub mod clock;
pub mod daemon;
pub mod identity;
pub mod net;
pub mod paths;
pub mod registry;
pub mod service_manager;
pub mod strings;

/// Process exit codes (spec §6). Every command maps its outcome to one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitCode {
    /// Success.
    Ok = 0,
    /// Validation or user error.
    User = 1,
    /// The registry file was not found.
    NoRegistry = 2,
    /// The command needs the daemon and it is not running.
    NoDaemon = 3,
    /// `porter daemon run`: its port is held by another process. A service
    /// manager must not restart on it, since a restart cannot help.
    PortTaken = 4,
}

impl From<ExitCode> for std::process::ExitCode {
    fn from(code: ExitCode) -> Self {
        std::process::ExitCode::from(code as u8)
    }
}

/// Paths and port errors are user errors (exit 1): fix the environment.
impl From<&paths::PathsError> for ExitCode {
    fn from(_: &paths::PathsError) -> Self {
        ExitCode::User
    }
}

#[cfg(test)]
mod tests {
    use super::ExitCode;
    use crate::paths::PathsError;

    #[test]
    fn paths_errors_exit_1() {
        assert_eq!(ExitCode::from(&PathsError::NoHome), ExitCode::User);
        let port = PathsError::InvalidPort {
            value: "abc".into(),
        };
        assert_eq!(ExitCode::from(&port), ExitCode::User);
    }

    #[test]
    fn exit_codes_match_spec() {
        assert_eq!(ExitCode::Ok as u8, 0);
        assert_eq!(ExitCode::User as u8, 1);
        assert_eq!(ExitCode::NoRegistry as u8, 2);
        assert_eq!(ExitCode::NoDaemon as u8, 3);
    }
}
