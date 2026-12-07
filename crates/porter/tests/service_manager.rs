//! `porter daemon install` / `uninstall` (plan T12): the launchd agent, the
//! `systemd --user` unit and the Task Scheduler task, rendered and checked
//! against golden files, and the install steps run against a temp home with
//! a fake command runner. Nothing is installed on the machine that runs
//! these tests; `install_uninstall_roundtrip` does it for real on CI runners
//! only.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use porter::service_manager::{
    self, render_launchd, render_systemd, render_task, InstallError, InstalledEnv, Manager, Ports,
    Ran, ReplaceError, Runner, Spec, Target,
};

fn spec_unix() -> Spec {
    Spec {
        label: "org.example.porter".into(),
        exe: PathBuf::from("/opt/example & co/bin/porter"),
        env: vec![
            ("PORTER_HOME".into(), "/srv/demo home/.porter".into()),
            ("PORTER_PORT".into(), "7726".into()),
        ],
        user: String::new(),
    }
}

fn spec_windows() -> Spec {
    Spec {
        label: "org.example.porter".into(),
        exe: PathBuf::from(r"C:\Program Files\Example & Co\porter.exe"),
        env: Vec::new(),
        user: r"EXAMPLE\demo".into(),
    }
}

fn golden(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/service_manager")
        .join(name);
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[test]
fn launchd_plist_contents() {
    assert_eq!(render_launchd(&spec_unix()), golden("launchd.plist"));
}

#[test]
fn systemd_unit_contents() {
    assert_eq!(render_systemd(&spec_unix()), golden("systemd.service"));
}

#[test]
fn task_scheduler_xml_contents() {
    assert_eq!(render_task(&spec_windows()), golden("task.xml"));
}

/// Values that need escaping or quoting in each format.
#[test]
fn awkward_values_are_escaped() {
    let spec = Spec {
        label: "org.example.porter".into(),
        exe: PathBuf::from("/opt/a \"b\" <c>/%d$e\\f/porter"),
        env: vec![("PORTER_HOME".into(), "/srv/x\"y $z%w".into())],
        user: r"EXAMPLE\a<b>".into(),
    };
    let plist = render_launchd(&spec);
    assert!(
        plist.contains("<string>/opt/a &quot;b&quot; &lt;c&gt;/%d$e\\f/porter</string>"),
        "{plist}"
    );
    let unit = render_systemd(&spec);
    // systemd: `\` and `"` escaped in quotes, `%` doubled, `$` doubled.
    assert!(
        unit.contains(r#"ExecStart="/opt/a \"b\" <c>/%%d$$e\\f/porter" daemon run"#),
        "{unit}"
    );
    assert!(
        unit.contains(r#"Environment="PORTER_HOME=/srv/x\"y $$z%%w""#),
        "{unit}"
    );
    let task = render_task(&spec);
    assert!(
        task.contains(r"<UserId>EXAMPLE\a&lt;b&gt;</UserId>"),
        "{task}"
    );
}

/// `porter daemon install --keep-env` reads the overrides back from the
/// entry Porter wrote: whatever the renderers escape, the readers undo.
#[test]
fn installed_env_reads_back_what_was_rendered() {
    let awkward = Spec {
        label: "org.example.porter".into(),
        exe: PathBuf::from("/opt/a \"b\" <c>/porter"),
        env: vec![
            ("PORTER_HOME".into(), "/srv/x\"y $z%w & <v> 'u' \\t".into()),
            ("PORTER_REGISTRY".into(), "/srv/reg.yaml".into()),
            ("PORTER_PORT".into(), "7726".into()),
        ],
        user: String::new(),
    };
    let bare = Spec {
        env: Vec::new(),
        ..spec_unix()
    };
    for spec in [spec_unix(), awkward, bare] {
        for manager in [Manager::Launchd, Manager::Systemd] {
            let dir = TempDir::new();
            let target = target(manager, &dir);
            let file = write_entry(&target, manager, &render(manager, &spec));
            assert_eq!(
                service_manager::installed_env(&target, &spec.label),
                Ok(Some(InstalledEnv {
                    file,
                    env: spec.env.clone(),
                    unreadable: Vec::new(),
                })),
                "{manager:?}; an entry without overrides is still found"
            );
        }
    }
}

#[test]
fn installed_env_ignores_a_missing_foreign_or_windows_entry() {
    let dir = TempDir::new();
    for manager in [Manager::Launchd, Manager::Systemd, Manager::TaskScheduler] {
        let target = target(manager, &dir);
        assert_eq!(
            service_manager::installed_env(&target, "org.example.porter"),
            Ok(None),
            "nothing installed: {manager:?}"
        );
    }
    for manager in [Manager::Launchd, Manager::Systemd] {
        let target = target(manager, &dir);
        // A foreign entry with the same keys: never read.
        let text = render(manager, &spec_unix()).replace(service_manager::MARKER, "hand-written");
        write_entry(&target, manager, &text);
        assert_eq!(
            service_manager::installed_env(&target, "org.example.porter"),
            Ok(None),
            "foreign: {manager:?}"
        );
    }
}

/// A unit edited by hand: a line the reader cannot undo is reported, not
/// guessed at; of two assignments the last wins, as in systemd.
#[test]
fn installed_env_reports_unreadable_lines_and_takes_the_last_assignment() {
    let dir = TempDir::new();
    let target = target(Manager::Systemd, &dir);
    let text = render(Manager::Systemd, &spec_unix()).replace(
        "Environment=\"PORTER_PORT=7726\"\n",
        "Environment=\"PORTER_PORT=7726\"\nEnvironment=\"PORTER_REGISTRY=/srv/a\"b.yaml\"\nEnvironment=\"PORTER_PORT=7727\"\n",
    );
    let file = write_entry(&target, Manager::Systemd, &text);
    let got = service_manager::installed_env(&target, "org.example.porter")
        .unwrap()
        .unwrap();
    assert_eq!(got.file, file);
    assert_eq!(
        got.env,
        [
            (
                "PORTER_HOME".to_string(),
                "/srv/demo home/.porter".to_string()
            ),
            ("PORTER_PORT".to_string(), "7727".to_string()),
        ]
    );
    assert_eq!(
        got.unreadable,
        ["Environment=\"PORTER_REGISTRY=/srv/a\"b.yaml\""],
        "an unescaped quote is not a value"
    );
}

#[test]
fn installed_env_names_the_file_it_cannot_read() {
    let dir = TempDir::new();
    let target = target(Manager::Launchd, &dir);
    // A folder where the agent should be: reading it fails, and not with
    // "not found".
    let file = entry_file(&target, Manager::Launchd);
    std::fs::create_dir_all(&file).unwrap();
    let err = service_manager::installed_env(&target, "org.example.porter").unwrap_err();
    assert!(
        err.to_string().contains(&file.display().to_string()),
        "{err}"
    );
}

fn render(manager: Manager, spec: &Spec) -> String {
    match manager {
        Manager::Launchd => render_launchd(spec),
        _ => render_systemd(spec),
    }
}

fn write_entry(target: &Target, manager: Manager, text: &str) -> PathBuf {
    let file = entry_file(target, manager);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

fn entry_file(target: &Target, manager: Manager) -> PathBuf {
    match manager {
        // Part by part, as the product joins it: `join("a/b")` keeps the
        // `/` on Windows, and the error message is compared as text.
        Manager::Launchd => under(
            &target.home,
            "Library/LaunchAgents/org.example.porter.plist",
        ),
        _ => under(
            &target.config_home,
            "systemd/user/org.example.porter.service",
        ),
    }
}

#[cfg(target_os = "macos")]
#[test]
fn rendered_plist_is_valid_for_plutil() {
    let dir = TempDir::new();
    let file = dir.0.join("check.plist");
    std::fs::write(&file, render_launchd(&spec_unix())).unwrap();
    let out = std::process::Command::new("plutil")
        .arg("-lint")
        .arg(&file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

// --- Install and uninstall, with a fake runner -------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "porter service Анна-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `base` joined with `rel` one component at a time, as the code joins its
/// paths: `rel` written with `/` would keep that separator on Windows.
fn under(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

/// Records every command; answers `fail` for the programs listed, and the
/// given output to `schtasks /Query`.
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    failing: Vec<String>,
    /// The XML of the existing task, `schtasks /Query /TN … /XML`; none:
    /// the task list does not hold it.
    query: Option<String>,
    /// The task list itself fails (`schtasks /Query /FO CSV`).
    list_fails: bool,
    /// How many `launchctl bootstrap` calls fail before one succeeds.
    flaky_bootstrap: std::cell::Cell<usize>,
    /// More tasks in the list: name (`\label`) and XML.
    tasks: Vec<(String, String)>,
    /// launchd labels `launchctl print` still finds (after a bootout).
    loaded: Vec<String>,
    /// systemd units `systemctl --user is-active` reports active.
    active: Vec<String>,
    /// Commands (by prefix) that fail with this output, before any other
    /// answer: a service manager that cannot be asked.
    odd: Vec<(String, String)>,
    /// `launchctl print` finds the job for this many asks, then not.
    loaded_for: std::cell::Cell<usize>,
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Ran> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.borrow_mut().push(line.clone());
        let answer = |ok: bool, output: &str| {
            Ok(Ran {
                ok,
                output: output.to_string(),
            })
        };
        if line.starts_with("schtasks /Query /FO CSV") {
            if self.list_fails {
                return answer(false, "ERROR: Access is denied.");
            }
            let mut list = String::from("\"\\Other\",\"N/A\",\"Ready\"\r\n");
            if self.query.is_some() {
                list.push_str("\"\\org.example.porter\",\"N/A\",\"Running\"\r\n");
            }
            for (name, _) in &self.tasks {
                list.push_str(&format!("\"{name}\",\"N/A\",\"Running\"\r\n"));
            }
            return answer(true, &list);
        }
        if line.starts_with("schtasks /Query /TN") {
            if let Some((_, xml)) = self
                .tasks
                .iter()
                .find(|(name, _)| line == format!("schtasks /Query /TN {name} /XML"))
            {
                return answer(true, xml);
            }
            return match &self.query {
                Some(xml) => answer(true, xml),
                None => answer(false, "ERROR: The system cannot find the file specified."),
            };
        }
        if let Some((_, output)) = self.odd.iter().find(|(p, _)| line.starts_with(p.as_str())) {
            return answer(false, output);
        }
        if let Some(rest) = line.strip_prefix("launchctl print ") {
            let mut found = self.loaded.iter().any(|l| rest.ends_with(&format!("/{l}")));
            if self.loaded_for.get() > 0 {
                self.loaded_for.set(self.loaded_for.get() - 1);
                found = true;
            }
            return answer(
                found,
                if found {
                    "state = running"
                } else {
                    "Bad request.\nCould not find service \"x\" in domain for user gui: 501"
                },
            );
        }
        if let Some(unit) = line.strip_prefix("systemctl --user is-active ") {
            let on = self.active.iter().any(|u| u == unit);
            return answer(on, if on { "active\n" } else { "inactive\n" });
        }
        if line.starts_with("launchctl bootstrap") && self.flaky_bootstrap.get() > 0 {
            self.flaky_bootstrap.set(self.flaky_bootstrap.get() - 1);
            return answer(false, "Bootstrap failed: 5: Input/output error");
        }
        let ok = !self.failing.iter().any(|f| line.starts_with(f.as_str()));
        answer(ok, "")
    }
}

fn target(manager: Manager, dir: &TempDir) -> Target {
    Target {
        manager,
        home: dir.0.join("home"),
        config_home: under(&dir.0, "home/.config"),
        porter_home: under(&dir.0, "home/.porter"),
        uid: 501,
        stop_wait: WAIT,
    }
}

#[test]
fn launchd_install_writes_the_agent_then_bootstraps_it() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let fake = Fake::default();
    let done = service_manager::install(&t, &spec_unix(), &fake).unwrap();
    let file = under(&dir.0, "home/Library/LaunchAgents/org.example.porter.plist");
    assert_eq!(done.file, file);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        render_launchd(&spec_unix())
    );
    let calls = fake.calls.borrow().clone();
    // A loaded older copy is booted out first; that may fail harmlessly.
    assert_eq!(
        calls,
        [
            "launchctl bootout gui/501/org.example.porter".to_string(),
            format!("launchctl bootstrap gui/501 {}", file.display()),
        ]
    );
    // Installing again replaces our own file.
    service_manager::install(&t, &spec_unix(), &fake).unwrap();

    let fake = Fake::default();
    service_manager::uninstall(&t, "org.example.porter", &fake).unwrap();
    assert!(!file.exists());
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "launchctl bootout gui/501/org.example.porter",
            "launchctl print gui/501/org.example.porter",
        ],
        "the job is confirmed gone before its file is removed"
    );
}

#[test]
fn install_refuses_a_foreign_file_and_names_it() {
    let dir = TempDir::new();
    for (manager, rel) in [
        (
            Manager::Launchd,
            "home/Library/LaunchAgents/org.example.porter.plist",
        ),
        (
            Manager::Systemd,
            "home/.config/systemd/user/org.example.porter.service",
        ),
    ] {
        let t = target(manager, &dir);
        let file = under(&dir.0, rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "somebody else's agent\n").unwrap();
        let fake = Fake::default();
        let e = service_manager::install(&t, &spec_unix(), &fake).unwrap_err();
        assert_eq!(e, InstallError::Foreign(file.display().to_string()));
        assert!(e.to_string().contains(&file.display().to_string()), "{e}");
        let e = service_manager::uninstall(&t, "org.example.porter", &fake).unwrap_err();
        assert_eq!(e, InstallError::Foreign(file.display().to_string()));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "somebody else's agent\n"
        );
        assert!(
            fake.calls.borrow().is_empty(),
            "nothing run: {:?}",
            fake.calls.borrow()
        );
    }
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake {
        query: Some(
            "<Task><Actions><Exec><Command>other.exe</Command></Exec></Actions></Task>".into(),
        ),
        ..Fake::default()
    };
    let e = service_manager::install(&t, &spec_windows(), &fake).unwrap_err();
    assert_eq!(e, InstallError::Foreign(r"task \org.example.porter".into()));
    assert_eq!(
        fake.calls.borrow().len(),
        2,
        "only the queries: {:?}",
        fake.calls.borrow()
    );
}

