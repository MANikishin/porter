//! Where Porter keeps its files (spec §5.1) and which port the daemon uses.
//!
//! Overrides (spec §11.3): `PORTER_HOME` replaces `~/.porter`,
//! `PORTER_REGISTRY` points at a registry file anywhere, `PORTER_PORT`
//! replaces 7720. A bad value is an error, never a silent default: a typo in
//! a test environment must not reach a live daemon on 7720.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::strings;

/// Port of the daemon when `PORTER_PORT` is not set.
pub const DEFAULT_DAEMON_PORT: u16 = 7720;

/// Lowest port Porter accepts: it never binds privileged ports.
pub const MIN_DAEMON_PORT: u16 = 1024;

/// Every file Porter reads or writes, resolved once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PorterPaths {
    pub home: PathBuf,
    pub registry: PathBuf,
    pub lock: PathBuf,
    pub state: PathBuf,
    pub logs: PathBuf,
    pub daemon_log: PathBuf,
}

/// Why the paths or the port could not be resolved. The CLI maps every
/// variant to exit code 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathsError {
    /// Neither `PORTER_HOME` nor the user's home folder is known.
    NoHome,
    /// `PORTER_PORT` is not a port number from 1024 to 65535.
    InvalidPort { value: String },
}

impl fmt::Display for PathsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathsError::NoHome => f.write_str(strings::NO_HOME_FOLDER),
            PathsError::InvalidPort { value } => f.write_str(&strings::invalid_port(value)),
        }
    }
}

impl std::error::Error for PathsError {}

impl PorterPaths {
    /// Resolves the paths from the process environment and the user's home.
    pub fn from_env() -> Result<PorterPaths, PathsError> {
        PorterPaths::resolve(|key| std::env::var_os(key), std::env::home_dir())
    }

    /// The pure core of [`PorterPaths::from_env`]: `var` reads an environment
    /// variable, `user_home` is the user's home folder.
    pub fn resolve(
        var: impl Fn(&str) -> Option<OsString>,
        user_home: Option<PathBuf>,
    ) -> Result<PorterPaths, PathsError> {
        let set = |key: &str| var(key).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = match set("PORTER_HOME") {
            Some(home) => home,
            None => user_home
                .filter(|h| !h.as_os_str().is_empty())
                .ok_or(PathsError::NoHome)?
                .join(".porter"),
        };
        let registry = set("PORTER_REGISTRY").unwrap_or_else(|| home.join("registry.yaml"));
        Ok(PorterPaths {
            lock: home.join("registry.lock"),
            state: home.join("state.json"),
            logs: home.join("logs"),
            daemon_log: home.join("daemon.log"),
            registry,
            home,
        })
    }
}

/// A path as a program expects it from a shell: on Windows without the
/// verbatim `\\?\` prefix whenever the plain form names the same file
/// (`dunce`), and without `.` components. A verbatim cwd breaks npm and
/// cmd, and `std::fs::canonicalize` returns one on Windows.
pub fn plain(path: &Path) -> PathBuf {
    dunce::simplified(path).components().collect()
}

/// `std::fs::canonicalize` in the plain form; the path itself, plain, when
/// it cannot be resolved (it does not exist yet).
pub fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| plain(path))
}

/// The daemon's port: `PORTER_PORT` or 7720.
pub fn daemon_port() -> Result<u16, PathsError> {
    resolve_daemon_port(std::env::var_os("PORTER_PORT"))
}

