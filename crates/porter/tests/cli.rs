//! Binary smoke tests: run the built `porter` executable.

use std::process::Command;

fn porter() -> Command {
    Command::new(env!("CARGO_BIN_EXE_porter"))
}

#[test]
fn porter_version_runs() {
    let out = porter().arg("--version").output().expect("run porter");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).expect("utf-8");
    assert_eq!(
        stdout.trim(),
        format!("porter {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn unknown_arguments_exit_1_with_usage() {
    let out = porter().arg("--no-such-flag").output().expect("run porter");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: porter"));
}

// ── check and list ───────────────────────────────────────────────────────────

use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/registry")
        .join(name)
}

/// An empty, private home folder for one test.
fn empty_home(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("home-{test}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `porter` with a made-up home and no registry override, so the user's own
/// `~/.porter` is never read.
fn porter_in(home: &Path) -> Command {
    let mut c = porter();
    c.env("PORTER_HOME", home).env_remove("PORTER_REGISTRY");
    c
}

fn run(c: &mut Command) -> (Option<i32>, String, String) {
    let out = c.output().expect("run porter");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn check_exit_codes() {
    let home = empty_home("check-exit-codes");
    // 0: valid.
    let (code, out, _) = run(porter_in(&home).arg("check").arg(fixture("valid.yaml")));
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("OK: 2 projects, 8 services"), "{out}");
    // 0: warnings only.
    let file = fixture("rule-avoid-port.yaml");
    let (code, out, _) = run(porter_in(&home).arg("check").arg(&file));
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains(&format!(
            "{}:11  warning  port-in-avoid  port 41009",
            file.display()
        )),
        "{out}"
    );
    // 1: a rule error, as file:line  error  rule  message.
    let file = fixture("rule-blocks-overlap.yaml");
    let (code, out, _) = run(porter_in(&home).arg("check").arg(&file));
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains(&format!("{}:13  error  block-overlap  ", file.display())),
        "{out}"
    );
    assert!(out.contains("INVALID: 1 error"), "{out}");
    // 1: a schema error.
    let file = fixture("schema-cmd-as-string.yaml");
    let (code, out, _) = run(porter_in(&home).arg("check").arg(&file));
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains(&format!(
            "{}:11  error  schema  cmd must be a list",
            file.display()
        )),
        "{out}"
    );
    // 2: the named file does not exist.
    let (code, _, err) = run(porter_in(&home).arg("check").arg(home.join("nothing.yaml")));
    assert_eq!(code, Some(2));
    assert!(err.contains("nothing.yaml"), "{err}");
    // 2: no file named and no registry in the home folder.
    let (code, _, err) = run(porter_in(&home).arg("check"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("no registry — run `porter adopt <path>` or `porter migrate <v1-file>`"),
        "{err}"
    );
    // The default file comes from PORTER_REGISTRY.
    let (code, _, _) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("valid.yaml"))
        .arg("check"));
    assert_eq!(code, Some(0));
    // ... or from <home>/registry.yaml.
    std::fs::copy(
        fixture("rule-blocks-overlap.yaml"),
        home.join("registry.yaml"),
    )
    .unwrap();
    let (code, _, _) = run(porter_in(&home).arg("check"));
    assert_eq!(code, Some(1));
}

#[test]
fn check_json_shape() {
    let home = empty_home("check-json");
    let (code, out, _) = run(porter_in(&home)
        .args(["check", "--json"])
        .arg(fixture("rule-port-booked-twice.yaml")));
    assert_eq!(code, Some(1));
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["valid"], false);
    assert_eq!(v["errors"][0]["rule"], "port-duplicate");
    assert_eq!(
        v["errors"][0]["path"],
        "/projects/0/activities/0/services/0/port"
    );
    assert_eq!(v["errors"][0]["line"], 18);
    assert!(v["warnings"].as_array().unwrap().is_empty());

    let (code, out, _) = run(porter_in(&home)
        .args(["check", "--json"])
        .arg(fixture("schema-unquoted-date.yaml")));
    assert_eq!(code, Some(1));
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["errors"][0]["rule"], "schema");
    assert_eq!(v["errors"][0]["line"], 14);
    assert_eq!(v["errors"][0]["path"], serde_json::Value::Null);

    let (_, out, _) = run(porter_in(&home)
        .args(["check", "--json"])
        .arg(fixture("valid.yaml")));
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(
        (
            v["valid"].clone(),
            v["projects"].clone(),
            v["services"].clone()
        ),
        (true.into(), 2.into(), 8.into())
    );
}