#[test]
fn systemd_install_enables_and_restarts_the_unit() {
    let dir = TempDir::new();
    let t = target(Manager::Systemd, &dir);
    let fake = Fake::default();
    let done = service_manager::install(&t, &spec_unix(), &fake).unwrap();
    let file = under(
        &dir.0,
        "home/.config/systemd/user/org.example.porter.service",
    );
    assert_eq!(done.file, file);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        render_systemd(&spec_unix())
    );
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "systemctl --user daemon-reload",
            "systemctl --user enable org.example.porter.service",
            "systemctl --user restart org.example.porter.service",
        ]
    );
    let fake = Fake::default();
    service_manager::uninstall(&t, "org.example.porter", &fake).unwrap();
    assert!(!file.exists());
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "systemctl --user disable --now org.example.porter.service",
            "systemctl --user is-active org.example.porter.service",
            "systemctl --user daemon-reload",
        ]
    );
}

#[test]
fn task_install_creates_and_runs_the_task() {
    let dir = TempDir::new();
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake::default();
    let done = service_manager::install(&t, &spec_windows(), &fake).unwrap();
    assert_eq!(
        done.place, r"task \org.example.porter",
        "named as a task, not by its XML file"
    );
    let xml = done.file.clone();
    let calls = fake.calls.borrow().clone();
    // Existence from the task list, not from a localized error text.
    assert_eq!(calls[0], "schtasks /Query /FO CSV /NH");
    assert_eq!(
        calls[1],
        format!(
            r"schtasks /Create /TN \org.example.porter /XML {} /F",
            xml.display()
        )
    );
    assert_eq!(calls[2], r"schtasks /Run /TN \org.example.porter");
    assert_eq!(calls.len(), 3);
    assert!(!xml.exists(), "the XML handed to schtasks is removed");

    // Ours already: replaced. Uninstall ends and deletes it.
    let ours = Fake {
        query: Some(render_task(&spec_windows())),
        ..Fake::default()
    };
    service_manager::install(&t, &spec_windows(), &ours).unwrap();
    let ours = Fake {
        query: Some(render_task(&spec_windows())),
        ..Fake::default()
    };
    service_manager::uninstall(&t, "org.example.porter", &ours).unwrap();
    assert_eq!(
        ours.calls.borrow()[2..],
        [
            r"schtasks /End /TN \org.example.porter".to_string(),
            r"schtasks /Delete /TN \org.example.porter /F".to_string(),
        ]
    );
}

