//! `porter migrate <v1-file>` (plan T5, spec §5.7). All registries here are
//! made up; none is copied from the v0.1 fixtures that hold personal data.

use std::path::{Path, PathBuf};
use std::process::Command;

use porter::registry::check::check;
use porter::registry::migrate::{migrate, MigrateError};
use porter::registry::model::{Note, Registry};
use porter::registry::parse::parse;

const TODAY: &str = "2026-11-27";

/// A v1 registry with every kind of service and every optional v1 field.
const V1_FULL: &str = r#"# The author's comment at the top.
version: 1
allocation:
  block_size: 10
  first_block: 7600
avoid:
  - ports: [7609, 7619]
    reason: "a tool default: made up"
    checked: "2026-10-01"
  - ports: [7629]
    reason: another tool
projects:
  # The first project.
  - id: shop
    title: Example shop
    path: ~/code/shop
    blocks: [7700, 7710]
    booked: "2026-09-20"
    services:
      - port: 7700
        id: web
        title: Dev server
        kind: process
        cmd: [npm, run, dev, --, --port, 7700]
        cwd: frontend
        env: { NODE_ENV: development, WORKERS: 2, VERBOSE: true }
        health: { http: /healthz }
      - port: 7701
        id: db
        kind: docker
        container: shop-db
      - port: 7702
        id: cache
        kind: docker
        compose: { file: compose.yaml, service: cache }
      - port: 7709
        id: tunnel
        title: "tunnel: a booking without a command"
        kind: reserved
      - port: 7790
        id: extra
        kind: process
        cmd: [node, extra.js]
        outside_block: the agreed extra port
    history:
      - date: "2026-09-24"
        note: 7703–7704 demo stands, released
  - id: notes-only
    title: A project with nothing running
    blocks: [7720]
    services: []
"#;

/// The same registry as written in v2 by hand: what migrate must produce.
const V2_EXPECTED: &str = r#"
version: 2
allocation:
  block_size: 10
  first_block: 7600
avoid:
  - ports: [7609, 7619]
    reason: "a tool default: made up"
    checked: "2026-10-01"
  - ports: [7629]
    reason: another tool
projects:
  - id: shop
    title: Example shop
    path: ~/code/shop
    blocks: [7700, 7710]
    services:
      - { port: 7700, id: web, title: Dev server, kind: process, cmd: [npm, run, dev, --, --port, "7700"], cwd: frontend, env: { NODE_ENV: development, WORKERS: "2", VERBOSE: "true" }, health: { http: /healthz } }
      - { port: 7701, id: db, kind: docker, container: shop-db }
      - { port: 7702, id: cache, kind: docker, compose: { file: compose.yaml, service: cache } }
      - { port: 7709, id: tunnel, title: "tunnel: a booking without a command", kind: reserved }
      - { port: 7790, id: extra, kind: process, cmd: [node, extra.js], outside_block: the agreed extra port }
    notes:
      - { date: "2026-09-20", note: "blocks 7700, 7710 booked" }
      - { date: "2026-09-24", note: "7703–7704 demo stands, released" }
  - id: notes-only
    title: A project with nothing running
    blocks: [7720]
    services: []
"#;

fn migrated(v1: &str) -> (String, Registry) {
    let m = migrate(v1, "made-up/port-registry.yaml", TODAY).expect("migrates");
    let reg = parse(&m.text).unwrap_or_else(|e| panic!("the result parses: {e:?}\n{}", m.text));
    (m.text, reg)
}

#[test]
fn migrate_keeps_every_project_and_service() {
    let (_, got) = migrated(V1_FULL);
    let expected = parse(V2_EXPECTED).expect("the expected v2 parses");
    assert_eq!(got, expected);
}