/// The pure core of [`daemon_port`]. An empty value counts as unset, like the
/// other overrides; anything that is not a port from 1024 to 65535 is an error.
pub fn resolve_daemon_port(value: Option<OsString>) -> Result<u16, PathsError> {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Ok(DEFAULT_DAEMON_PORT);
    };
    value
        .to_str()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|port| *port >= MIN_DAEMON_PORT)
        .ok_or_else(|| PathsError::InvalidPort {
            value: value.to_string_lossy().into_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        move |key| map.get(key).cloned()
    }

    fn user_home() -> PathBuf {
        PathBuf::from("/home/demo-user")
    }

    #[test]
    fn paths_default_under_home() {
        let p = PorterPaths::resolve(env(&[]), Some(user_home())).unwrap();
        let home = user_home().join(".porter");
        assert_eq!(p.home, home);
        assert_eq!(p.registry, home.join("registry.yaml"));
        assert_eq!(p.lock, home.join("registry.lock"));
        assert_eq!(p.state, home.join("state.json"));
        assert_eq!(p.logs, home.join("logs"));
        assert_eq!(p.daemon_log, home.join("daemon.log"));
    }

    #[test]
    fn paths_honour_porter_home() {
        let custom = "/tmp/demo porter/Анна";
        let p = PorterPaths::resolve(env(&[("PORTER_HOME", custom)]), Some(user_home())).unwrap();
        let home = PathBuf::from(custom);
        assert_eq!(p.home, home);
        assert_eq!(p.registry, home.join("registry.yaml"));
        assert_eq!(p.lock, home.join("registry.lock"));
        assert_eq!(p.state, home.join("state.json"));
        assert_eq!(p.logs, home.join("logs"));
        assert_eq!(p.daemon_log, home.join("daemon.log"));
    }

    #[test]
    fn paths_honour_porter_registry() {
        let file = "/srv/demo/my registry.yaml";
        let p = PorterPaths::resolve(env(&[("PORTER_REGISTRY", file)]), Some(user_home())).unwrap();
        assert_eq!(p.registry, PathBuf::from(file));
        // Only the registry moves; everything else stays in the home folder.
        assert_eq!(p.home, user_home().join(".porter"));
        assert_eq!(p.lock, user_home().join(".porter").join("registry.lock"));
    }

    #[test]
    fn empty_overrides_count_as_unset() {
        let p = PorterPaths::resolve(
            env(&[("PORTER_HOME", ""), ("PORTER_REGISTRY", "")]),
            Some(user_home()),
        );
        assert_eq!(p, PorterPaths::resolve(env(&[]), Some(user_home())));
        assert_eq!(resolve_daemon_port(Some(OsString::new())), Ok(7720));
    }

    #[test]
    fn daemon_port_default_7720() {
        assert_eq!(resolve_daemon_port(None), Ok(7720));
    }

    #[test]
    fn daemon_port_honours_porter_port() {
        assert_eq!(resolve_daemon_port(Some(OsString::from("7723"))), Ok(7723));
        assert_eq!(resolve_daemon_port(Some(OsString::from("1024"))), Ok(1024));
        assert_eq!(
            resolve_daemon_port(Some(OsString::from("65535"))),
            Ok(65535)
        );
    }

    #[test]
    fn daemon_port_rejects_invalid_value() {
        for bad in ["abc", "77 20", "0", "70000", "-1", "7720x"] {
            let err = resolve_daemon_port(Some(OsString::from(bad))).unwrap_err();
            assert_eq!(
                err,
                PathsError::InvalidPort {
                    value: bad.to_string()
                },
                "{bad:?}"
            );
            let message = err.to_string();
            assert!(message.contains("PORTER_PORT"), "{message}");
            assert!(message.contains(bad), "{message}");
        }
    }

    #[test]
    fn daemon_port_rejects_privileged_port() {
        for bad in ["1", "80", "443", "1023"] {
            assert_eq!(
                resolve_daemon_port(Some(OsString::from(bad))),
                Err(PathsError::InvalidPort {
                    value: bad.to_string()
                }),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn paths_without_home_is_an_error() {
        let err = PorterPaths::resolve(env(&[]), None).unwrap_err();
        assert_eq!(err, PathsError::NoHome);
        assert!(err.to_string().contains("PORTER_HOME"));
        // PORTER_HOME alone is enough.
        let p = PorterPaths::resolve(env(&[("PORTER_HOME", "/srv/demo-home")]), None).unwrap();
        assert_eq!(p.home, PathBuf::from("/srv/demo-home"));
    }
}