/// The task's XML goes to schtasks as UTF-16 with a byte order mark, the
/// encoding its declaration names.
#[test]
fn task_xml_file_is_utf16() {
    let dir = TempDir::new();
    let t = target(Manager::TaskScheduler, &dir);
    let file = service_manager::write_task_file(&t, &spec_windows()).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
    let units: Vec<u16> = bytes[2..]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(
        String::from_utf16(&units).unwrap(),
        render_task(&spec_windows()).replace('\n', "\r\n")
    );
}

#[test]
fn a_failed_bootstrap_is_an_error_with_its_output() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let fake = Fake {
        failing: vec!["launchctl bootstrap".into()],
        ..Fake::default()
    };
    let e = service_manager::install(&t, &spec_unix(), &fake).unwrap_err();
    assert!(matches!(e, InstallError::Command { .. }), "{e:?}");
    assert!(e.to_string().contains("launchctl bootstrap"), "{e}");
    let tries = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("launchctl bootstrap"))
        .count();
    assert_eq!(tries, 3, "tried three times");
}

/// Right after `bootout`, launchd may still be tearing the old job down,
/// and `bootstrap` fails for a moment: it is tried again.
#[test]
fn bootstrap_is_retried_after_bootout() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let fake = Fake {
        flaky_bootstrap: std::cell::Cell::new(2),
        ..Fake::default()
    };
    service_manager::install(&t, &spec_unix(), &fake).unwrap();
    let tries = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("launchctl bootstrap"))
        .count();
    assert_eq!(tries, 3);
}

