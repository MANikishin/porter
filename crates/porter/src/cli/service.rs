//! `porter daemon install` and `porter daemon uninstall`: the only setup
//! step after installing the binary (spec §12). The work is in
//! `crate::service_manager`; this file builds its inputs from the
//! environment and prints the outcome.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::identity::{LEGACY_SERVICE_LABEL_STEMS, SERVICE_LABEL_STEM};
use crate::paths::PorterPaths;
use crate::service_manager::{
    self, Manager, Ports, ReplaceError, Runner, Spec, System, Target, CARRIED_ENV,
};
use crate::strings::service as msg;
use crate::ExitCode;

/// The spec for this binary: `exe` runs `daemon run` with the overrides set
/// now (`var`), paths among them made absolute against `cwd`, since the
/// service starts elsewhere.
pub fn spec_from(
    var: impl Fn(&str) -> Option<OsString>,
    exe: PathBuf,
    cwd: &Path,
    user: String,
) -> Spec {
    let mut env = Vec::new();
    for name in CARRIED_ENV {
        let Some(value) = var(name).filter(|v| !v.is_empty()) else {
            continue;
        };
        let value = if name == "PORTER_PORT" {
            value.to_string_lossy().into_owned()
        } else {
            crate::paths::plain(&cwd.join(PathBuf::from(value)))
                .display()
                .to_string()
        };
        env.push((name.to_string(), value));
    }
    Spec {
        label: SERVICE_LABEL_STEM.to_string(),
        exe,
        env,
        user,
    }
}

/// The path the service records for the binary at `canonical`.
///
/// Homebrew keeps a formula's files under a folder per version
/// (`<prefix>/Cellar/<formula>/<version>/bin/porter`), which `brew upgrade`
/// and `brew cleanup` delete; `<prefix>/opt/<formula>` is a link Homebrew
/// moves to each new version. A Cellar path is recorded through `opt` when
/// that link resolves (`resolve`) to this very binary; otherwise the
/// canonical path stays, since recording `opt` would start another build.
/// Other version-keyed layouts (mise or asdf install folders) are not
/// handled: their shims are scripts, not links, and a service has to run
/// the binary itself.
pub fn stable_exe(canonical: &Path, resolve: impl Fn(&Path) -> Option<PathBuf>) -> PathBuf {
    let parts: Vec<Component> = canonical.components().collect();
    let Some(i) = parts.iter().rposition(|c| c.as_os_str() == "Cellar") else {
        return canonical.to_path_buf();
    };
    // Cellar, formula, version, then at least the file itself.
    if parts.len() < i + 4 {
        return canonical.to_path_buf();
    }
    let mut opt: PathBuf = parts[..i].iter().collect();
    opt.push("opt");
    opt.push(parts[i + 1]);
    opt.extend(&parts[i + 3..]);
    if resolve(&opt).as_deref() == Some(canonical) {
        opt
    } else {
        canonical.to_path_buf()
    }
}

/// The path to record for the running binary `exe`: canonical, then
/// [`stable_exe`] against the real file system.
pub fn service_exe(exe: &Path) -> PathBuf {
    stable_exe(&crate::paths::canonical(exe), existing_target)
}

/// What `path` resolves to on disk, if it exists.
fn existing_target(path: &Path) -> Option<PathBuf> {
    dunce::canonicalize(path).ok()
}

fn target(manager: Manager, porter_home: PathBuf) -> Result<Target, String> {
    let home = std::env::home_dir().ok_or_else(|| crate::strings::NO_HOME_FOLDER.to_string())?;
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    #[cfg(unix)]
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    Ok(Target {
        manager,
        home,
        config_home,
        porter_home,
        uid,
        stop_wait: service_manager::STOP_WAIT,
    })
}

fn porter_home(err: &mut dyn Write) -> Result<PathBuf, ExitCode> {
    match PorterPaths::from_env() {
        Ok(p) => Ok(p.home),
        Err(e) => {
            let _ = writeln!(err, "{e}");
            Err((&e).into())
        }
    }
}

