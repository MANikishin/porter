//! The registry commands end to end through the `porter` binary: `book`,
//! `add`, `release`, `history`, `adopt` (and the error paths shared with
//! `check` and `list`). Each test gets a made-up home folder; live listeners
//! use the test ports 7722-7725 only.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde_json::Value;

const HINT: &str = "no registry — run `porter adopt <path>` or `porter migrate <v1-file>`";

/// Booking probes real ports, so the fixture books only the test ports
/// 7722-7725: 7720 (the author's daemon) and 7721 (the panel's dev server)
/// are held by the fixture's own services.
const REGISTRY: &str = "version: 2
allocation:
  block_size: 10
  first_block: 7600
projects:
  - id: shop
    title: Shop
    blocks: [7720]
    services:
      - { port: 7720, id: web, kind: process, cmd: [npm, run, dev] }
      - { port: 7721, id: api, kind: reserved }
";

/// Tests binding or probing live ports run one at a time in this binary.
static LIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn home(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-registry-{test}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn with_registry(test: &str) -> PathBuf {
    let dir = home(test);
    std::fs::write(dir.join("registry.yaml"), REGISTRY).unwrap();
    dir
}

fn porter(home: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_porter"))
        .env("PORTER_HOME", home)
        .env_remove("PORTER_REGISTRY")
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn json(home: &Path, args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let (code, out, err) = porter(home, &all);
    assert_eq!(code, Some(0), "{args:?}: {err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}\n{out}"))
}

fn registry(home: &Path) -> String {
    std::fs::read_to_string(home.join("registry.yaml")).unwrap()
}

#[test]
fn cli_without_registry_exits_2_with_hint() {
    let home = home("no-registry");
    for args in [
        vec!["list"],
        vec!["check"],
        vec!["book", "shop", "stand", "--ports", "1"],
        vec![
            "add", "shop", "stand", "web", "--port", "7722", "--", "npm", "start",
        ],
        vec!["release", "shop", "stand"],
        vec!["history", "7722"],
    ] {
        let (code, _, err) = porter(&home, &args);
        assert_eq!(code, Some(2), "{args:?}");
        assert!(err.contains(HINT), "{args:?}: {err}");
    }
    assert!(
        !home.join("registry.yaml").exists(),
        "nothing but adopt creates the registry"
    );
}

#[test]
fn book_add_release_history_cycle() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("cycle");
    let (code, out, err) = porter(
        &home,
        &[
            "book", "shop", "stand", "--ports", "2", "--title", "a stand",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("7722, 7723"), "{out}");
    let (code, out, err) = porter(
        &home,
        &[
            "add",
            "shop",
            "stand",
            "stand-web",
            "--port",
            "7722",
            "--cwd",
            "./web",
            "--env",
            "LOG=debug",
            "--",
            "npm",
            "run",
            "dev",
            "--port",
            "7722",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("shop/stand-web"), "{out}");
    let text = registry(&home);
    assert!(text.contains("{ port: 7722, id: stand-web, kind: process, cmd: [npm, run, dev, --port, 7722], cwd: ./web, env: { LOG: debug } }"), "{text}");
    let (code, out, err) = porter(&home, &["release", "shop", "stand"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("archive"), "{out}");
    let (code, out, _) = porter(&home, &["history", "7722"]);
    assert_eq!(code, Some(0));
    assert!(
        out.contains("stand") && out.contains("npm run dev --port 7722"),
        "{out}"
    );
    let (code, _, _) = porter(&home, &["check"]);
    assert_eq!(code, Some(0), "the registry stays valid");
}

#[test]
fn json_output_for_every_data_command() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("json");
    let v = json(&home, &["book", "shop", "stand", "--ports", "2"]);
    assert_eq!(v["project"], "shop");
    assert_eq!(v["activity"], "stand");
    assert_eq!(v["ports"], serde_json::json!([7722, 7723]));
    assert_eq!(v["blocks_added"], serde_json::json!([]));
    assert!(v["opened"].as_str().unwrap().len() == 10);

    let v = json(
        &home,
        &[
            "add",
            "shop",
            "stand",
            "db",
            "--port",
            "7723",
            "--container",
            "shop-db",
        ],
    );
    assert_eq!(v["service"]["key"], "shop/db");
    assert_eq!(v["service"]["container"], "shop-db");
    assert_eq!(v["activity"], "stand");

    let v = json(&home, &["list"]);
    assert_eq!(
        v["projects"][0]["activities"][0]["services"][1]["key"],
        "shop/db"
    );
    let v = json(&home, &["check"]);
    assert_eq!(v["valid"], true);

    let v = json(&home, &["release", "shop", "stand"]);
    assert_eq!(v["ports"], serde_json::json!([7722, 7723]));
    assert_eq!(v["released"].as_str().unwrap().len(), 10);

    for args in [
        vec!["history", "7723"],
        vec!["history", "--project", "shop"],
        vec!["history", "--since", "2000-01-01"],
    ] {
        let v = json(&home, &args);
        let hit = &v["hits"][0];
        assert_eq!(hit["project"], "shop", "{args:?}");
        assert_eq!(hit["kind"], "archived");
        assert_eq!(hit["activity"]["id"], "stand");
        assert_eq!(hit["activity"]["services"][1]["container"], "shop-db");
    }

    let folder = home.join("Quiet Project");
    std::fs::create_dir_all(&folder).unwrap();
    let v = json(&home, &["adopt", folder.to_str().unwrap()]);
    assert_eq!(v["project"]["id"], "quiet-project");
    assert_eq!(v["project"]["blocks"], serde_json::json!([7600]));
    assert_eq!(v["created_registry"], false);
    assert!(v["warnings"].is_array());
}

#[test]
fn command_errors_exit_1_and_write_nothing() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("errors");
    let before = registry(&home);
    for (args, needle) in [
        (
            vec!["book", "nope", "stand", "--ports", "1"],
            "no project \"nope\"",
        ),
        (vec!["book", "shop", "stand", "--ports", "0"], "at least 1"),
        (
            vec!["release", "shop", "stand"],
            "no open activity \"stand\"",
        ),
        (
            vec!["add", "shop", "stand", "web", "--port", "7722", "--", "npm"],
            "no open activity \"stand\"",
        ),
        (
            vec!["add", "shop", "stand", "web", "--port", "7722"],
            "--container",
        ),
        (vec!["history"], "usage"),
        (vec!["book", "shop", "stand"], "--ports"),
    ] {
        let (code, _, err) = porter(&home, &args);
        assert_eq!(code, Some(1), "{args:?}: {err}");
        assert!(err.contains(needle), "{args:?}: {err}");
    }
    // A change the rules refuse: the service id `web` is taken in shop.
    porter(&home, &["book", "shop", "stand", "--ports", "1"]);
    let booked = registry(&home);
    let (code, _, err) = porter(
        &home,
        &[
            "add", "shop", "stand", "web", "--port", "7722", "--", "npm", "start",
        ],
    );
    assert_eq!(code, Some(1));
    assert!(err.contains("service-id-duplicate"), "{err}");
    assert_eq!(registry(&home), booked);
    let _ = before;
}

#[test]
fn release_refuses_a_listening_port() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = home("release-listening");
    std::fs::write(
        home.join("registry.yaml"),
        "version: 2\nallocation:\n  block_size: 10\n  first_block: 7600\nprojects:\n  - id: shop\n    title: Shop\n    blocks: [7720]\n    services:\n      - { port: 7720, id: web, kind: reserved }\n      - { port: 7721, id: api, kind: reserved }\n    activities:\n      - { id: stand, title: s, opened: \"2026-11-27\", services: [{ port: 7723, id: port-7723, kind: reserved }] }\n",
    )
    .unwrap();
    let listener = std::net::TcpListener::bind(("::1", 7723)).unwrap();
    let (code, _, err) = porter(&home, &["release", "shop", "stand"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("7723") && err.contains("stop"), "{err}");
    drop(listener);
    let (code, _, err) = porter(&home, &["release", "shop", "stand"]);
    assert_eq!(code, Some(0), "{err}");
}

// ── adopt, live: a process listening from inside the folder ──────────────────

const HELPER_PORT: &str = "PORTER_CLI_TEST_LISTEN";

/// Run only as a child of `adopt_finds_what_listens_in_the_folder`: listens on
/// the given port until killed. Its working directory is the project folder.
#[test]
#[ignore = "helper process for the adopt test; does nothing when run directly"]
fn helper_listen() {
    let Some(port) = std::env::var(HELPER_PORT).ok() else {
        return;
    };
    let listener =
        std::net::TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
    std::fs::write("listening", "yes").unwrap();
    std::thread::sleep(Duration::from_secs(60));
    drop(listener);
}

/// `extra` goes after libtest's `--`, where it reads as more test-name
/// filters: with `--exact` only `helper_listen` still runs, and the words
/// stay in the helper's command line, where adopt reads them.
fn listen_in_with(folder: &Path, port: u16, extra: &[&str]) -> Child {
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "helper_listen",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
            "--",
        ])
        .args(extra)
        .env(HELPER_PORT, port.to_string())
        .current_dir(folder)
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !folder.join("listening").exists() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "helper did not start"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    child
}