/// A task list that cannot be read is an error, not "not installed": a
/// localized or unexpected answer must not look like an absent task.
#[test]
fn an_unreadable_task_list_is_an_error() {
    let dir = TempDir::new();
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake {
        list_fails: true,
        ..Fake::default()
    };
    let e = service_manager::install(&t, &spec_windows(), &fake).unwrap_err();
    assert!(matches!(e, InstallError::Command { .. }), "{e:?}");
    let e = service_manager::uninstall(&t, "org.example.porter", &fake).unwrap_err();
    assert!(matches!(e, InstallError::Command { .. }), "{e:?}");
    assert!(
        fake.calls
            .borrow()
            .iter()
            .all(|c| c.starts_with("schtasks /Query")),
        "nothing created or deleted: {:?}",
        fake.calls.borrow()
    );
}

#[test]
fn uninstall_without_an_install_says_so() {
    let dir = TempDir::new();
    for manager in [Manager::Launchd, Manager::Systemd, Manager::TaskScheduler] {
        let t = target(manager, &dir);
        let fake = Fake::default();
        let done = service_manager::uninstall(&t, "org.example.porter", &fake).unwrap();
        assert!(!done.was_installed, "{manager:?}");
    }
}

// --- A label change: the same daemon under an older label ----------------------

/// The label an earlier Porter installed under (made-up, as every label
/// here).
const OLD: &str = "org.example.old-porter";

fn old_spec(spec: Spec) -> Spec {
    Spec {
        label: OLD.into(),
        ..spec
    }
}

/// Writes the file an earlier install left under `OLD`, as Porter wrote it.
fn leave_old_file(t: &Target, manager: Manager, rel: &str) -> PathBuf {
    let file = under(&t.home, rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = match manager {
        Manager::Launchd => render_launchd(&old_spec(spec_unix())),
        _ => render_systemd(&old_spec(spec_unix())),
    };
    std::fs::write(&file, text).unwrap();
    file
}

#[test]
fn launchd_install_removes_the_agent_of_an_old_label_first() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    assert_eq!(
        service_manager::legacy_installed(&t, &[OLD], &Fake::default()).unwrap(),
        [OLD]
    );
    let fake = Fake::default();
    let (done, removed) =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT).unwrap();
    assert_eq!(removed, [OLD]);
    assert!(!old.exists(), "the old agent's file is removed");
    assert!(done.file.exists());
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "launchctl bootout gui/501/org.example.old-porter".to_string(),
            "launchctl print gui/501/org.example.old-porter".to_string(),
            "launchctl bootout gui/501/org.example.porter".to_string(),
            format!("launchctl bootstrap gui/501 {}", done.file.display()),
        ],
        "the old daemon is out before the new one starts: never two on one port"
    );
    assert!(
        service_manager::legacy_installed(&t, &[OLD], &Fake::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn systemd_install_removes_the_unit_of_an_old_label_first() {
    let dir = TempDir::new();
    let t = target(Manager::Systemd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Systemd,
        ".config/systemd/user/org.example.old-porter.service",
    );
    let fake = Fake::default();
    let (_, removed) =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT).unwrap();
    assert_eq!(removed, [OLD]);
    assert!(!old.exists());
    assert_eq!(
        fake.calls.borrow().as_slice(),
        [
            "systemctl --user disable --now org.example.old-porter.service",
            "systemctl --user is-active org.example.old-porter.service",
            "systemctl --user daemon-reload",
            "systemctl --user daemon-reload",
            "systemctl --user enable org.example.porter.service",
            "systemctl --user restart org.example.porter.service",
        ]
    );
}

#[test]
fn task_install_removes_the_task_of_an_old_label_first() {
    let dir = TempDir::new();
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake {
        tasks: vec![(
            r"\org.example.old-porter".into(),
            render_task(&old_spec(spec_windows())),
        )],
        ..Fake::default()
    };
    let (_, removed) =
        service_manager::install_replacing(&t, &spec_windows(), &[OLD], &fake, &FREE, WAIT)
            .unwrap();
    assert_eq!(removed, [OLD]);
    let calls: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| !c.starts_with("schtasks /Query"))
        .cloned()
        .collect();
    assert_eq!(calls[0], r"schtasks /End /TN \org.example.old-porter");
    assert_eq!(calls[1], r"schtasks /Delete /TN \org.example.old-porter /F");
    assert!(calls[2].starts_with(r"schtasks /Create /TN \org.example.porter "));
    assert_eq!(calls[3], r"schtasks /Run /TN \org.example.porter");
    assert_eq!(calls.len(), 4);
}

/// A failed removal of the old service stops the install: the new one
/// would fight the old one for the daemon's port.
#[test]
fn a_failed_removal_of_the_old_task_installs_nothing() {
    let dir = TempDir::new();
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake {
        tasks: vec![(
            r"\org.example.old-porter".into(),
            render_task(&old_spec(spec_windows())),
        )],
        failing: vec![r"schtasks /Delete".into()],
        ..Fake::default()
    };
    let e = service_manager::install_replacing(&t, &spec_windows(), &[OLD], &fake, &FREE, WAIT)
        .unwrap_err();
    assert!(matches!(e.cause, InstallError::Command { .. }), "{e:?}");
    assert!(e.removed.is_empty());
    assert!(
        !fake
            .calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("schtasks /Create")),
        "{:?}",
        fake.calls.borrow()
    );
}

/// Under an old label, a file Porter did not write is somebody else's:
/// left alone, and no reason to refuse the install.
#[test]
fn a_foreign_file_under_an_old_label_is_left_alone() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let old = under(&t.home, "Library/LaunchAgents/org.example.old-porter.plist");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "somebody else's agent\n").unwrap();
    let fake = Fake::default();
    let (_, removed) =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT).unwrap();
    assert!(removed.is_empty());
    assert_eq!(
        std::fs::read_to_string(&old).unwrap(),
        "somebody else's agent\n"
    );
    assert!(service_manager::legacy_installed(&t, &[OLD], &fake)
        .unwrap()
        .is_empty());
}

