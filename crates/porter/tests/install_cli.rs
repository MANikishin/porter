//! `porter daemon install` run as a command, end to end, without installing
//! anything: the binary is copied into a made-up Homebrew Cellar, HOME,
//! XDG_CONFIG_HOME and PORTER_HOME point into a temp folder, and PATH holds
//! only fake `launchctl` and `systemctl` that log their arguments and exit 0.
//! `System` runs the managers by bare name, so with that PATH the real ones
//! cannot be reached; each test also checks the fakes were the ones called.
//!
//! Unix only: on Windows install goes through `schtasks`, whose fake would
//! prove nothing about the Homebrew path (there is no Homebrew there).

#![cfg(unix)]

use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Output};

use porter::identity::{LEGACY_SERVICE_LABEL_STEMS, SERVICE_LABEL_STEM as LABEL};
use porter::service_manager::{render_launchd, render_systemd, Spec};

struct Sandbox {
    root: PathBuf,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Sandbox {
    /// The binary at `<root>/Cellar/porter/9.9.9/bin/porter`, the
    /// `<root>/opt/porter` link Homebrew makes, and the fake managers.
    fn new(name: &str) -> Sandbox {
        let root =
            std::env::temp_dir().join(format!("porter-install-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("Cellar/porter/9.9.9/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_porter"), bin.join("porter")).unwrap();
        std::fs::create_dir_all(root.join("opt")).unwrap();
        symlink("../Cellar/porter/9.9.9", root.join("opt/porter")).unwrap();
        let fake = root.join("fake-bin");
        std::fs::create_dir_all(&fake).unwrap();
        // Each logs its call; asked whether a job is still there, each says
        // it is gone, as the real ones do once a removed job has stopped.
        for (tool, gone) in [
            (
                "launchctl",
                "if [ \"$1\" = print ]; then echo 'Could not find service' >&2; exit 113; fi",
            ),
            (
                "systemctl",
                "case \" $* \" in *' is-active '*) echo inactive; exit 3;; esac",
            ),
        ] {
            let file = fake.join(tool);
            std::fs::write(
                &file,
                format!("#!/bin/sh\necho \"{tool} $*\" >> \"$FAKE_LOG\"\n{gone}\nexit 0\n"),
            )
            .unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::create_dir_all(root.join("home")).unwrap();
        // Canonical, as the binary sees its own path (macOS: /private/var).
        let root = std::fs::canonicalize(&root).unwrap();
        Sandbox { root }
    }

    /// `<opt>/porter daemon install <extra>` with only `env` and the
    /// sandbox's variables set.
    fn install(&self, extra: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(self.root.join("opt/porter/bin/porter"));
        cmd.args(["daemon", "install"])
            .args(extra)
            .env_clear()
            .env("PATH", self.root.join("fake-bin"))
            .env("HOME", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("home/.config"))
            .env("FAKE_LOG", self.root.join("calls.log"))
            .current_dir(&self.root);
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    /// The agent or unit written into the sandbox's home.
    /// Where the agent or unit of `label` goes in the sandbox's home.
    fn entry_file(&self, label: &str) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.root
                .join(format!("home/Library/LaunchAgents/{label}.plist"))
        } else {
            self.root
                .join(format!("home/.config/systemd/user/{label}.service"))
        }
    }

    /// The agent or unit written into the sandbox's home.
    fn entry(&self) -> String {
        let file = self.entry_file(LABEL);
        std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.root.join("calls.log")).unwrap_or_default()
    }

    fn porter_home(&self) -> String {
        self.root.join("porter-home").display().to_string()
    }
}

/// Every place a Porter entry of this user can be, under the current
/// label and every older one: the launchd agent and the systemd unit
/// (also under `$XDG_CONFIG_HOME`), each with whether it exists, its
/// modification time and length. Taken before a test and compared after,
/// it proves the test left the user's own entries alone. The author's
/// running daemon may sit under an older label.
struct RealEntries {
    places: Vec<PathBuf>,
    before: Vec<Option<(std::time::SystemTime, u64)>>,
}

impl RealEntries {
    /// This user's entries: under `PORTER_TEST_REAL_HOME` when set (the
    /// guard's own rollback check points it at a temp folder), else HOME.
    fn of_user() -> RealEntries {
        let home = std::env::var_os("PORTER_TEST_REAL_HOME")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .expect("HOME is set");
        let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        RealEntries::at(&home, xdg.as_deref())
    }

    fn at(home: &std::path::Path, xdg: Option<&std::path::Path>) -> RealEntries {
        let mut places = Vec::new();
        for label in std::iter::once(LABEL).chain(LEGACY_SERVICE_LABEL_STEMS.iter().copied()) {
            places.push(home.join(format!("Library/LaunchAgents/{label}.plist")));
            places.push(home.join(format!(".config/systemd/user/{label}.service")));
            if let Some(xdg) = xdg {
                places.push(xdg.join(format!("systemd/user/{label}.service")));
            }
        }
        let before = places.iter().map(|p| RealEntries::state(p)).collect();
        RealEntries { places, before }
    }

    fn state(place: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
        let meta = std::fs::symlink_metadata(place).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    /// The places whose state changed since the guard was taken.
    fn changed(&self) -> Vec<&PathBuf> {
        self.places
            .iter()
            .zip(&self.before)
            .filter(|(p, before)| RealEntries::state(p) != **before)
            .map(|(p, _)| p)
            .collect()
    }

    fn check(&self) {
        assert!(
            self.changed().is_empty(),
            "the user's own entries were touched: {:?}",
            self.changed()
        );
    }
}

#[test]
fn the_guard_sees_an_entry_appear_change_or_go() {
    let sb = Sandbox::new("guard");
    let home = sb.root.join("guarded");
    let old = home.join(format!(
        "Library/LaunchAgents/{}.plist",
        LEGACY_SERVICE_LABEL_STEMS[0]
    ));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "old agent").unwrap();
    let guard = RealEntries::at(&home, None);
    assert!(guard.changed().is_empty());
    std::fs::write(&old, "old agent, rewritten").unwrap();
    assert_eq!(guard.changed(), [&old], "a rewrite is seen");
    std::fs::write(&old, "old agent").unwrap();
    std::fs::remove_file(&old).unwrap();
    assert_eq!(guard.changed(), [&old], "a removal is seen");
    let unit = home.join(format!(".config/systemd/user/{LABEL}.service"));
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    std::fs::write(&unit, "new unit").unwrap();
    assert!(guard.changed().contains(&&unit), "a new entry is seen");
}

fn ok(out: &Output) {
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn install_from_a_cellar_records_the_opt_link() {
    let guard = RealEntries::of_user();
    let sb = Sandbox::new("opt");
    let home = sb.porter_home();
    let out = sb.install(&[], &[("PORTER_HOME", &home)]);
    // First, before the exit code or the sandbox: the user's own entries.
    guard.check();
    ok(&out);
    let entry = sb.entry();
    let opt = sb.root.join("opt/porter/bin/porter").display().to_string();
    let cellar = sb
        .root
        .join("Cellar/porter/9.9.9/bin/porter")
        .display()
        .to_string();
    assert!(entry.contains(&opt), "the opt link is recorded:\n{entry}");
    assert!(!entry.contains(&cellar), "not the Cellar path:\n{entry}");
    let calls = sb.calls();
    let manager = if cfg!(target_os = "macos") {
        "launchctl bootstrap"
    } else {
        "systemctl --user"
    };
    assert!(
        calls.contains(manager),
        "the fake manager was called: {calls:?}"
    );
    guard.check();
}

#[test]
fn keep_env_keeps_the_installed_overrides_this_shell_lacks() {
    let guard = RealEntries::of_user();
    let sb = Sandbox::new("keep-env");
    let home = sb.porter_home();
    ok(&sb.install(&[], &[("PORTER_HOME", &home), ("PORTER_PORT", "7726")]));
    assert!(sb.entry().contains(&home));

    // A shell without the overrides, as the install script runs it.
    let out = sb.install(
        &["--keep-env"],
        &[("PORTER_HOME", &home), ("PORTER_PORT", "")],
    );
    ok(&out);
    let entry = sb.entry();
    assert!(entry.contains("7726"), "PORTER_PORT kept:\n{entry}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("kept PORTER_PORT from the installed entry"),
        "{out:?}"
    );

    // This shell wins over the entry.
    ok(&sb.install(
        &["--keep-env"],
        &[("PORTER_HOME", &home), ("PORTER_PORT", "7727")],
    ));
    let entry = sb.entry();
    assert!(entry.contains("7727") && !entry.contains("7726"), "{entry}");

    // Without the flag an override the shell lacks is dropped.
    ok(&sb.install(&[], &[("PORTER_HOME", &home)]));
    assert!(!sb.entry().contains("7727"), "{}", sb.entry());
    guard.check();
}

/// After the label change the only entry with the overrides is the old
/// one: `--keep-env` reads it, and install moves the daemon to the new
/// label. Run under the port lock: install probes the kept port (7725)
/// after removing the old job.
#[test]
fn keep_env_reads_an_entry_under_the_old_label() {
    let guard = RealEntries::of_user();
    let sb = Sandbox::new("legacy");
    let old = LEGACY_SERVICE_LABEL_STEMS[0];
    let home = sb.porter_home();
    let spec = Spec {
        label: old.to_string(),
        exe: sb.root.join("opt/porter/bin/porter"),
        env: vec![
            ("PORTER_HOME".into(), home.clone()),
            ("PORTER_PORT".into(), "7725".into()),
        ],
        user: String::new(),
    };
    let file = sb.entry_file(old);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = if cfg!(target_os = "macos") {
        render_launchd(&spec)
    } else {
        render_systemd(&spec)
    };
    std::fs::write(&file, text).unwrap();

    let out = sb.install(&["--keep-env"], &[]);
    ok(&out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("kept PORTER_HOME, PORTER_PORT from the installed entry"),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("stopped and removed {old}")),
        "{stdout}"
    );
    assert!(!file.exists(), "the old entry is gone");
    let entry = sb.entry();
    assert!(entry.contains("7725") && entry.contains(&home), "{entry}");
    guard.check();
}

/// Writes a Porter entry under `label` into the sandbox's home, as
/// `porter daemon install` renders it.
fn write_porter_entry(sb: &Sandbox, label: &str, env: Vec<(String, String)>) -> PathBuf {
    let spec = Spec {
        label: label.to_string(),
        exe: sb.root.join("opt/porter/bin/porter"),
        env,
        user: String::new(),
    };
    let file = sb.entry_file(label);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = if cfg!(target_os = "macos") {
        render_launchd(&spec)
    } else {
        render_systemd(&spec)
    };
    std::fs::write(&file, text).unwrap();
    file
}

/// The entry under the current label is the one, even with no overrides:
/// an older label's values are not mixed in.
#[test]
fn keep_env_stops_at_the_first_porter_entry() {
    let guard = RealEntries::of_user();
    let sb = Sandbox::new("first");
    write_porter_entry(&sb, LABEL, Vec::new());
    let old_home = sb.root.join("old-home").display().to_string();
    write_porter_entry(
        &sb,
        LEGACY_SERVICE_LABEL_STEMS[0],
        vec![("PORTER_HOME".into(), old_home.clone())],
    );
    let out = sb.install(&["--keep-env"], &[("PORTER_PORT", "7725")]);
    ok(&out);
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("kept"),
        "{out:?}"
    );
    assert!(!sb.entry().contains(&old_home), "{}", sb.entry());
    guard.check();
}

/// A kept PORTER_PORT that is not a port stops install before the old
/// entry is touched.
#[test]
fn keep_env_refuses_a_kept_port_that_is_not_a_port() {
    let guard = RealEntries::of_user();
    let sb = Sandbox::new("bad-port");
    let old = write_porter_entry(
        &sb,
        LEGACY_SERVICE_LABEL_STEMS[0],
        vec![("PORTER_PORT".into(), "abc".into())],
    );
    let out = sb.install(&["--keep-env"], &[]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("kept PORTER_PORT=abc is not a port"),
        "{out:?}"
    );
    assert!(old.exists(), "the old entry stays");
    assert!(!sb.entry_file(LABEL).exists());
    assert_eq!(sb.calls(), "", "no service manager was asked");
    guard.check();
}
