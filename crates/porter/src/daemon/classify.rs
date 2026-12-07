//! Which group a listening process belongs to: a registry project, a foreign
//! process (with an optional "looks like project X" hint), or the system
//! (spec §7.2). A pure function over the process's cwd: no I/O.
//!
//! Rules, each pinned by a named test below:
//! - no cwd → `Foreign { guess: None }`: the cwd is unknown and nothing is
//!   guessed (spec §14 "Windows foreign cwd"; v0.1 counted it as system);
//! - cwd inside a project's path → `Project(id)`, the longest path wins;
//! - cwd inside a system path → `System`; system paths are the built-in OS
//!   list plus `settings.system_paths`;
//! - a project path and a system path both containing the cwd: the more
//!   specific (longer) one wins, a tie goes to the project (v0.1 checked
//!   system first);
//! - cwd in a folder above exactly one project → `Foreign { guess: Some(id) }`;
//!   above several projects (`~`, `~/Projects`) → no guess;
//! - `/` is system on every OS, as an exact match only.
//!
//! Windows and macOS paths compare case-insensitively (NTFS and APFS by
//! default); Windows paths accept both separators and the verbatim `\\?\`
//! and `\\?\UNC\` forms. The built-in Windows folders come from `SystemRoot`,
//! `ProgramFiles` and `ProgramFiles(x86)`, with the `C:\` defaults.
//!
//! Contract with the caller (T8): project paths, system paths and `home`
//! are canonical (`std::fs::canonicalize`; on macOS `/tmp` is
//! `/private/tmp`), the same form as a cwd read from the OS. Paths may
//! start with `~`, which stands for `home`. Nothing here touches the disk.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::discovery::ProcessInfo;

/// The group a process is shown in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// The process runs inside this project's folder.
    Project(String),
    /// Outside every project; `guess` is the one project below its cwd, if any.
    Foreign { guess: Option<String> },
    /// An OS location or one of the user's `system_paths`.
    System,
}

/// Classifies `proc` for the platform this binary runs on.
///
/// `projects` holds (project id, project path) pairs; `system_paths` comes
/// from `settings.system_paths`; `home` is the user's home folder. All of
/// them must be canonical (`std::fs::canonicalize`), as a cwd from the OS
/// is: a symlinked or `/tmp`-style path would never match.
pub fn classify(
    proc: &ProcessInfo,
    projects: &[(String, PathBuf)],
    system_paths: &[PathBuf],
    home: &Path,
) -> Class {
    classify_for(
        Os::current(),
        &|key| std::env::var_os(key),
        proc,
        projects,
        system_paths,
        home,
    )
}

/// Reads an environment variable; injected so tests never touch the
/// process environment.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Path rules differ by OS: built-in system folders and case sensitivity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Os {
    Mac,
    /// Linux and other unix systems.
    Linux,
    Windows,
}