/// A foreign file at the new place is refused before the old service is
/// touched: a refused install must not leave the user with no daemon.
#[test]
fn a_foreign_new_place_is_refused_before_the_old_service_goes() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let new = under(&t.home, "Library/LaunchAgents/org.example.porter.plist");
    std::fs::write(&new, "somebody else's agent\n").unwrap();
    let fake = Fake::default();
    let e = service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
        .unwrap_err();
    assert_eq!(e.cause, InstallError::Foreign(new.display().to_string()));
    assert!(e.removed.is_empty());
    assert!(old.exists(), "the old agent stays");
    assert!(fake.calls.borrow().is_empty(), "{:?}", fake.calls.borrow());
}

#[test]
fn uninstall_removes_the_old_label_too() {
    let dir = TempDir::new();
    for (manager, rel) in [
        (
            Manager::Launchd,
            "Library/LaunchAgents/org.example.old-porter.plist",
        ),
        (
            Manager::Systemd,
            ".config/systemd/user/org.example.old-porter.service",
        ),
    ] {
        let t = target(manager, &dir);
        let old = leave_old_file(&t, manager, rel);
        let fake = Fake::default();
        let (done, removed) =
            service_manager::uninstall_replacing(&t, "org.example.porter", &[OLD], &fake).unwrap();
        assert!(
            !done.was_installed,
            "{manager:?}: nothing under the new label"
        );
        assert_eq!(removed, [OLD], "{manager:?}");
        assert!(!old.exists(), "{manager:?}");
    }
    let t = target(Manager::TaskScheduler, &dir);
    let fake = Fake {
        tasks: vec![(
            r"\org.example.old-porter".into(),
            render_task(&old_spec(spec_windows())),
        )],
        ..Fake::default()
    };
    let (_, removed) =
        service_manager::uninstall_replacing(&t, "org.example.porter", &[OLD], &fake).unwrap();
    assert_eq!(removed, [OLD]);
    assert!(fake
        .calls
        .borrow()
        .contains(&r"schtasks /Delete /TN \org.example.old-porter /F".to_string()));
}

/// How long the tests wait for the old daemon's port.
const WAIT: std::time::Duration = std::time::Duration::from_millis(300);

/// The daemon's port: free after `busy` probes (`usize::MAX`: never).
struct PortAfter {
    busy: std::cell::Cell<usize>,
    probes: std::cell::RefCell<Vec<u16>>,
}

impl PortAfter {
    const fn new(busy: usize) -> PortAfter {
        PortAfter {
            busy: std::cell::Cell::new(busy),
            probes: std::cell::RefCell::new(Vec::new()),
        }
    }
}

impl Ports for PortAfter {
    fn listening(&self, port: u16) -> bool {
        self.probes.borrow_mut().push(port);
        let left = self.busy.get();
        if left == 0 {
            return false;
        }
        if left != usize::MAX {
            self.busy.set(left - 1);
        }
        true
    }
    fn holder(&self, _port: u16) -> String {
        "porter (PID 4242)".into()
    }
}

/// A port nothing holds.
struct Free;
impl Ports for Free {
    fn listening(&self, _port: u16) -> bool {
        false
    }
    fn holder(&self, _port: u16) -> String {
        String::new()
    }
}
static FREE: Free = Free;

/// After the old service is removed, install waits for its port (the new
/// spec's `PORTER_PORT`, 7726 here) to be released before it starts the
/// new one.
#[test]
fn install_waits_for_the_old_daemon_to_release_its_port() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let fake = Fake::default();
    let ports = PortAfter::new(2);
    let (_, removed) =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &ports, WAIT).unwrap();
    assert_eq!(removed, [OLD]);
    assert_eq!(ports.probes.borrow().as_slice(), [7726, 7726, 7726]);
    assert!(fake
        .calls
        .borrow()
        .iter()
        .any(|c| c.starts_with("launchctl bootstrap")));
}

/// The old daemon still holds the port when the wait ends: install stops
/// before the new service starts, names the holder, and says the old one
/// was removed.
#[test]
fn an_old_daemon_that_keeps_its_port_stops_the_install() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let fake = Fake::default();
    let ports = PortAfter::new(usize::MAX);
    let e = service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &ports, WAIT)
        .unwrap_err();
    assert_eq!(e.removed, [OLD]);
    assert_eq!(
        e.cause,
        InstallError::PortHeld {
            label: OLD.into(),
            port: 7726,
            holder: "porter (PID 4242)".into(),
        }
    );
    assert!(e.cause.to_string().contains("7726"), "{}", e.cause);
    assert!(
        !fake
            .calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("launchctl bootstrap")),
        "{:?}",
        fake.calls.borrow()
    );
}

/// Nothing removed: no wait, the port is not even probed (the daemon being
/// replaced under the same label is stopped by the install itself).
#[test]
fn without_an_old_service_the_port_is_not_probed() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let ports = PortAfter::new(usize::MAX);
    service_manager::install_replacing(&t, &spec_unix(), &[OLD], &Fake::default(), &ports, WAIT)
        .unwrap();
    assert!(ports.probes.borrow().is_empty());
}

/// The new service fails to start after the old one was removed: the
/// error carries what was removed, so the user is told both.
#[test]
fn a_failed_start_after_a_removal_reports_the_removal() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let fake = Fake {
        failing: vec!["launchctl bootstrap".into()],
        ..Fake::default()
    };
    let ReplaceError { removed, cause } =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
            .unwrap_err();
    assert_eq!(removed, [OLD]);
    assert!(matches!(cause, InstallError::Command { .. }), "{cause:?}");
}