#[test]
fn list_json_shape() {
    let home = empty_home("list-json");
    let (code, out, err) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("valid.yaml"))
        .args(["list", "--json"]));
    assert_eq!(code, Some(0), "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    let shop = &v["projects"][0];
    assert_eq!(shop["id"], "demo-shop");
    assert_eq!(shop["title"], "Demo shop");
    assert_eq!(shop["path"], "~/code/demo-shop");
    assert_eq!(shop["blocks"], serde_json::json!([41000]));
    let web = &shop["services"][0];
    assert_eq!(web["key"], "demo-shop/web");
    assert_eq!(web["port"], 41000);
    assert_eq!(web["kind"], "process");
    assert_eq!(
        web["cmd"],
        serde_json::json!(["npm", "run", "dev", "--port", "41000"])
    );
    assert_eq!(web["cwd"], ".");
    assert_eq!(web["title"], serde_json::Value::Null);
    assert_eq!(shop["services"][1]["health"], "/health");
    assert_eq!(shop["services"][2]["container"], "demo-shop-db");
    assert_eq!(
        shop["services"][3]["compose"],
        serde_json::json!({ "file": "compose.yaml", "service": "cache" })
    );
    assert_eq!(shop["services"][4]["kind"], "reserved");
    assert_eq!(
        shop["services"][5]["outside_block"],
        "fixed by the preview host"
    );
    let stand = &shop["activities"][0];
    assert_eq!(
        (stand["id"].clone(), stand["opened"].clone()),
        ("sample-data-stand".into(), "2026-11-24".into())
    );
    assert_eq!(stand["services"][0]["key"], "demo-shop/stand-web");
    // The archive is history, not a booking: `porter history` shows it.
    assert!(shop.get("archive").is_none());
    assert_eq!(v["projects"][1]["path"], serde_json::Value::Null);

    // One project.
    let (code, out, _) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("valid.yaml"))
        .args(["list", "demo-blog", "--json"]));
    assert_eq!(code, Some(0));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["projects"].as_array().unwrap().len(), 1);
    assert_eq!(v["projects"][0]["id"], "demo-blog");
}

#[test]
fn list_prints_projects_services_and_activities() {
    let home = empty_home("list-human");
    let (code, out, _) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("valid.yaml"))
        .arg("list"));
    assert_eq!(code, Some(0));
    for needle in [
        "demo-shop",
        "41000–41009",
        "demo-shop/web",
        "npm run dev --port 41000",
        "sample-data-stand",
        "demo-shop/stand-web",
        "demo-blog",
    ] {
        assert!(out.contains(needle), "{needle} missing in\n{out}");
    }
    assert!(
        !out.contains("demo-shop/deck"),
        "archived service listed:\n{out}"
    );
    // Activity services sit one level deeper than project services, and the
    // kind and command columns still line up.
    let web = out.lines().find(|l| l.contains("demo-shop/web ")).unwrap();
    let stand = out
        .lines()
        .find(|l| l.contains("demo-shop/stand-web"))
        .unwrap();
    assert!(
        web.starts_with("  41000") && stand.starts_with("    41005"),
        "{out}"
    );
    assert_eq!(web.find("process"), stand.find("process"), "{out}");
}

#[test]
fn list_errors() {
    let home = empty_home("list-errors");
    let (code, _, err) = run(porter_in(&home).arg("list"));
    assert_eq!(code, Some(2));
    assert!(
        err.contains("no registry — run `porter adopt <path>` or `porter migrate <v1-file>`"),
        "{err}"
    );
    let (code, _, err) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("valid.yaml"))
        .args(["list", "no-such-project"]));
    assert_eq!(code, Some(1));
    assert!(err.contains("no-such-project"), "{err}");
    let (code, _, err) = run(porter_in(&home)
        .env("PORTER_REGISTRY", fixture("schema-version-1.yaml"))
        .arg("list"));
    assert_eq!(code, Some(1));
    assert!(err.contains("version must be 2"), "{err}");
}