/// `var` with the overrides it leaves unset (or empty) taken from `kept`.
pub fn with_kept<'a>(
    var: impl Fn(&str) -> Option<OsString> + 'a,
    kept: &'a [(String, String)],
) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name: &str| {
        var(name).filter(|v| !v.is_empty()).or_else(|| {
            kept.iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| OsString::from(v))
        })
    }
}

/// The names `kept` supplies because `var` leaves them unset or empty; an
/// error when the port among them is not a port, so nothing is removed or
/// installed with it.
pub fn taken_from_entry(
    var: impl Fn(&str) -> Option<OsString>,
    kept: &[(String, String)],
) -> Result<Vec<&str>, String> {
    let taken: Vec<&str> = kept
        .iter()
        .filter(|(n, _)| var(n).filter(|v| !v.is_empty()).is_none())
        .map(|(n, _)| n.as_str())
        .collect();
    for (name, value) in kept {
        if name == "PORTER_PORT"
            && taken.contains(&"PORTER_PORT")
            && crate::paths::resolve_daemon_port(Some(OsString::from(value))).is_err()
        {
            return Err(msg::kept_port_invalid(value));
        }
    }
    Ok(taken)
}

/// `porter daemon install`; with `keep_env`, the overrides of the entry
/// already installed stay unless this shell sets them (the install scripts
/// re-run it after an upgrade from a shell that may not have them).
pub fn install(keep_env: bool, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let home = match porter_home(err) {
        Ok(h) => h,
        Err(code) => return code,
    };
    let manager = Manager::here();
    let target = match target(manager, home) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::User;
        }
    };
    let kept = if keep_env {
        // The entry under this label, or else one under a label it
        // replaces: right after the label change only the old one exists.
        // The first Porter entry found is the one, overrides or not.
        let mut found = None;
        for label in
            std::iter::once(SERVICE_LABEL_STEM).chain(LEGACY_SERVICE_LABEL_STEMS.iter().copied())
        {
            match service_manager::installed_env(&target, label) {
                Ok(Some(entry)) => {
                    found = Some(entry);
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    return ExitCode::User;
                }
            }
        }
        match found {
            Some(entry) => {
                for line in &entry.unreadable {
                    let _ = writeln!(
                        err,
                        "{}",
                        msg::unreadable_env(&entry.file.display().to_string(), line)
                    );
                }
                entry.env
            }
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => service_exe(&exe),
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::User;
        }
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => format!(r"{domain}\{name}"),
        (_, Ok(name)) => name,
        _ => String::new(),
    };
    let taken = match taken_from_entry(|k| std::env::var_os(k), &kept) {
        Ok(taken) => taken,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::User;
        }
    };
    if !taken.is_empty() {
        let _ = writeln!(out, "{}", msg::kept_env(&taken.join(", ")));
    }
    let var = with_kept(|k| std::env::var_os(k), &kept);
    let spec = spec_from(var, exe, &cwd, user);
    if manager == Manager::TaskScheduler && !spec.env.is_empty() {
        let names: Vec<&str> = spec.env.iter().map(|(n, _)| n.as_str()).collect();
        let _ = writeln!(err, "{}", msg::task_env(&names.join(", ")));
    }
    match service_manager::install_replacing(
        &target,
        &spec,
        LEGACY_SERVICE_LABEL_STEMS,
        &System,
        &LivePorts,
        OLD_PORT_WAIT,
    ) {
        Ok((done, removed)) => {
            for old in removed {
                let _ = writeln!(out, "{}", msg::legacy_removed(&old));
            }
            let _ = writeln!(
                out,
                "{}",
                msg::installed(&spec.label, manager_name(manager), &done.place)
            );
            ExitCode::Ok
        }
        Err(e) => replace_failed(e, Some(msg::INSTALL_AGAIN), out, err),
    }
}