#[test]
fn adopt_finds_what_listens_in_the_folder_and_creates_the_registry() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = home("adopt-live");
    let folder = home.join("demo api");
    std::fs::create_dir_all(&folder).unwrap();
    let mut child = listen_in_with(&folder, 7725, &["--token", "abc", "postgres://u:p@h/db"]);
    let result = std::panic::catch_unwind(|| {
        let v = json(&home, &["adopt", folder.to_str().unwrap()]);
        assert_eq!(v["created_registry"], true);
        let p = &v["project"];
        assert_eq!(p["id"], "demo-api");
        assert_eq!(p["blocks"], serde_json::json!([7720]));
        assert_eq!(p["services"][0]["port"], 7725);
        assert_eq!(p["services"][0]["kind"], "reserved");
        // 7725 is inside the default avoid block (Porter itself): a warning.
        let warnings: Vec<&str> = v["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["rule"].as_str().unwrap())
            .collect();
        assert!(warnings.contains(&"port-in-avoid"), "{warnings:?}");
        let text = registry(&home);
        assert!(text.contains("first_block: 7600"), "{text}");
        // The observed command, as a hint for `porter service` (POR-47).
        let listening = &v["listening"][0];
        assert_eq!(listening["port"], 7725);
        let cmd: Vec<&str> = listening["cmd"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_str().unwrap())
            .collect();
        assert!(cmd.contains(&"helper_listen"), "{cmd:?}");
        // Secrets are masked before they are printed (POR-47 review).
        let line = cmd.join(" ");
        assert!(line.contains("--token *** postgres://***@h/db"), "{line}");
        assert!(!line.contains("abc") && !line.contains("u:p"), "{line}");
        assert!(!text.contains("helper_listen"), "never written: {text}");
        // Adopting the same folder again is refused.
        let (code, _, err) = porter(&home, &["adopt", folder.to_str().unwrap()]);
        assert_eq!(code, Some(1));
        assert!(err.contains("already"), "{err}");
    });
    let _ = child.kill();
    let _ = child.wait();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

// ── review round 1 (2026-11-27) ──────────────────────────────────────────────

#[test]
fn add_shows_rule_warnings() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("add-warnings");
    porter(&home, &["book", "shop", "stand", "--ports", "2"]);
    let (code, out, err) = porter(
        &home,
        &[
            "add",
            "shop",
            "stand",
            "w",
            "--port",
            "7722",
            "--env",
            "API_TOKEN=abc",
            "--",
            "npm",
            "start",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("warning  env-secret"), "{out}");
    // `--json` before `--`: after it, every word belongs to the command.
    let (code, out, err) = porter(
        &home,
        &[
            "add",
            "shop",
            "stand",
            "w2",
            "--port",
            "7723",
            "--env",
            "DB_PASSWORD=x",
            "--json",
            "--",
            "npm",
            "start",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    let rules: Vec<&str> = v["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["rule"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"env-secret"), "{v}");
}

#[test]
fn adopt_refuses_a_folder_registered_under_another_spelling() {
    let home = with_registry("adopt-spelling");
    let folder = home.join("abs");
    std::fs::create_dir_all(&folder).unwrap();
    // The registry names the folder by its absolute path; adopt gets it
    // through `..` and `.` steps.
    let canonical = std::fs::canonicalize(&folder).unwrap();
    let written = canonical.display().to_string().replace('\\', "/");
    let written = written.strip_prefix("//?/").unwrap_or(&written).to_string();
    let text = registry(&home).replace(
        "    blocks: [7720]",
        &format!("    path: \"{written}\"\n    blocks: [7720]"),
    );
    std::fs::write(home.join("registry.yaml"), &text).unwrap();
    let other_spelling = folder.join("..").join("abs").join(".");
    let (code, _, err) = porter(&home, &["adopt", other_spelling.to_str().unwrap()]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("already registered as project shop"), "{err}");
    assert_eq!(registry(&home), text);
}

#[test]
fn a_failed_adopt_creates_no_registry() {
    let home = home("adopt-fails");
    let folder = home.join("x");
    std::fs::create_dir_all(&folder).unwrap();
    let (code, _, err) = porter(
        &home,
        &["adopt", folder.to_str().unwrap(), "--id", "Not An Id"],
    );
    assert_eq!(code, Some(1));
    assert!(err.contains("not a usable project id"), "{err}");
    assert!(
        !home.join("registry.yaml").exists(),
        "a refused adopt created the registry"
    );
    let (code, _, _) = porter(&home, &["adopt", home.join("missing").to_str().unwrap()]);
    assert_eq!(code, Some(1));
    assert!(!home.join("registry.yaml").exists());
}

// ── porter service (POR-47) ──────────────────────────────────────────────────

#[test]
fn service_describes_a_reserved_service_and_start_hint() {
    let home = with_registry("service-describe");
    let (code, out, err) = porter(
        &home,
        &[
            "service", "shop/api", "--cwd", "./api", "--", "npm", "run", "api",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "shop/api on port 7721 now starts with npm run api (in ./api)\nstart it: porter start shop/api\n"
    );
    let text = registry(&home);
    assert!(
        text.contains("{ port: 7721, id: api, kind: process, cmd: [npm, run, api], cwd: ./api }"),
        "{text}"
    );
    // Described now: a second call needs --replace.
    let (code, _, err) = porter(&home, &["service", "shop/api", "--", "pnpm", "api"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "shop/api already starts with npm run api (in ./api); add --replace to write over it\n"
    );
    assert_eq!(registry(&home), text, "nothing written");
    // `--json` before `--`: after it, it would be the command's.
    let (code, out, err) = porter(
        &home,
        &[
            "service",
            "shop/api",
            "--replace",
            "--json",
            "--",
            "pnpm",
            "api",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["outcome"], "replaced");
    assert_eq!(v["service"]["cmd"], serde_json::json!(["pnpm", "api"]));
    assert_eq!(v["service"]["cwd"], Value::Null);
}

#[test]
fn service_adds_a_new_project_service() {
    let home = with_registry("service-new");
    let (code, _, err) = porter(&home, &["service", "shop/db", "--container", "shop-db"]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("shop/db is not in the registry: give --port N"),
        "{err}"
    );
    let v = json(
        &home,
        &[
            "service",
            "shop/db",
            "--port",
            "7722",
            "--container",
            "shop-db",
        ],
    );
    assert_eq!(v["outcome"], "created");
    assert_eq!(v["service"]["key"], "shop/db");
    assert_eq!(v["service"]["container"], "shop-db");
    // A port outside the project's blocks breaks a rule: nothing written.
    let before = registry(&home);
    let (code, _, err) = porter(
        &home,
        &["service", "shop/x", "--port", "7735", "--", "npm", "start"],
    );
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(registry(&home), before);
}

#[test]
fn service_renames_a_reserved_service_once() {
    let home = with_registry("service-rename");
    // A log under the id: the daemon has started it, so no rename.
    std::fs::create_dir_all(home.join("logs/shop")).unwrap();
    std::fs::write(home.join("logs/shop/api.log"), "").unwrap();
    let before = registry(&home);
    let (code, _, err) = porter(
        &home,
        &[
            "service", "shop/api", "--id", "backend", "--", "npm", "run", "api",
        ],
    );
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("--id renames only a service Porter has never started: shop/api has a log"),
        "{err}"
    );
    assert_eq!(registry(&home), before);
    std::fs::remove_file(home.join("logs/shop/api.log")).unwrap();
    let (code, out, err) = porter(
        &home,
        &[
            "service", "shop/api", "--id", "backend", "--", "npm", "run", "api",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.starts_with("renamed shop/api to shop/backend\n"),
        "{out}"
    );
    assert!(
        out.ends_with("start it: porter start shop/backend\n"),
        "{out}"
    );
    assert!(registry(&home).contains("id: backend"));
    // Described now: no more renames.
    let (code, _, err) = porter(
        &home,
        &[
            "service",
            "shop/backend",
            "--replace",
            "--id",
            "api",
            "--",
            "x",
        ],
    );
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("--id renames only a reserved service"),
        "{err}"
    );
}

#[test]
fn service_refuses_an_activity_service_and_a_moved_port() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("service-refusals");
    porter(&home, &["book", "shop", "stand", "--ports", "1"]);
    let list = json(&home, &["list", "shop"]);
    let port = list["projects"][0]["activities"][0]["services"][0]["port"]
        .as_u64()
        .unwrap();
    let key = format!("shop/port-{port}");
    let (code, _, err) = porter(&home, &["service", &key, "--", "x"]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with(&format!(
            "{key} is a service of the activity stand: describe it with porter add shop stand"
        )),
        "{err}"
    );
    let (code, _, err) = porter(&home, &["service", "shop/api", "--port", "7722", "--", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.starts_with("shop/api is on port 7721"), "{err}");
    let (code, _, err) = porter(&home, &["add", "shop/api", "--port", "7721", "--", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("use porter service shop/api"), "{err}");
}

#[test]
fn service_without_a_registry_exits_2() {
    let home = home("service-no-registry");
    let (code, _, err) = porter(&home, &["service", "shop/api", "--", "x"]);
    assert_eq!(code, Some(2));
    assert!(err.contains(HINT), "{err}");
}

#[test]
fn service_names_the_real_holder_of_a_port_and_refuses_old_logs() {
    let _live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let home = with_registry("service-holder");
    porter(&home, &["book", "shop", "stand", "--ports", "1"]);
    let list = json(&home, &["list", "shop"]);
    let port = list["projects"][0]["activities"][0]["services"][0]["port"]
        .as_u64()
        .unwrap()
        .to_string();
    let before = registry(&home);
    let (code, _, err) = porter(&home, &["service", "shop/x", "--port", &port, "--", "x"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        format!("port {port} is already booked by shop/port-{port} (activity stand); pick a free port of the project's blocks\n")
    );
    // An id with a log from an earlier service: refused by add and service.
    std::fs::create_dir_all(home.join("logs/shop")).unwrap();
    std::fs::write(home.join("logs/shop/old.log"), "").unwrap();
    let (code, _, err) = porter(
        &home,
        &["add", "shop", "stand", "old", "--port", &port, "--", "x"],
    );
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("shop/old has a log from an earlier service with this id"),
        "{err}"
    );
    let (code, _, err) = porter(&home, &["service", "shop/old", "--port", "7729", "--", "x"]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("shop/old has a log from an earlier service with this id"),
        "{err}"
    );
    assert_eq!(registry(&home), before, "nothing written");
}

#[test]
fn service_and_add_take_outside_block() {
    let home = with_registry("service-outside");
    let (code, _, err) = porter(&home, &["service", "shop/far", "--port", "7735", "--", "x"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("--outside-block REASON"), "{err}");
    let (code, _, err) = porter(
        &home,
        &[
            "service",
            "shop/far",
            "--port",
            "7735",
            "--outside-block",
            "a legacy tool",
            "--",
            "x",
        ],
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(
        registry(&home).contains("outside_block: a legacy tool"),
        "{}",
        registry(&home)
    );
    // `--replace` keeps the reason unless a new one is given.
    let (code, _, err) = porter(&home, &["service", "shop/far", "--replace", "--", "y"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(registry(&home).contains("outside_block: a legacy tool"));
}