/// A bootout or `disable --now` after which the old job is still loaded or
/// active: its file stays (so `porter status` still notes it), and nothing
/// new is installed.
#[test]
fn an_old_job_still_running_after_its_stop_keeps_its_file() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let fake = Fake {
        loaded: vec![OLD.into()],
        ..Fake::default()
    };
    let e = service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
        .unwrap_err();
    assert!(e.removed.is_empty());
    assert!(matches!(e.cause, InstallError::StillRunning(_)), "{e:?}");
    assert!(old.exists());
    assert!(!fake
        .calls
        .borrow()
        .iter()
        .any(|c| c.starts_with("launchctl bootstrap")));

    let t = target(Manager::Systemd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Systemd,
        ".config/systemd/user/org.example.old-porter.service",
    );
    let fake = Fake {
        active: vec!["org.example.old-porter.service".into()],
        ..Fake::default()
    };
    let e = service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
        .unwrap_err();
    assert!(matches!(e.cause, InstallError::StillRunning(_)), "{e:?}");
    assert!(old.exists());
    assert!(!fake
        .calls
        .borrow()
        .iter()
        .any(|c| c.contains("enable org.example.porter")));
}

/// launchd may take a while to tear a booted-out job down: install asks
/// `launchctl print` until the job is gone, within the stop wait.
#[test]
fn a_job_that_takes_a_while_to_go_is_waited_for() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let old = leave_old_file(
        &t,
        Manager::Launchd,
        "Library/LaunchAgents/org.example.old-porter.plist",
    );
    let fake = Fake {
        loaded_for: std::cell::Cell::new(2),
        ..Fake::default()
    };
    let (_, removed) =
        service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT).unwrap();
    assert_eq!(removed, [OLD]);
    assert!(!old.exists());
    let prints = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("launchctl print"))
        .count();
    assert_eq!(prints, 3, "asked until it was gone");
}

/// Only "the job is not there" counts as gone. A `launchctl print` or
/// `systemctl is-active` that fails for another reason (no session, no
/// bus) is an error, and the old file stays.
#[test]
fn a_service_manager_that_cannot_be_asked_keeps_the_old_file() {
    let dir = TempDir::new();
    for (manager, rel, prefix, output) in [
        (
            Manager::Launchd,
            "Library/LaunchAgents/org.example.old-porter.plist",
            "launchctl print",
            "Unrecognized target specifier.",
        ),
        (
            Manager::Systemd,
            ".config/systemd/user/org.example.old-porter.service",
            "systemctl --user is-active",
            "Failed to connect to bus: No medium found",
        ),
    ] {
        let t = target(manager, &dir);
        let old = leave_old_file(&t, manager, rel);
        let fake = Fake {
            odd: vec![(prefix.into(), output.into())],
            ..Fake::default()
        };
        let e = service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
            .unwrap_err();
        assert!(
            matches!(&e.cause, InstallError::Command { output: o, .. } if o == output),
            "{manager:?}: {e:?}"
        );
        assert!(e.removed.is_empty(), "{manager:?}");
        assert!(old.exists(), "{manager:?}");
    }
}

/// `is-active` answers "failed" for a unit that crashed and "unknown" for
/// one systemd no longer knows: neither runs.
#[test]
fn a_failed_or_unknown_unit_counts_as_stopped() {
    for answer in ["failed\n", "unknown\n"] {
        let dir = TempDir::new();
        let t = target(Manager::Systemd, &dir);
        let old = leave_old_file(
            &t,
            Manager::Systemd,
            ".config/systemd/user/org.example.old-porter.service",
        );
        let fake = Fake {
            odd: vec![("systemctl --user is-active".into(), answer.into())],
            ..Fake::default()
        };
        let (_, removed) =
            service_manager::install_replacing(&t, &spec_unix(), &[OLD], &fake, &FREE, WAIT)
                .unwrap();
        assert_eq!(removed, [OLD], "{answer:?}");
        assert!(!old.exists(), "{answer:?}");
    }
}

/// A legacy list that names the current label: that one is replaced the
/// ordinary way, never removed as "old".
#[test]
fn the_current_label_in_the_legacy_list_is_not_removed() {
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    service_manager::install(&t, &spec_unix(), &Fake::default()).unwrap();
    let fake = Fake::default();
    let (done, removed) = service_manager::install_replacing(
        &t,
        &spec_unix(),
        &["org.example.porter"],
        &fake,
        &FREE,
        WAIT,
    )
    .unwrap();
    assert!(removed.is_empty());
    assert!(done.file.exists());
}

/// The production pair: an agent Porter wrote under `org.example.porter`
/// is moved to the published label.
#[test]
fn the_placeholder_agent_moves_to_the_public_label() {
    use porter::identity::{LEGACY_SERVICE_LABEL_STEMS, SERVICE_LABEL_STEM};
    let dir = TempDir::new();
    let t = target(Manager::Launchd, &dir);
    let spec = |label: &str| Spec {
        label: label.into(),
        ..spec_unix()
    };
    let old = under(&t.home, "Library/LaunchAgents/org.example.porter.plist");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, render_launchd(&spec("org.example.porter"))).unwrap();
    let fake = Fake::default();
    let (done, removed) = service_manager::install_replacing(
        &t,
        &spec(SERVICE_LABEL_STEM),
        LEGACY_SERVICE_LABEL_STEMS,
        &fake,
        &FREE,
        WAIT,
    )
    .unwrap();
    assert_eq!(removed, ["org.example.porter"]);
    assert!(!old.exists());
    assert_eq!(
        done.file,
        under(
            &t.home,
            "Library/LaunchAgents/io.github.manikishin.porter.plist"
        )
    );
}

/// The label stems themselves: the published one, and the placeholder the
/// daemon was installed under before publication, which install moves.
#[test]
fn the_public_label_and_its_predecessor() {
    use porter::identity::{LEGACY_SERVICE_LABEL_STEMS, SERVICE_LABEL_STEM};
    assert_eq!(SERVICE_LABEL_STEM, "io.github.manikishin.porter");
    assert_eq!(LEGACY_SERVICE_LABEL_STEMS, ["org.example.porter"]);
}

// --- The real thing, on CI runners only ----------------------------------------