pub fn uninstall(out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let home = match porter_home(err) {
        Ok(h) => h,
        Err(code) => return code,
    };
    let manager = Manager::here();
    let target = match target(manager, home) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::User;
        }
    };
    match service_manager::uninstall_replacing(
        &target,
        SERVICE_LABEL_STEM,
        LEGACY_SERVICE_LABEL_STEMS,
        &System,
    ) {
        Ok((done, removed)) => {
            for old in &removed {
                let _ = writeln!(out, "{}", msg::uninstalled(old));
            }
            if done.was_installed {
                let _ = writeln!(out, "{}", msg::uninstalled(SERVICE_LABEL_STEM));
            } else if removed.is_empty() {
                let _ = writeln!(out, "{}", msg::not_installed(SERVICE_LABEL_STEM));
            }
            ExitCode::Ok
        }
        Err(e) => replace_failed(e, None, out, err),
    }
}

/// How long install waits for an old daemon to release the daemon's port.
const OLD_PORT_WAIT: Duration = service_manager::STOP_WAIT;

/// The machine's ports, for the wait after an old daemon is removed.
struct LivePorts;

impl Ports for LivePorts {
    fn listening(&self, port: u16) -> bool {
        crate::net::is_listening(port)
    }
    fn holder(&self, port: u16) -> String {
        crate::daemon::supervisor::holder_of(port).to_string()
    }
}

/// Prints what was removed before a failure, the failure, and, when an
/// old daemon is gone already, `again` (install: run it again).
fn replace_failed(
    e: ReplaceError,
    again: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    for old in &e.removed {
        let _ = writeln!(out, "{}", msg::legacy_removed(old));
    }
    let _ = writeln!(err, "{}", e.cause);
    if let Some(again) = again.filter(|_| !e.removed.is_empty()) {
        let _ = writeln!(err, "{again}");
    }
    ExitCode::User
}

/// A note for `porter status`: Porter's daemon is still installed under an
/// older label, which `porter daemon install` moves. Nothing when there is
/// none or the check cannot be made (it is only a note).
pub fn legacy_note() -> Option<String> {
    let home = PorterPaths::from_env().ok()?.home;
    let target = target(Manager::here(), home).ok()?;
    legacy_note_for(&target, &System)
}

/// [`legacy_note`] for a given target. Not on Task Scheduler: the check
/// costs a `schtasks` query on every `status` there, while install and
/// uninstall still move the task.
pub fn legacy_note_for(target: &Target, runner: &dyn Runner) -> Option<String> {
    if target.manager == Manager::TaskScheduler {
        return None;
    }
    let found =
        service_manager::legacy_installed(target, LEGACY_SERVICE_LABEL_STEMS, runner).ok()?;
    let old = found.first()?;
    Some(msg::legacy_left(old, SERVICE_LABEL_STEM))
}