#[test]
fn migrate_history_becomes_notes() {
    // History notes as they come in a hand-kept v1 file: port ranges in prose,
    // colons and quotes, a multi-line block scalar, non-ASCII text, a date
    // range in the text, entries out of date order (kept in file order).
    let v1 = r#"version: 1
allocation: { block_size: 10, first_block: 7600 }
projects:
  - id: lab
    title: Lab
    blocks: [7800]
    booked: "2026-08-01"
    services: []
    history:
      - { date: "2026-08-10", note: "7801-7803: three stands for a demo" }
      - date: "2026-08-03"
        note: 'port 7805 "preview", freed'
      - date: "2026-08-20"
        note: |
          7806–7809 for a workshop;
          released after 2026-08-25
      - date: "2026-09-01"
        note: Прототип на 7804 снят
"#;
    let (_, reg) = migrated(v1);
    let notes = &reg.projects[0].notes;
    let expected = vec![
        Note {
            date: "2026-08-01".into(),
            note: "blocks 7800 booked".into(),
        },
        Note {
            date: "2026-08-10".into(),
            note: "7801-7803: three stands for a demo".into(),
        },
        Note {
            date: "2026-08-03".into(),
            note: "port 7805 \"preview\", freed".into(),
        },
        Note {
            date: "2026-08-20".into(),
            note: "7806–7809 for a workshop;\nreleased after 2026-08-25\n".into(),
        },
        Note {
            date: "2026-09-01".into(),
            note: "Прототип на 7804 снят".into(),
        },
    ];
    assert_eq!(notes, &expected);
    assert!(
        reg.projects[0].activities.is_empty(),
        "migrate guesses no activities"
    );
    assert!(reg.projects[0].archive.is_empty());
}

#[test]
fn migrate_result_checks_clean() {
    let (_, reg) = migrated(V1_FULL);
    let report = check(&reg);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

#[test]
fn migrate_writes_a_header_and_keeps_the_project_order() {
    let (text, reg) = migrated(V1_FULL);
    let mut lines = text.lines();
    assert!(lines
        .next()
        .unwrap()
        .starts_with("# yaml-language-server: $schema="));
    assert_eq!(
        lines.next().unwrap(),
        "# Migrated by `porter migrate` from made-up/port-registry.yaml on 2026-11-27 (UTC). The v1 file is left in place."
    );
    let ids: Vec<&str> = reg.projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["shop", "notes-only"]);
    assert!(text.contains("version: 2\n"));
}

#[test]
fn migrate_refuses_an_invalid_v1_file_with_its_line() {
    let v1 = "version: 1\nallocation: { block_size: 10, first_block: 7600 }\nprojects:\n  - id: x\n    title: X\n    blocks: [7700]\n    services:\n      - { port: 7700, id: web, kind: process }\n";
    match migrate(v1, "made-up.yaml", TODAY) {
        Err(MigrateError::V1Invalid(errors)) => {
            assert!(errors.iter().any(|e| e.line == 8), "{errors:?}");
        }
        other => panic!("expected V1Invalid, got {other:?}"),
    }
    // A v2 file is not a v1 file.
    assert!(matches!(
        migrate(V2_EXPECTED, "made-up.yaml", TODAY),
        Err(MigrateError::V1Invalid(_))
    ));
}

#[test]
fn migrate_refuses_what_v2_does_not_allow_with_v1_lines() {
    // Valid v1 (no upper limit on block_size), but v2 allows at most 1000.
    let v1 = "version: 1\nallocation:\n  block_size: 2000\n  first_block: 7600\nprojects: []\n";
    match migrate(v1, "made-up.yaml", TODAY) {
        Err(MigrateError::SchemaInvalid(errors)) => {
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_eq!(errors[0].line, 3, "the line of block_size in the v1 file");
            assert!(errors[0].message.contains("1000"), "{errors:?}");
        }
        other => panic!("expected SchemaInvalid, got {other:?}"),
    }
}