/// `porter daemon install`, a daemon that answers through the service
/// manager, a second install over our own, `uninstall`, the port free again.
/// It installs a real service, so it runs only on GitHub Actions runners
/// (`GITHUB_ACTIONS=true`), and only where the user service manager can be
/// reached; elsewhere it says why it skipped.
/// The real-service tests share the label and port 7725: one at a time.
static REAL_SERVICE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn install_uninstall_roundtrip() {
    use std::io::Write as _;
    use std::process::Command;
    use std::time::{Duration, Instant};
    let _one = REAL_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    let skip = |reason: &str| {
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED install_uninstall_roundtrip: {reason}"
        );
    };
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        skip("installs a real service, so it runs on CI runners only (GITHUB_ACTIONS=true)");
        return;
    }
    if cfg!(target_os = "linux") {
        let probe = Command::new("systemctl")
            .args(["--user", "is-system-running"])
            .output();
        let reachable = probe.as_ref().is_ok_and(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned()
                + &String::from_utf8_lossy(&o.stderr);
            !text.contains("Failed to connect") && !text.contains("No medium")
        });
        if !reachable {
            skip(&format!(
                "no systemd user manager on this runner: {probe:?}"
            ));
            return;
        }
    }
    let port = "7725";
    let dir = TempDir::new();
    let porter_home = dir.0.join("porter home");
    let porter = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_porter"));
        c.args(args)
            .env("PORTER_HOME", &porter_home)
            .env("PORTER_PORT", port);
        // macOS: the agent goes to a temp home's LaunchAgents and launchd
        // loads it by path. Linux and Windows keep the runner's own home,
        // where their service managers look.
        if cfg!(target_os = "macos") {
            c.env("HOME", dir.0.join("home"));
        }
        c.output().unwrap()
    };
    #[cfg(windows)]
    {
        // A task gets the user's environment, not the installing shell's.
        for (k, v) in [
            ("PORTER_HOME", porter_home.display().to_string()),
            ("PORTER_PORT", port.to_string()),
        ] {
            let out = Command::new("setx").args([k, &v]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
        }
    }
    let answers = || porter(&["status", "--json"]).status.code() == Some(0);
    let wait = |cond: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < deadline {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    };
    assert!(!answers(), "no daemon on {port} before the test");
    let install = porter(&["daemon", "install"]);
    let installed = install.status.code() == Some(0) && wait(&answers);
    let again = porter(&["daemon", "install"]);
    let still = wait(&answers);
    let uninstall = porter(&["daemon", "uninstall"]);
    let gone = wait(&|| !porter::net::is_listening(7725));
    let twice = porter(&["daemon", "uninstall"]);
    #[cfg(windows)]
    for k in ["PORTER_HOME", "PORTER_PORT"] {
        let _ = Command::new("reg")
            .args(["delete", r"HKCU\Environment", "/v", k, "/f"])
            .output();
    }
    let log = std::fs::read_to_string(porter_home.join("daemon.log")).unwrap_or_default();
    assert!(
        installed,
        "installed and answering: {install:?}\ndaemon.log:\n{log}"
    );
    assert_eq!(
        again.status.code(),
        Some(0),
        "a second install replaces ours: {again:?}"
    );
    assert!(still, "answering after the second install");
    assert_eq!(uninstall.status.code(), Some(0), "{uninstall:?}");
    assert!(gone, "uninstall stops the daemon");
    assert_eq!(twice.status.code(), Some(0), "{twice:?}");
    assert!(
        String::from_utf8_lossy(&twice.stdout).contains("is not installed"),
        "{twice:?}"
    );
    // A pass that ran, told apart from a skip in the CI log.
    let _ = writeln!(
        std::io::stderr(),
        "RAN install_uninstall_roundtrip: {:?}",
        porter::service_manager::Manager::here()
    );
}