#[test]
fn bad_arguments_exit_1() {
    let home = empty_home("bad-args");
    for args in [
        vec!["check", "--frobnicate"],
        vec!["check", "a.yaml", "b.yaml"],
        vec!["list", "a", "b"],
        vec!["frobnicate"],
    ] {
        let (code, _, err) = run(porter_in(&home).args(&args));
        assert_eq!(code, Some(1), "{args:?}");
        assert!(err.contains("usage"), "{args:?}: {err}");
    }
    let (code, out, _) = run(porter_in(&home).arg("--help"));
    assert_eq!(code, Some(0));
    assert!(
        out.contains("porter check") && out.contains("porter list"),
        "{out}"
    );
}

/// Every command `porter --help` lists.
const COMMANDS: &[&str] = &[
    "check", "list", "book", "add", "service", "release", "history", "adopt", "migrate", "status",
    "start", "stop", "logs", "ui", "daemon",
];

#[test]
fn every_command_prints_help_of_its_own() {
    let home = empty_home("command-help");
    let (_, global, _) = run(porter_in(&home).arg("--help"));
    let mut seen: Vec<String> = Vec::new();
    for name in COMMANDS {
        assert!(
            global.contains(&format!("porter {name} ")),
            "{name}: {global}"
        );
        let (code, out, err) = run(porter_in(&home).args([name, "--help"]));
        assert_eq!(code, Some(0), "{name}");
        assert_eq!(err, "", "{name}");
        assert!(
            out.starts_with(&format!("porter {name} — ")),
            "{name}: {out}"
        );
        assert!(
            out.contains(&format!("usage: porter {name}")),
            "{name}: {out}"
        );
        assert!(out.contains("examples:"), "{name}: {out}");
        assert!(out.contains("exit codes:"), "{name}: {out}");
        assert!(!seen.contains(&out), "{name}: same help as another command");
        for form in [vec![*name, "-h"], vec!["help", name]] {
            let (code, same, _) = run(porter_in(&home).args(&form));
            assert_eq!((code, &same), (Some(0), &out), "{form:?}");
        }
        seen.push(out);
    }
    assert!(global.contains("porter <command> --help"), "{global}");
}

#[test]
fn help_for_an_unknown_command_exits_1_with_the_usage() {
    let home = empty_home("help-unknown");
    for args in [vec!["help", "nope"], vec!["nope", "--help"]] {
        let (code, out, err) = run(porter_in(&home).args(&args));
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(out, "", "{args:?}");
        assert!(
            err.starts_with("unknown command \"nope\""),
            "{args:?}: {err}"
        );
        assert!(err.contains("usage: porter <command>"), "{args:?}: {err}");
    }
}

#[test]
fn a_mistake_in_a_command_prints_that_commands_help() {
    let home = empty_home("command-mistake");
    let (code, _, err) = run(porter_in(&home).args(["book", "shop"]));
    assert_eq!(code, Some(1));
    assert!(err.starts_with("missing <activity>\n"), "{err}");
    assert!(err.contains("usage: porter book <project>"), "{err}");
    assert!(!err.contains("\ncommands:\n"), "{err}");
    let (code, _, err) = run(porter_in(&home).arg("migrate"));
    assert_eq!(code, Some(1));
    assert!(err.contains("usage: porter migrate <v1-file>"), "{err}");
}

#[test]
fn help_after_the_double_dash_belongs_to_the_command() {
    // No registry: the add is attempted (exit 2), no help is printed.
    let home = empty_home("help-after-dash");
    let (code, out, err) = run(porter_in(&home).args([
        "add", "shop", "stand", "web", "--port", "7602", "--", "npm", "run", "dev", "--help",
    ]));
    assert_eq!(code, Some(2), "{out}{err}");
    assert!(
        !out.contains("usage") && !err.contains("usage"),
        "{out}{err}"
    );
}

#[test]
fn check_reads_a_crlf_registry() {
    let home = empty_home("check-crlf");
    let lf = std::fs::read_to_string(fixture("rule-blocks-overlap.yaml"))
        .unwrap()
        .replace("\r\n", "\n");
    let file = home.join("windows registry.yaml");
    std::fs::write(&file, lf.replace('\n', "\r\n")).unwrap();
    let (code, out, _) = run(porter_in(&home).arg("check").arg(&file));
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains(&format!("{}:13  error  block-overlap  ", file.display())),
        "{out}"
    );
    let valid = std::fs::read_to_string(fixture("valid.yaml"))
        .unwrap()
        .replace("\r\n", "\n");
    std::fs::write(&file, valid.replace('\n', "\r\n")).unwrap();
    let (code, out, _) = run(porter_in(&home).arg("check").arg(&file));
    assert_eq!(code, Some(0), "{out}");
}