fn manager_name(m: Manager) -> &'static str {
    match m {
        Manager::Launchd => "launchd agent",
        Manager::Systemd => "systemd user unit",
        Manager::TaskScheduler => "Task Scheduler task",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records nothing and answers every command `ok`, except
    /// `launchctl print` (the job is gone).
    struct Quiet;
    impl Runner for Quiet {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<service_manager::Ran> {
            Ok(service_manager::Ran {
                ok: !(program == "launchctl" && args.first().is_some_and(|a| a == "print")),
                output: String::new(),
            })
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("porter-legacy-note-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn target_in(manager: Manager, dir: &Path) -> Target {
        Target {
            manager,
            home: dir.join("home"),
            config_home: dir.join("home").join(".config"),
            porter_home: dir.join("porter"),
            uid: 501,
            stop_wait: Duration::from_millis(300),
        }
    }

    /// The note names the old label while Porter's agent is still there, and
    /// is gone once it is not.
    #[test]
    fn the_note_names_a_daemon_left_under_the_old_label() {
        let dir = temp("launchd");
        let t = target_in(Manager::Launchd, &dir);
        assert_eq!(legacy_note_for(&t, &Quiet), None);
        let old = Spec {
            label: LEGACY_SERVICE_LABEL_STEMS[0].into(),
            exe: PathBuf::from("/opt/example/porter"),
            env: Vec::new(),
            user: String::new(),
        };
        let file = t
            .home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{}.plist", old.label));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, service_manager::render_launchd(&old)).unwrap();
        let note = legacy_note_for(&t, &Quiet).unwrap();
        assert!(note.contains("org.example.porter"), "{note}");
        assert!(note.contains(SERVICE_LABEL_STEM), "{note}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No `schtasks` query on every `status`: Task Scheduler gets no note.
    #[test]
    fn no_note_on_task_scheduler() {
        struct Panics;
        impl Runner for Panics {
            fn run(&self, program: &str, _: &[String]) -> std::io::Result<service_manager::Ran> {
                panic!("{program} run for a note");
            }
        }
        let dir = temp("task");
        assert_eq!(
            legacy_note_for(&target_in(Manager::TaskScheduler, &dir), &Panics),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_spec_carries_overrides_with_absolute_paths() {
        let env = |k: &str| match k {
            "PORTER_HOME" => Some(OsString::from("demo home")),
            "PORTER_PORT" => Some(OsString::from("7726")),
            "PORTER_REGISTRY" => Some(OsString::from("")),
            _ => None,
        };
        let cwd = std::env::temp_dir().join("work");
        let spec = spec_from(
            env,
            PathBuf::from("/opt/example/porter"),
            &cwd,
            "demo".into(),
        );
        assert_eq!(spec.label, SERVICE_LABEL_STEM);
        assert_eq!(
            spec.env,
            [
                (
                    "PORTER_HOME".to_string(),
                    crate::paths::plain(&cwd.join("demo home"))
                        .display()
                        .to_string()
                ),
                ("PORTER_PORT".to_string(), "7726".to_string()),
            ],
            "an empty override is unset"
        );
        let none = spec_from(
            |_| None,
            PathBuf::from("/opt/example/porter"),
            &cwd,
            String::new(),
        );
        assert!(none.env.is_empty());
    }

    #[test]
    fn keep_env_fills_only_the_overrides_this_shell_leaves_unset() {
        // A kept path is one an earlier install wrote: absolute and plain
        // on this OS (a `/srv/...` literal is not absolute on Windows, and
        // `spec_from` would render it with `\`). It must come back as is.
        let home = crate::paths::plain(&std::env::temp_dir().join("kept home"))
            .display()
            .to_string();
        let kept = vec![
            ("PORTER_HOME".to_string(), home.clone()),
            ("PORTER_PORT".to_string(), "7726".to_string()),
        ];
        let shell = |k: &str| match k {
            "PORTER_PORT" => Some(OsString::from("7727")),
            "PORTER_REGISTRY" => Some(OsString::from("")),
            _ => None,
        };
        let var = with_kept(shell, &kept);
        assert_eq!(var("PORTER_HOME"), Some(OsString::from(&home)));
        assert_eq!(
            var("PORTER_PORT"),
            Some(OsString::from("7727")),
            "this shell wins"
        );
        assert_eq!(var("PORTER_REGISTRY"), None, "empty and not kept: unset");
        let spec = spec_from(
            var,
            PathBuf::from("/opt/example/porter"),
            Path::new("/w"),
            String::new(),
        );
        assert_eq!(
            spec.env,
            [
                ("PORTER_HOME".to_string(), home),
                ("PORTER_PORT".to_string(), "7727".to_string()),
            ],
            "the kept path byte for byte"
        );
    }

    #[test]
    fn a_kept_port_must_be_a_port_unless_the_shell_sets_one() {
        let kept = vec![
            ("PORTER_HOME".to_string(), "/srv/h".to_string()),
            ("PORTER_PORT".to_string(), "abc".to_string()),
        ];
        assert_eq!(
            taken_from_entry(|_| None, &kept),
            Err("kept PORTER_PORT=abc is not a port".to_string())
        );
        let shell = |k: &str| (k == "PORTER_PORT").then(|| OsString::from("7726"));
        assert_eq!(taken_from_entry(shell, &kept), Ok(vec!["PORTER_HOME"]));
        let good = vec![("PORTER_PORT".to_string(), "7726".to_string())];
        assert_eq!(taken_from_entry(|_| None, &good), Ok(vec!["PORTER_PORT"]));
    }

    /// A resolver over a made-up file system: each link and what it
    /// resolves to.
    fn links<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&Path) -> Option<PathBuf> + 'a {
        move |p: &Path| {
            pairs
                .iter()
                .find(|(link, _)| Path::new(link) == p)
                .map(|(_, to)| PathBuf::from(to))
        }
    }

    #[test]
    fn a_homebrew_cellar_path_is_recorded_through_opt() {
        for prefix in ["/opt/homebrew", "/usr/local", "/home/linuxbrew/.linuxbrew"] {
            let cellar = format!("{prefix}/Cellar/porter/2.0.1/bin/porter");
            let opt = format!("{prefix}/opt/porter/bin/porter");
            let fs = [(opt.as_str(), cellar.as_str())];
            assert_eq!(
                stable_exe(Path::new(&cellar), links(&fs)),
                PathBuf::from(&opt),
                "{prefix}: the opt link survives `brew upgrade`"
            );
        }
        // A revision suffix (`2.0.1_1`) is still one version folder.
        let cellar = "/opt/homebrew/Cellar/porter/2.0.1_1/bin/porter";
        let opt = "/opt/homebrew/opt/porter/bin/porter";
        assert_eq!(
            stable_exe(Path::new(cellar), links(&[(opt, cellar)])),
            PathBuf::from(opt)
        );
    }

    #[test]
    fn the_canonical_path_stays_when_opt_does_not_lead_back() {
        let cellar = "/opt/homebrew/Cellar/porter/2.0.1/bin/porter";
        let opt = "/opt/homebrew/opt/porter/bin/porter";
        // No opt link at all.
        assert_eq!(
            stable_exe(Path::new(cellar), links(&[])),
            PathBuf::from(cellar)
        );
        // An opt link to another version: recording it would run a binary
        // other than the one being installed.
        let other = "/opt/homebrew/Cellar/porter/2.0.0/bin/porter";
        assert_eq!(
            stable_exe(Path::new(cellar), links(&[(opt, other)])),
            PathBuf::from(cellar)
        );
        // Not a Cellar layout: left alone, and no lookup needed.
        for plain in [
            "/home/demo/.local/bin/porter",
            "/opt/example/Cellar/porter",
            "/opt/example/Cellar/porter/2.0.1",
        ] {
            assert_eq!(
                stable_exe(Path::new(plain), |_| panic!("no lookup for {plain}")),
                PathBuf::from(plain)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn service_exe_records_opt_for_a_real_cellar() {
        let root = std::env::temp_dir().join(format!("porter-stable-exe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("Cellar/porter/9.9.9/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("porter"), "").unwrap();
        std::fs::create_dir_all(root.join("opt")).unwrap();
        std::os::unix::fs::symlink("../Cellar/porter/9.9.9", root.join("opt/porter")).unwrap();
        // Run through the opt link, as `brew` puts it on PATH.
        let got = service_exe(&root.join("opt/porter/bin/porter"));
        let direct = service_exe(&bin.join("porter"));
        let want = crate::paths::canonical(&root).join("opt/porter/bin/porter");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(got, want);
        assert_eq!(direct, want, "started by its Cellar path");
    }
}