#[test]
fn migrate_refuses_a_result_that_fails_check() {
    // Valid against the v1 schema, but a port is booked twice: v0.1 `check`
    // would have said so too. Nothing is written.
    let v1 = "version: 1\nallocation: { block_size: 10, first_block: 7600 }\nprojects:\n  - id: x\n    title: X\n    blocks: [7700]\n    services:\n      - { port: 7700, id: a, kind: reserved }\n      - { port: 7700, id: b, kind: reserved }\n";
    match migrate(v1, "made-up.yaml", TODAY) {
        Err(MigrateError::ResultInvalid { errors, .. }) => {
            assert!(
                errors.iter().any(|f| f.rule == "port-duplicate"),
                "{errors:?}"
            );
        }
        other => panic!("expected ResultInvalid, got {other:?}"),
    }
}

/// v0.1 read the registry with `yaml` 2.x (YAML 1.2 core) and ran `String()`
/// of every `cmd` item and `env` value; migrate must keep exactly those
/// strings, not js-yaml 3's reading of the same text (`0755` is 755 there,
/// 493 in js-yaml). The expected strings are v0.1's own output
/// (`scripts/v01-cmd-scalars-golden.ts`, still runnable: tests/fixtures/README.md).
#[test]
fn migrate_keeps_what_v01_ran_for_plain_cmd_and_env_values() {
    let golden: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/v01-cmd-scalars.json")).unwrap();
    let raws: Vec<&str> = golden.iter().map(|r| r["raw"].as_str().unwrap()).collect();
    // A boolean is not a `cmd` item in v1 (v0.1 refused it too); `env` takes all.
    let in_cmd: Vec<&serde_json::Value> =
        golden.iter().filter(|r| r["type"] != "boolean").collect();
    let cmd = in_cmd
        .iter()
        .map(|r| r["raw"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    let env: Vec<String> = raws
        .iter()
        .enumerate()
        .map(|(i, r)| format!("E{i}: {r}"))
        .collect();
    let v1 = format!(
        "version: 1\nallocation: {{ block_size: 10, first_block: 7600 }}\nprojects:\n  - id: x\n    title: X\n    blocks: [7700]\n    services:\n      - port: 7700\n        id: web\n        kind: process\n        cmd: [tool, {cmd}]\n        env: {{ {} }}\n",
        env.join(", ")
    );
    let (text, reg) = migrated(&v1);
    let service = &reg.projects[0].services[0];
    let porter::registry::model::ServiceKind::Process { cmd, .. } = &service.kind else {
        panic!("a process")
    };
    let mut wrong = Vec::new();
    for (k, row) in in_cmd.iter().enumerate() {
        let (raw, ran) = (row["raw"].as_str().unwrap(), row["ran"].as_str().unwrap());
        if cmd[k + 1] != ran {
            wrong.push(format!(
                "cmd {raw}: v0.1 ran {ran:?}, migrate wrote {:?}",
                cmd[k + 1]
            ));
        }
    }
    for (i, row) in golden.iter().enumerate() {
        let (raw, ran) = (row["raw"].as_str().unwrap(), row["ran"].as_str().unwrap());
        let got = &service.env[&format!("E{i}")];
        if got != ran {
            wrong.push(format!(
                "env {raw}: v0.1 ran {ran:?}, migrate wrote {got:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}\n\n{text}", wrong.join("\n"));

    // Every one of them reads back the same from the written file.
    let again = parse(&text).unwrap();
    assert_eq!(again, reg);

    // A boolean `cmd` item is refused, as v0.1's check refused it.
    let bad = "version: 1\nallocation: { block_size: 10, first_block: 7600 }\nprojects:\n  - { id: x, title: X, blocks: [7700], services: [{ port: 7700, id: web, kind: process, cmd: [tool, true] }] }\n";
    assert!(matches!(
        migrate(bad, "made-up.yaml", TODAY),
        Err(MigrateError::V1Invalid(_))
    ));
}

/// The e2e fixture registry, as Playwright's gate (T13) will read it.
const E2E_V1: &str = "../../tests/fixtures/e2e-registry.yaml";
const E2E_V2: &str = "../../tests/fixtures/e2e-registry.v2.yaml";

#[test]
fn migrate_e2e_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let v1 = std::fs::read_to_string(root.join(E2E_V1)).unwrap();
    let m = migrate(&v1, "tests/fixtures/e2e-registry.yaml", "2026-11-27").expect("migrates");
    let committed = root.join(E2E_V2);
    // To regenerate after an intended change of the output:
    //   PORTER_REGENERATE_FIXTURES=1 cargo test --test migrate migrate_e2e_fixture
    if std::env::var_os("PORTER_REGENERATE_FIXTURES").is_some() {
        std::fs::write(&committed, &m.text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&committed).expect("the committed v2 fixture");
    assert_eq!(
        on_disk, m.text,
        "regenerating the v2 fixture gives other bytes"
    );

    // Every project and service survives; the `{{FX}}` placeholder that
    // playwright.config.ts fills in stays as it is.
    let reg = parse(&on_disk).unwrap();
    let keys: Vec<String> = reg.services().map(|(k, _, _)| k.0).collect();
    assert_eq!(keys, vec!["demo/web", "demo/tunnel", "demo/broken"]);
    assert_eq!(reg.projects[0].path.as_deref(), Some("{{FX}}"));
    assert!(check(&reg).errors.is_empty());
}

// ── The command ─────────────────────────────────────────────────────────────

/// A throwaway folder, removed at the end even when the test fails.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir =
            std::env::temp_dir().join(format!("porter-test-migrate-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `porter migrate` with `PORTER_HOME` set for the child only.
fn porter_migrate(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_porter"))
        .arg("migrate")
        .args(args)
        .env("PORTER_HOME", home)
        .env_remove("PORTER_REGISTRY")
        .output()
        .expect("run porter")
}

#[test]
fn migrate_leaves_v1_file_in_place() {
    let t = Temp::new("in-place");
    let v1 = t.0.join("port-registry.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("porter home");
    let out = porter_migrate(&home, &[v1.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&v1).unwrap(),
        V1_FULL,
        "the v1 file is untouched"
    );
    let written = std::fs::read_to_string(home.join("registry.yaml")).expect("the v2 registry");
    assert_eq!(parse(&written).unwrap(), parse(V2_EXPECTED).unwrap());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("2 projects"), "{stdout}");
}

#[test]
fn migrate_refuses_existing_target() {
    let t = Temp::new("existing");
    let v1 = t.0.join("port-registry.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("registry.yaml"), "# somebody's v2 registry\n").unwrap();
    let out = porter_migrate(&home, &[v1.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(
        std::fs::read_to_string(home.join("registry.yaml")).unwrap(),
        "# somebody's v2 registry\n",
        "the existing registry is untouched"
    );
}

/// `migrate` writes through the one writer (POR-30): it waits for
/// `registry.lock`, so a registry another command creates under the lock
/// meanwhile (a first `porter adopt`) is refused, never replaced.
#[test]
fn migrate_waits_for_the_lock_and_refuses_a_registry_made_meanwhile() {
    use std::time::{Duration, Instant};

    let t = Temp::new("lock");
    let v1 = t.0.join("v1.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("registry.lock"))
        .unwrap();
    lock.lock().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_porter"))
        .args(["migrate", v1.to_str().unwrap()])
        .env("PORTER_HOME", &home)
        .env_remove("PORTER_REGISTRY")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run porter");
    // While the lock is held, migrate must not finish or write anything.
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1500) {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let registry = home.join("registry.yaml");
    let waiting = child.try_wait().unwrap().is_none();
    let early = registry.exists();
    // Another writer creates the registry under the lock, then lets go.
    if waiting && !early {
        std::fs::write(&registry, "# made by another writer\n").unwrap();
    }
    lock.unlock().unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        waiting,
        "migrate finished while another writer held the lock: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !early,
        "migrate wrote the registry while another writer held the lock"
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("already exists"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(&registry).unwrap(),
        "# made by another writer\n",
        "the other writer's registry is untouched"
    );
}

/// The new registry is renamed into place: no temp file is left behind.
#[test]
fn migrate_leaves_no_temp_file() {
    let t = Temp::new("temp");
    let v1 = t.0.join("v1.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    let out = porter_migrate(&home, &[v1.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let names: Vec<String> = std::fs::read_dir(&home)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("porter-tmp"))
        .collect();
    assert!(names.is_empty(), "{names:?}");
}

/// `PORTER_HOME` that cannot hold `registry.lock` (here a file): exit 1,
/// and the message names the lock file, not the registry (review S2).
/// migrate needs a usable `PORTER_HOME`, as every writer does.
#[test]
fn migrate_names_the_lock_when_porter_home_is_unusable() {
    let t = Temp::new("home-unusable");
    let v1 = t.0.join("v1.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    std::fs::write(&home, "a file, not a folder\n").unwrap();
    let out = porter_migrate(&home, &[v1.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("registry.lock"), "{stderr}");
    assert!(!stderr.contains("cannot write"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(&home).unwrap(),
        "a file, not a folder\n"
    );
}

/// A usable `PORTER_HOME` and a `PORTER_REGISTRY` whose folder cannot be
/// made: exit 1, "cannot write" with the registry path (review S2).
#[test]
fn migrate_names_the_registry_it_cannot_write() {
    let t = Temp::new("registry-unwritable");
    let v1 = t.0.join("v1.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    let blocker = t.0.join("blocker");
    std::fs::write(&blocker, "a file, not a folder\n").unwrap();
    let target = blocker.join("registry.yaml");
    let out = Command::new(env!("CARGO_BIN_EXE_porter"))
        .args(["migrate", v1.to_str().unwrap()])
        .env("PORTER_HOME", &home)
        .env("PORTER_REGISTRY", &target)
        .output()
        .expect("run porter");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!("cannot write {}", target.display())),
        "{stderr}"
    );
    assert!(!stderr.contains("registry.lock"), "{stderr}");
}

#[test]
fn migrate_exit_codes() {
    let t = Temp::new("codes");
    let home = t.0.join("home");
    // No v1 file: 2.
    let out = porter_migrate(&home, &[t.0.join("missing.yaml").to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!home.join("registry.yaml").exists());
    // An invalid v1 file: 1, with the line, nothing written.
    let bad = t.0.join("bad.yaml");
    std::fs::write(&bad, "version: 1\nprojects: [\n").unwrap();
    let out = porter_migrate(&home, &[bad.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("bad.yaml:"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!home.join("registry.yaml").exists());
    // Valid v1, refused by the v2 schema: 1, a normal message with the v1 line.
    let wide = t.0.join("wide.yaml");
    std::fs::write(
        &wide,
        "version: 1\nallocation:\n  block_size: 2000\n  first_block: 7600\nprojects: []\n",
    )
    .unwrap();
    let out = porter_migrate(&home, &[wide.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr.contains("wide.yaml:3"), "{stderr}");
    assert!(stderr.contains("v2 schema does not allow"), "{stderr}");
    assert!(
        !stderr.contains("report this"),
        "not an internal error: {stderr}"
    );
    assert!(!home.join("registry.yaml").exists());
    // No argument: a usage error, 1. There is no default v1 path.
    let out = porter_migrate(&home, &[]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn migrate_json_reports_what_it_wrote() {
    let t = Temp::new("json");
    let v1 = t.0.join("v1.yaml");
    std::fs::write(&v1, V1_FULL).unwrap();
    let home = t.0.join("home");
    let out = porter_migrate(&home, &["--json", v1.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(doc["projects"], 2);
    assert_eq!(doc["services"], 5);
    assert_eq!(doc["notes"], 2);
    assert_eq!(
        doc["target"],
        home.join("registry.yaml").display().to_string()
    );
}