impl Os {
    pub(crate) fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

pub(crate) fn classify_for(
    os: Os,
    env: Env<'_>,
    proc: &ProcessInfo,
    projects: &[(String, PathBuf)],
    system_paths: &[PathBuf],
    home: &Path,
) -> Class {
    let Some(cwd) = proc.cwd.as_deref() else {
        return Class::Foreign { guess: None };
    };
    let cwd = parts(os, cwd, home);

    // The most specific project containing the cwd, as (depth, id).
    let mut inside: Option<(usize, &str)> = None;
    // Projects below the cwd, for the "looks like" hint.
    let mut below: Vec<&str> = Vec::new();
    for (id, path) in projects {
        let path = parts(os, path, home);
        if path.is_empty() {
            continue; // "/" or an empty path contains everything: never a project folder
        }
        if starts_with(&cwd, &path) {
            if inside.is_none_or(|(depth, _)| path.len() > depth) {
                inside = Some((path.len(), id));
            }
        } else if starts_with(&path, &cwd) {
            below.push(id);
        }
    }

    let system_depth = builtin_system(os, env)
        .into_iter()
        .chain(system_paths.iter().map(|p| SystemPath::Prefix(p.clone())))
        .filter_map(|entry| match entry {
            SystemPath::Root => cwd.is_empty().then_some(0),
            SystemPath::Prefix(p) => {
                let p = parts(os, &p, home);
                (!p.is_empty() && starts_with(&cwd, &p)).then_some(p.len())
            }
        })
        .max();

    match (inside, system_depth) {
        (Some((depth, id)), system) if system.is_none_or(|s| depth >= s) => {
            Class::Project(id.to_string())
        }
        (_, Some(_)) => Class::System,
        _ => Class::Foreign {
            guess: match below.as_slice() {
                [only] => Some(only.to_string()),
                _ => None,
            },
        },
    }
}

/// One entry of the built-in or user system list.
enum SystemPath {
    /// `/` itself, never a prefix: it would swallow every path.
    Root,
    /// This folder and everything below it.
    Prefix(PathBuf),
}

/// The OS locations of spec §7.2. Anything else comes from
/// `settings.system_paths`.
fn builtin_system(os: Os, env: Env<'_>) -> Vec<SystemPath> {
    let prefix = |p: &str| SystemPath::Prefix(PathBuf::from(p));
    // A Windows folder from its variable, or the usual place without it.
    let from_env = |key: &str, fallback: &str| {
        SystemPath::Prefix(
            env(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(fallback)),
        )
    };
    let mut list = vec![SystemPath::Root];
    match os {
        Os::Mac => list.push(prefix("~/Library")),
        Os::Linux => list.extend([prefix("/usr"), prefix("/opt")]),
        Os::Windows => list.extend([
            from_env("SystemRoot", r"C:\Windows"),
            from_env("ProgramFiles", r"C:\Program Files"),
            from_env("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        ]),
    }
    list
}

/// A path as a list of components, ready to compare: `~` expanded, empty
/// and `.` components dropped, the text lower-cased on Windows and macOS,
/// and on Windows both separators accepted and the verbatim `\\?\` prefixes
/// removed. `/` becomes the empty list.
fn parts(os: Os, path: &Path, home: &Path) -> Vec<String> {
    let text = path.to_string_lossy();
    let split = |s: &str| -> Vec<String> {
        let pieces: Vec<&str> = match os {
            // `\\?\UNC\server\share` is `\\server\share`, `\\?\C:\x` is `C:\x`:
            // the verbatim forms `std::fs::canonicalize` returns.
            Os::Windows => s
                .strip_prefix(r"\\?\UNC\")
                .or_else(|| s.strip_prefix(r"\\?\"))
                .unwrap_or(s)
                .split(['\\', '/'])
                .collect(),
            Os::Mac | Os::Linux => s.split('/').collect(),
        };
        pieces
            .into_iter()
            .filter(|p| !p.is_empty() && *p != ".")
            .map(|p| match os {
                // Case-insensitive by default: NTFS, and APFS on macOS.
                Os::Windows | Os::Mac => p.to_lowercase(),
                Os::Linux => p.to_string(),
            })
            .collect()
    };
    let mut out = split(&text);
    if out.first().is_some_and(|first| first == "~") {
        let mut expanded = split(&home.to_string_lossy());
        expanded.extend(out.drain(1..));
        out = expanded;
    }
    out
}

/// Whether `path` is `base` or lies below it, component by component.
fn starts_with(path: &[String], base: &[String]) -> bool {
    path.len() >= base.len() && path[..base.len()] == *base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc_in(cwd: Option<&str>) -> ProcessInfo {
        ProcessInfo {
            pid: 4242,
            ppid: Some(4000),
            pgid: Some(4242),
            start_time: 1_700_000_000,
            cwd: cwd.map(PathBuf::from),
            name: "demo-server".into(),
            cpu: 0.0,
            rss: 0,
        }
    }

    fn projects(pairs: &[(&str, &str)]) -> Vec<(String, PathBuf)> {
        pairs
            .iter()
            .map(|(id, p)| (id.to_string(), PathBuf::from(p)))
            .collect()
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    fn on(os: Os, cwd: Option<&str>, projs: &[(&str, &str)], system: &[&str], home: &str) -> Class {
        classify_for(
            os,
            &|_| None,
            &proc_in(cwd),
            &projects(projs),
            &paths(system),
            Path::new(home),
        )
    }

    fn unix(cwd: &str, projs: &[(&str, &str)], system: &[&str]) -> Class {
        on(Os::Linux, Some(cwd), projs, system, "/home/dev")
    }

    fn foreign(guess: Option<&str>) -> Class {
        Class::Foreign {
            guess: guess.map(str::to_string),
        }
    }

    #[test]
    fn classify_system_os_paths_per_platform() {
        let mac = |cwd: &str| on(Os::Mac, Some(cwd), &[], &[], "/Users/dev");
        assert_eq!(mac("/"), Class::System);
        assert_eq!(mac("/Users/dev/Library"), Class::System);
        assert_eq!(
            mac("/Users/dev/Library/Application Support/Demo"),
            Class::System
        );
        assert_eq!(mac("/Users/dev/Librarian"), foreign(None));
        assert_eq!(mac("/Users/dev/code"), foreign(None));

        let linux = |cwd: &str| on(Os::Linux, Some(cwd), &[], &[], "/home/dev");
        assert_eq!(linux("/"), Class::System);
        assert_eq!(linux("/usr"), Class::System);
        assert_eq!(linux("/usr/lib/demo"), Class::System);
        assert_eq!(linux("/opt/demo-tool"), Class::System);
        assert_eq!(linux("/usrlocal"), foreign(None));
        assert_eq!(linux("/home/dev/code"), foreign(None));

        let win = |cwd: &str| on(Os::Windows, Some(cwd), &[], &[], r"C:\Users\dev");
        assert_eq!(win(r"C:\Windows\System32"), Class::System);
        assert_eq!(win(r"C:\Program Files\Demo"), Class::System);
        assert_eq!(win(r"C:\Program Files (x86)\Demo"), Class::System);
        assert_eq!(win(r"c:\windows"), Class::System, "case-insensitive");
        assert_eq!(win("C:/Windows/System32"), Class::System, "forward slashes");
        assert_eq!(win(r"C:\WindowsApps"), foreign(None));
        assert_eq!(win(r"C:\Users\dev\code"), foreign(None));
    }

    #[test]
    fn slash_is_system_only_as_exact_match() {
        assert_eq!(unix("/", &[], &[]), Class::System);
        assert_eq!(unix("/srv/demo", &[], &[]), foreign(None));
        assert_eq!(
            on(Os::Mac, Some("/srv/demo"), &[], &[], "/Users/dev"),
            foreign(None)
        );
    }

    #[test]
    fn classify_user_system_paths_setting() {
        let system = ["/home/dev/.agent-tool", "~/.other-tool"];
        assert_eq!(unix("/home/dev/.agent-tool", &[], &system), Class::System);
        assert_eq!(
            unix("/home/dev/.agent-tool/bin", &[], &system),
            Class::System
        );
        assert_eq!(
            unix("/home/dev/.other-tool/run", &[], &system),
            Class::System,
            "~ expands"
        );
        assert_eq!(
            unix("/home/dev/.agent-toolbox", &[], &system),
            foreign(None)
        );
        assert_eq!(unix("/home/dev/.agent-tool/bin", &[], &[]), foreign(None));
    }

    #[test]
    fn classify_guess_by_cwd_prefix() {
        let projs = [
            ("shop", "/home/dev/work/shop"),
            ("shop-admin", "/home/dev/work/shop/admin"),
            ("blog", "~/work/blog"),
        ];
        // Inside a project: the longest path wins.
        assert_eq!(
            unix("/home/dev/work/shop", &projs, &[]),
            Class::Project("shop".into())
        );
        assert_eq!(
            unix("/home/dev/work/shop/web", &projs, &[]),
            Class::Project("shop".into())
        );
        assert_eq!(
            unix("/home/dev/work/shop/admin/src", &projs, &[]),
            Class::Project("shop-admin".into())
        );
        assert_eq!(
            unix("/home/dev/work/blog/site", &projs, &[]),
            Class::Project("blog".into()),
            "~ expands"
        );
        // A sibling folder that only shares the text prefix is not inside.
        assert_eq!(unix("/home/dev/work/shop-old", &projs, &[]), foreign(None));
        // A folder above exactly one project hints at it.
        assert_eq!(
            on(
                Os::Linux,
                Some("/home/dev/clients"),
                &[("crm", "/home/dev/clients/acme/crm")],
                &[],
                "/home/dev"
            ),
            foreign(Some("crm"))
        );
        // A folder above several projects hints at none.
        assert_eq!(unix("/home/dev/work", &projs, &[]), foreign(None));
        assert_eq!(unix("/home/dev", &projs, &[]), foreign(None));
    }

    #[test]
    fn project_more_specific_than_system_path_wins() {
        let system = ["/home/dev/.agent-tool"];
        let projs = [("demo", "/home/dev/.agent-tool/worktrees/demo")];
        assert_eq!(
            unix("/home/dev/.agent-tool/worktrees/demo/web", &projs, &system),
            Class::Project("demo".into())
        );
        assert_eq!(
            unix("/home/dev/.agent-tool/cache", &projs, &system),
            Class::System
        );
        // A system path inside a project is more specific than the project.
        let projs = [("demo", "/home/dev/demo")];
        let system = ["/home/dev/demo/.cache"];
        assert_eq!(
            unix("/home/dev/demo/.cache/x", &projs, &system),
            Class::System
        );
    }

    #[test]
    fn windows_cwd_missing_is_reported_not_guessed() {
        let projs = [("demo", "/home/dev/demo")];
        for os in [Os::Mac, Os::Linux, Os::Windows] {
            assert_eq!(
                on(os, None, &projs, &[], "/home/dev"),
                foreign(None),
                "{os:?}"
            );
        }
        // Also through the public entry point for this platform.
        assert_eq!(
            classify(
                &proc_in(None),
                &projects(&projs),
                &[],
                Path::new("/home/dev")
            ),
            foreign(None)
        );
    }

    #[test]
    fn classify_path_with_spaces_and_unicode() {
        let projs = [("anna", "/home/dev/my project/Анна")];
        assert_eq!(
            unix("/home/dev/my project/Анна/web app", &projs, &[]),
            Class::Project("anna".into())
        );
        assert_eq!(
            unix("/home/dev/my project", &projs, &[]),
            foreign(Some("anna"))
        );
        assert_eq!(unix("/home/dev/my project/Анн", &projs, &[]), foreign(None));

        let projs = [("anna", r"C:\Users\Анна Мария\my project")];
        let win = |cwd: &str| on(Os::Windows, Some(cwd), &projs, &[], r"C:\Users\Анна Мария");
        assert_eq!(
            win(r"c:\users\анна мария\My Project\web"),
            Class::Project("anna".into())
        );
        assert_eq!(win(r"C:\Users\Анна Мария"), foreign(Some("anna")));
    }

    #[test]
    fn trailing_separators_are_ignored() {
        let projs = [("demo", "/home/dev/demo/")];
        assert_eq!(
            unix("/home/dev/demo/web/", &projs, &[]),
            Class::Project("demo".into())
        );
        let projs = [("demo", r"D:\code\demo\")];
        assert_eq!(
            on(
                Os::Windows,
                Some(r"D:\code\demo"),
                &projs,
                &[],
                r"C:\Users\dev"
            ),
            Class::Project("demo".into())
        );
    }

    #[test]
    fn windows_verbatim_prefixes_are_stripped() {
        let win = |cwd: &str, project: &str| {
            on(
                Os::Windows,
                Some(cwd),
                &[("demo", project)],
                &[],
                r"C:\Users\dev",
            )
        };
        assert_eq!(
            win(r"\\?\C:\code\demo\web", r"C:\code\demo"),
            Class::Project("demo".into())
        );
        assert_eq!(
            win(r"C:\code\demo\web", r"\\?\C:\code\demo"),
            Class::Project("demo".into())
        );
        assert_eq!(
            win(
                r"\\?\UNC\fileserver\share\demo\web",
                r"\\fileserver\share\demo"
            ),
            Class::Project("demo".into())
        );
        assert_eq!(
            on(
                Os::Windows,
                Some(r"\\?\C:\Windows\System32"),
                &[],
                &[],
                r"C:\Users\dev"
            ),
            Class::System
        );
    }

    #[test]
    fn mac_paths_compare_case_insensitively() {
        // APFS is case-insensitive by default: ~/Code and ~/code are one folder.
        let projs = [("app", "/Users/dev/Code/app")];
        assert_eq!(
            on(
                Os::Mac,
                Some("/Users/dev/code/app/web"),
                &projs,
                &[],
                "/Users/dev"
            ),
            Class::Project("app".into())
        );
        assert_eq!(
            on(
                Os::Mac,
                Some("/users/dev/library/caches"),
                &[],
                &[],
                "/Users/dev"
            ),
            Class::System
        );
        // Linux file systems are case-sensitive.
        assert_eq!(
            on(
                Os::Linux,
                Some("/home/dev/code/app"),
                &[("app", "/home/dev/Code/app")],
                &[],
                "/home/dev"
            ),
            foreign(None)
        );
    }

    #[test]
    fn windows_system_folders_come_from_the_environment() {
        let env = |key: &str| match key {
            "SystemRoot" => Some(OsString::from(r"D:\Win")),
            "ProgramFiles" => Some(OsString::from(r"D:\Apps")),
            "ProgramFiles(x86)" => Some(OsString::from(r"D:\Apps32")),
            _ => None,
        };
        let win = |cwd: &str| {
            classify_for(
                Os::Windows,
                &env,
                &proc_in(Some(cwd)),
                &[],
                &[],
                Path::new(r"C:\Users\dev"),
            )
        };
        assert_eq!(win(r"D:\Win\System32"), Class::System);
        assert_eq!(win(r"D:\Apps\Demo"), Class::System);
        assert_eq!(win(r"D:\Apps32\Demo"), Class::System);
        assert_eq!(
            win(r"C:\Windows\System32"),
            foreign(None),
            "the environment replaces the fallback"
        );
        // Without the variables the C:\ defaults apply (classify_system_os_paths_per_platform).
    }
}