/// The label change for real, on macOS CI runners only: a daemon running as
/// a launchd agent under the placeholder label `org.example.porter` and
/// holding port 7725; the install boots it out, waits until launchd no
/// longer has the job and the port is free, and starts the daemon under the
/// published label, which answers within 5 s of the install's end. Prints
/// how long the install took and how often it asked `launchctl print`.
/// It runs `install_replacing()` with the CLI's wait and the real commands
/// (through a runner that counts the asks), not the binary, whose output
/// has no counts.
#[cfg(target_os = "macos")]
#[test]
fn install_moves_a_running_daemon_from_the_old_label() {
    use std::io::Write as _;
    use std::process::Command;
    use std::time::{Duration, Instant};
    let _one = REAL_SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    let test = "install_moves_a_running_daemon_from_the_old_label";
    let skip = |reason: &str| {
        let _ = writeln!(std::io::stderr(), "SKIPPED {test}: {reason}");
    };
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        skip("installs a real launchd agent, so it runs on CI runners only (GITHUB_ACTIONS=true)");
        return;
    }
    const OLD_LABEL: &str = "org.example.porter";
    let new_label = porter::identity::SERVICE_LABEL_STEM;
    // The test boots out both labels in its gui domain: never where this
    // user has installed either for real.
    if let Some(real) = std::env::var_os("HOME") {
        for label in [OLD_LABEL, new_label] {
            let file = PathBuf::from(&real)
                .join("Library")
                .join("LaunchAgents")
                .join(format!("{label}.plist"));
            if file.exists() {
                skip(&format!(
                    "{} exists: this user runs a real Porter daemon",
                    file.display()
                ));
                return;
            }
        }
    }
    let port = "7725";
    let dir = TempDir::new();
    let home = dir.0.join("home");
    let porter_home = dir.0.join("porter home");
    let uid: u32 = String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let launchctl = |args: &[&str]| Command::new("launchctl").args(args).output().unwrap();
    let porter = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_porter"))
            .args(args)
            .env("HOME", &home)
            .env("PORTER_HOME", &porter_home)
            .env("PORTER_PORT", port)
            .output()
            .unwrap()
    };
    let answers = || porter(&["status", "--json"]).status.code() == Some(0);
    let within = |limit: Duration, cond: &dyn Fn() -> bool| {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    };
    /// Boots out both labels whatever happens to the test.
    struct Cleanup(u32);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for label in ["org.example.porter", porter::identity::SERVICE_LABEL_STEM] {
                let _ = Command::new("launchctl")
                    .args(["bootout", &format!("gui/{}/{label}", self.0)])
                    .output();
            }
        }
    }
    let _cleanup = Cleanup(uid);
    assert!(!answers(), "no daemon on {port} before the test");
    let spec = |label: &str| Spec {
        label: label.into(),
        exe: PathBuf::from(env!("CARGO_BIN_EXE_porter")),
        env: vec![
            ("PORTER_HOME".into(), porter_home.display().to_string()),
            ("PORTER_PORT".into(), port.into()),
        ],
        user: String::new(),
    };
    let old_file = under(&home, "Library/LaunchAgents/org.example.porter.plist");
    std::fs::create_dir_all(old_file.parent().unwrap()).unwrap();
    std::fs::write(&old_file, render_launchd(&spec(OLD_LABEL))).unwrap();
    let boot = launchctl(&[
        "bootstrap",
        &format!("gui/{uid}"),
        &old_file.display().to_string(),
    ]);
    assert!(boot.status.success(), "{boot:?}");
    assert!(
        within(Duration::from_secs(45), &answers),
        "the old daemon answers on {port}"
    );

    /// The real commands, counting `launchctl print`.
    struct Counting(std::cell::Cell<usize>);
    impl Runner for Counting {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<Ran> {
            if program == "launchctl" && args.first().is_some_and(|a| a == "print") {
                self.0.set(self.0.get() + 1);
            }
            service_manager::System.run(program, args)
        }
    }
    struct Live;
    impl Ports for Live {
        fn listening(&self, port: u16) -> bool {
            porter::net::is_listening(port)
        }
        fn holder(&self, port: u16) -> String {
            format!("a process on {port}")
        }
    }
    let t = Target {
        manager: Manager::Launchd,
        home: home.clone(),
        config_home: home.join(".config"),
        porter_home: porter_home.clone(),
        uid,
        stop_wait: service_manager::STOP_WAIT,
    };
    let runner = Counting(std::cell::Cell::new(0));
    let started = Instant::now();
    let moved = service_manager::install_replacing(
        &t,
        &spec(new_label),
        porter::identity::LEGACY_SERVICE_LABEL_STEMS,
        &runner,
        &Live,
        service_manager::STOP_WAIT,
    );
    let took = started.elapsed();
    let old_gone = !launchctl(&["print", &format!("gui/{uid}/{OLD_LABEL}")])
        .status
        .success();
    let new_answers = within(Duration::from_secs(5), &answers);
    let _ = writeln!(
        std::io::stderr(),
        "MEASURED {test}: install took {} ms, print tries {}",
        took.as_millis(),
        runner.0.get()
    );
    let uninstall = porter(&["daemon", "uninstall"]);
    let log = std::fs::read_to_string(porter_home.join("daemon.log")).unwrap_or_default();
    let (_, removed) = moved.unwrap_or_else(|e| panic!("{e:?}\ndaemon.log:\n{log}"));
    assert_eq!(removed, [OLD_LABEL]);
    assert!(old_gone, "the old job is booted out");
    assert!(!old_file.exists(), "the old agent's file is removed");
    assert!(
        new_answers,
        "the daemon answers under the new label within 5 s\n{log}"
    );
    assert_eq!(uninstall.status.code(), Some(0), "{uninstall:?}");
    let _ = writeln!(std::io::stderr(), "RAN {test}");
}

/// Review of T12, item 2: whether a task with `RestartOnFailure` is started
/// again after its action exits non-zero (a crashed daemon), or only when
/// it fails to launch. Measured on Windows CI runners: a task whose action
/// writes a line and exits 1, run once, then one restart interval (1 min)
/// and some. The docs say "no automatic restart after a crash", and this
/// holds them to it: a second run turns it red.
#[cfg(windows)]
#[test]
fn task_restart_on_failure_after_a_failing_exit() {
    use std::io::Write as _;
    use std::process::Command;
    use std::time::Duration;
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED task_restart_on_failure_after_a_failing_exit: creates a scheduled task, so it runs on CI runners only"
        );
        return;
    }
    let dir = TempDir::new();
    let runs = dir.0.join("runs.txt");
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(d), Ok(n)) => format!(r"{d}\{n}"),
        (_, Ok(n)) => n,
        _ => String::new(),
    };
    let spec = Spec {
        label: format!("porter-restart-test-{}", std::process::id()),
        exe: PathBuf::from(r"C:\Windows\System32\cmd.exe"),
        env: Vec::new(),
        user,
    };
    // The task as `porter daemon install` writes it, with an action that
    // fails at once.
    let xml = render_task(&spec).replace(
        "<Arguments>daemon run</Arguments>",
        &format!(
            "<Arguments>/c echo run&gt;&gt;\"{}\" &amp; exit /b 1</Arguments>",
            runs.display()
        ),
    );
    let file = dir.0.join("task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    for unit in xml.replace('\n', "\r\n").encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&file, bytes).unwrap();
    let task = format!(r"\{}", spec.label);
    let schtasks = |args: &[&str]| Command::new("schtasks").args(args).output().unwrap();
    let created = schtasks(&[
        "/Create",
        "/TN",
        &task,
        "/XML",
        &file.display().to_string(),
        "/F",
    ]);
    let ran = schtasks(&["/Run", "/TN", &task]);
    std::thread::sleep(Duration::from_secs(80));
    let count = std::fs::read_to_string(&runs)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.trim() == "run")
        .count();
    let _ = schtasks(&["/End", "/TN", &task]);
    let _ = schtasks(&["/Delete", "/TN", &task, "/F"]);
    let _ = writeln!(
        std::io::stderr(),
        "MEASURED task_restart_on_failure_after_a_failing_exit: runs={count} in 80 s (one restart interval is 1 min)"
    );
    assert!(created.status.success(), "{created:?}");
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(
        count, 1,
        "the task ran once and was not restarted after exit 1; if it was, Task Scheduler does restart a crashed daemon and the docs can say so"
    );
}
