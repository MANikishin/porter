//! The registry writer (spec §5.6): typed edits that keep comments and
//! formatting, one lock, validation before writing, temp file then rename.
//!
//! Document tests edit `tests/fixtures/registry/commented.yaml` (made up) and
//! state the expected text as the original plus or minus exact lines, so every
//! assertion names the intended lines and nothing else.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use porter::paths::PorterPaths;
use porter::registry::doc::{EditError, RegistryDoc};
use porter::registry::model::{
    Activity, DockerTarget, Note, Project, Service, ServiceKey, ServiceKind,
};
use porter::registry::writer::{edit, edit_with, EditOptions, WriteError};

fn commented() -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/registry/commented.yaml"),
    )
    .unwrap()
    .replace("\r\n", "\n")
}

fn doc(text: &str) -> RegistryDoc {
    RegistryDoc::parse(text).unwrap_or_else(|e| panic!("{e:?}"))
}

fn process(port: u16, id: &str, cmd: &[&str], cwd: Option<&str>) -> Service {
    Service {
        port,
        id: id.into(),
        title: None,
        kind: ServiceKind::Process {
            cmd: cmd.iter().map(|s| s.to_string()).collect(),
            cwd: cwd.map(String::from),
        },
        env: BTreeMap::new(),
        health: None,
        outside_block: None,
    }
}

fn stand() -> Activity {
    Activity {
        id: "sample-stand".into(),
        title: "a stand on sample data".into(),
        opened: "2026-11-27".into(),
        released: None,
        services: vec![process(
            41005,
            "stand-web",
            &["npm", "run", "dev"],
            Some("."),
        )],
    }
}

/// `text` with `lines` inserted after the (unique) line `after`.
fn insert_after(text: &str, after: &str, lines: &str) -> String {
    assert_eq!(
        text.matches(&format!("{after}\n")).count(),
        1,
        "anchor not unique: {after}"
    );
    text.replacen(&format!("{after}\n"), &format!("{after}\n{lines}"), 1)
}

/// `text` without `lines` (a run of whole lines).
fn remove(text: &str, lines: &str) -> String {
    assert_eq!(text.matches(lines).count(), 1, "not unique:\n{lines}");
    text.replacen(lines, "", 1)
}

/// Lines only in `a` and lines only in `b`, by a longest common subsequence.
fn diff(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let mut l = vec![vec![0usize; y.len() + 1]; x.len() + 1];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            l[i][j] = if x[i] == y[j] {
                l[i + 1][j + 1] + 1
            } else {
                l[i + 1][j].max(l[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut only_a, mut only_b) = (0, 0, vec![], vec![]);
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            i += 1;
            j += 1;
        } else if l[i + 1][j] >= l[i][j + 1] {
            only_a.push(x[i].to_string());
            i += 1;
        } else {
            only_b.push(y[j].to_string());
            j += 1;
        }
    }
    only_a.extend(x[i..].iter().map(|s| s.to_string()));
    only_b.extend(y[j..].iter().map(|s| s.to_string()));
    (only_a, only_b)
}

const STAND_IN_ACTIVITIES: &str = "    activities:
      - id: sample-stand
        title: a stand on sample data
        opened: \"2026-11-27\"
        services:
          - { port: 41005, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: . }
";

const API_CMD: &str = "        cmd: [node, server.js]";
const DECK: &str =
    "          - { port: 41006, id: deck, kind: process, cmd: [npx, serve, slides] }";

// ── the acceptance test of spec §5.6 ─────────────────────────────────────────

#[test]
fn book_then_release_changes_only_intended_lines() {
    let original = commented();
    let mut d = doc(&original);

    // "book": a new activity in a project that has no `activities:` key yet.
    d.add_activity("demo-shop", stand()).unwrap();
    let booked = d.text();
    assert_eq!(
        booked,
        insert_after(&original, API_CMD, STAND_IN_ACTIVITIES)
    );
    assert_eq!(d.registry().unwrap().projects[0].activities[0], stand());

    // "release": the activity moves into the existing archive with `released`.
    d.archive_activity("demo-shop", "sample-stand", "2026-11-28")
        .unwrap();
    let released = d.text();
    let archived = "      - id: sample-stand
        title: a stand on sample data
        opened: \"2026-11-27\"
        released: \"2026-11-28\"
        services:
          - { port: 41005, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: . }
";
    assert_eq!(released, insert_after(&original, DECK, archived));

    // The same, stated as a line diff against the original.
    let (removed, added) = diff(&original, &released);
    assert!(removed.is_empty(), "{removed:?}");
    assert_eq!(
        added,
        archived.lines().map(String::from).collect::<Vec<_>>()
    );
    let reg = d.registry().unwrap();
    assert!(reg.projects[0].activities.is_empty());
    assert_eq!(
        reg.projects[0].archive[1].released.as_deref(),
        Some("2026-11-28")
    );
}

#[test]
fn book_then_release_keeps_crlf() {
    let original = commented().replace('\n', "\r\n");
    let mut d = doc(&original);
    d.add_activity("demo-shop", stand()).unwrap();
    d.archive_activity("demo-shop", "sample-stand", "2026-11-28")
        .unwrap();
    let text = d.text();
    assert!(
        !text.replace("\r\n", "").contains('\n'),
        "a bare LF slipped in"
    );
    let (removed, added) = diff(&original.replace("\r\n", "\n"), &text.replace("\r\n", "\n"));
    assert!(removed.is_empty());
    assert_eq!(added.len(), 6);
}

#[test]
fn added_node_may_be_canonical_rest_untouched() {
    let original = commented();
    let mut d = doc(&original);
    let mut svc = process(
        41012,
        "preview",
        &["hugo", "server", "--port", "41012"],
        None,
    );
    svc.title = Some("preview: drafts and future posts".into());
    d.add_service_to_activity("demo-blog", "draft-review", svc)
        .unwrap();
    let drafts = "          - { port: 41011, id: drafts, kind: process, cmd: [hugo, server, -D] }   # drafts on";
    let added = "          - { port: 41012, id: preview, title: \"preview: drafts and future posts\", kind: process, cmd: [hugo, server, --port, 41012] }\n";
    assert_eq!(d.text(), insert_after(&original, drafts, added));
}

// ── flow and block entries edited in place ───────────────────────────────────

#[test]
fn flow_entries_are_edited_in_place() {
    let original = commented();
    let mut d = doc(&original);
    d.update_service_fields(
        &ServiceKey::new("demo-shop", "web"),
        Some("Shop front"),
        Some(41002),
    )
    .unwrap();
    d.add_block("demo-shop", 41030).unwrap();
    let expected = original
        .replace(
            "      - { port: 41000, id: web, kind: process, cmd: [npm, run, dev] }",
            "      - { port: 41002, id: web, title: Shop front, kind: process, cmd: [npm, run, dev] }",
        )
        .replace("    blocks: [41000]   # one block is enough for now", "    blocks: [41000, 41030]   # one block is enough for now");
    assert_eq!(d.text(), expected);
}

#[test]
fn block_entries_are_edited_in_place() {
    let original = commented();
    let mut d = doc(&original);
    d.update_service_fields(
        &ServiceKey::new("demo-shop", "api"),
        Some("API server"),
        Some(41003),
    )
    .unwrap();
    let expected = insert_after(
        &original.replace("      - port: 41001\n", "      - port: 41003\n"),
        "        id: api",
        "        title: API server\n",
    );
    assert_eq!(d.text(), expected);
    // A second edit replaces the title in place.
    d.update_service_fields(&ServiceKey::new("demo-shop", "api"), Some("API"), None)
        .unwrap();
    assert_eq!(
        d.text(),
        expected.replace("title: API server", "title: API")
    );
}

#[test]
fn flow_project_gets_flow_additions() {
    let original = commented();
    let mut d = doc(&original);
    d.add_activity("demo-docs", stand()).unwrap();
    d.add_block("demo-docs", 41030).unwrap();
    let line = "  - { id: demo-docs, title: Demo docs, blocks: [41020, 41030], services: [], activities: [{ id: sample-stand, title: a stand on sample data, opened: \"2026-11-27\", services: [{ port: 41005, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: . }] }] }";
    let expected = original.replace(
        "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [] }",
        line,
    );
    assert_eq!(d.text(), expected);
}

// ── comments inside and around the touched node ──────────────────────────────

#[test]
fn deleting_a_service_takes_its_own_comment_and_nothing_else() {
    let original = commented();
    let mut d = doc(&original);
    d.delete_service(&ServiceKey::new("demo-shop", "api"))
        .unwrap();
    let gone = "      # The API needs the database first.
      - port: 41001
        id: api
        kind: process
        cmd: [node, server.js]
";
    assert_eq!(d.text(), remove(&original, gone));
}

#[test]
fn deleting_the_last_service_leaves_an_empty_list() {
    let original = commented();
    let mut d = doc(&original);
    d.delete_service(&ServiceKey::new("demo-blog", "web"))
        .unwrap();
    d.delete_service(&ServiceKey::new("demo-blog", "drafts"))
        .unwrap();
    let expected = original
        .replace("    services: [{ port: 41010, id: web, kind: process, cmd: [hugo, server] }]", "    services: []")
        .replace(
            "        services:\n          - { port: 41011, id: drafts, kind: process, cmd: [hugo, server, -D] }   # drafts on\n",
            "        services: []\n",
        );
    assert_eq!(d.text(), expected);
}

#[test]
fn releasing_the_last_activity_moves_it_with_its_comments() {
    let original = commented();
    let mut d = doc(&original);
    d.archive_activity("demo-blog", "draft-review", "2026-11-28")
        .unwrap();
    let gone = "    activities:

      # A stand someone opened by hand.
      - id: draft-review
        title: review of the drafts
        opened: \"2026-11-20\"
        services:
          - { port: 41011, id: drafts, kind: process, cmd: [hugo, server, -D] }   # drafts on
";
    let archive = "    archive:
      # A stand someone opened by hand.
      - id: draft-review
        title: review of the drafts
        opened: \"2026-11-20\"
        released: \"2026-11-28\"
        services:
          - { port: 41011, id: drafts, kind: process, cmd: [hugo, server, -D] }   # drafts on
";
    let expected = insert_after(
        &remove(&original, gone),
        "    services: [{ port: 41010, id: web, kind: process, cmd: [hugo, server] }]",
        archive,
    );
    assert_eq!(d.text(), expected);
    assert_eq!(
        d.registry().unwrap().projects[1].archive[0].id,
        "draft-review"
    );
}

// ── projects, and the end of the file ────────────────────────────────────────

fn new_project(id: &str, block: u16) -> Project {
    Project {
        id: id.into(),
        title: format!("Project {id}"),
        path: Some(format!("~/code/{id}")),
        blocks: vec![block],
        services: vec![process(block, "web", &["npm", "start"], None)],
        activities: vec![],
        archive: vec![],
        notes: vec![],
    }
}

const NEW_PROJECT: &str = "  - id: demo-api
    title: Project demo-api
    path: ~/code/demo-api
    blocks: [41030]
    services:
      - { port: 41030, id: web, kind: process, cmd: [npm, start] }
";

#[test]
fn add_project_appends_after_the_last_project_comments_stay() {
    let original = commented();
    let mut d = doc(&original);
    d.add_project(new_project("demo-api", 41030)).unwrap();
    let docs = "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [] }";
    assert_eq!(d.text(), insert_after(&original, docs, NEW_PROJECT));
}

/// A project with notes, as `porter migrate` adds them: a multi-line note and
/// one holding U+2028, which YAML would fold into a space if left unescaped.
fn project_with_notes() -> Project {
    Project {
        notes: vec![
            Note {
                date: "2026-09-20".into(),
                note: "blocks 41030 booked".into(),
            },
            Note {
                date: "2026-09-24".into(),
                note: "41031–41032 for a workshop;\nreleased after 2026-09-30\n".into(),
            },
            Note {
                date: "2026-10-01".into(),
                note: "a line\u{2028}separator: kept".into(),
            },
        ],
        ..new_project("demo-api", 41030)
    }
}

#[test]
fn add_project_with_notes_in_block_form() {
    let original = commented();
    let mut d = doc(&original);
    d.add_project(project_with_notes()).unwrap();
    let docs = "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [] }";
    let lines = format!(
        "{NEW_PROJECT}    notes:\n      - {{ date: \"2026-09-20\", note: blocks 41030 booked }}\n      - {{ date: \"2026-09-24\", note: \"41031–41032 for a workshop;\\nreleased after 2026-09-30\\n\" }}\n      - {{ date: \"2026-10-01\", note: \"a line\\u2028separator: kept\" }}\n"
    );
    assert_eq!(d.text(), insert_after(&original, docs, &lines));
    let read = d.registry().unwrap();
    assert_eq!(
        read.projects.last().unwrap().notes,
        project_with_notes().notes
    );
}

#[test]
fn add_project_with_notes_in_flow_form() {
    let base = "version: 2\nallocation: {block_size: 10, first_block: 41000}\nprojects: [{ id: a, title: A, blocks: [41000], services: [] }]\n";
    let mut d = doc(base);
    d.add_project(project_with_notes()).unwrap();
    let added = ", { id: demo-api, title: Project demo-api, path: ~/code/demo-api, blocks: [41030], services: [{ port: 41030, id: web, kind: process, cmd: [npm, start] }], notes: [{ date: \"2026-09-20\", note: blocks 41030 booked }, { date: \"2026-09-24\", note: \"41031–41032 for a workshop;\\nreleased after 2026-09-30\\n\" }, { date: \"2026-10-01\", note: \"a line\\u2028separator: kept\" }] }";
    let expected = base.replace("services: [] }]", &format!("services: [] }}{added}]"));
    assert_eq!(d.text(), expected);
    let read = d.registry().unwrap();
    assert_eq!(read.projects[1].notes, project_with_notes().notes);
}

#[test]
fn last_node_at_eof_with_and_without_trailing_newline() {
    let base = "version: 2\nallocation: {block_size: 10, first_block: 41000}\nprojects:\n  - { id: a, title: A, blocks: [41000], services: [] }";
    for text in [base.to_string(), format!("{base}\n")] {
        let mut d = doc(&text);
        d.add_project(new_project("demo-api", 41030)).unwrap();
        let expected = format!("{base}\n{}", NEW_PROJECT.trim_end_matches('\n'));
        let expected = if text.ends_with('\n') {
            format!("{expected}\n")
        } else {
            expected
        };
        assert_eq!(
            d.text(),
            expected,
            "trailing newline: {}",
            text.ends_with('\n')
        );
        d.delete_project("demo-api").unwrap();
        assert_eq!(d.text(), text);
    }
}

#[test]
fn delete_project_leaves_the_rest() {
    let original = commented();
    let mut d = doc(&original);
    d.delete_project("demo-docs").unwrap();
    assert_eq!(
        d.text(),
        remove(
            &original,
            "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [] }\n"
        )
    );
}

#[test]
fn docker_and_reserved_services_are_written_canonically() {
    let original = commented();
    let mut d = doc(&original);
    let mut db = process(41013, "db", &[], None);
    db.kind = ServiceKind::Docker(DockerTarget::Compose {
        file: "compose.yaml".into(),
        service: "db".into(),
    });
    db.env.insert("POSTGRES_DB".into(), "blog".into());
    let mut tunnel = process(41014, "tunnel", &[], None);
    tunnel.kind = ServiceKind::Reserved;
    tunnel.outside_block = None;
    d.add_service_to_activity("demo-blog", "draft-review", db)
        .unwrap();
    d.add_service_to_activity("demo-blog", "draft-review", tunnel)
        .unwrap();
    let text = d.text();
    assert!(text.contains("          - { port: 41013, id: db, kind: docker, compose: { file: compose.yaml, service: db }, env: { POSTGRES_DB: blog } }\n"), "{text}");
    assert!(
        text.contains("          - { port: 41014, id: tunnel, kind: reserved }\n"),
        "{text}"
    );
    let reg = d.registry().unwrap();
    assert_eq!(reg.projects[1].activities[0].services.len(), 3);
}

#[test]
fn awkward_strings_are_quoted() {
    let mut d = doc(&commented());
    let mut svc = process(
        41012,
        "odd",
        &["sh", "-c", "echo a, b # c", "yes", "2026-11-27", "41"],
        None,
    );
    svc.title = Some("quote \"me\": now".into());
    d.add_service_to_activity("demo-blog", "draft-review", svc.clone())
        .unwrap();
    let reg = d.registry().unwrap();
    assert_eq!(reg.projects[1].activities[0].services[1], svc);
}

#[test]
fn unknown_targets_are_edit_errors() {
    let mut d = doc(&commented());
    assert_eq!(
        d.add_activity("nope", stand()),
        Err(EditError::NoProject("nope".into()))
    );
    assert_eq!(
        d.archive_activity("demo-shop", "nope", "2026-11-28"),
        Err(EditError::NoActivity {
            project: "demo-shop".into(),
            activity: "nope".into()
        })
    );
    assert_eq!(
        d.delete_service(&ServiceKey::new("demo-shop", "nope")),
        Err(EditError::NoService("demo-shop/nope".into()))
    );
    assert_eq!(d.text(), commented());
}

// ── the writer: lock, validation, temp then rename ───────────────────────────

/// A private home with `commented.yaml` as its registry.
fn home(test: &str) -> PorterPaths {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("writer-{test}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let paths = paths_in(&dir);
    fs::write(&paths.registry, commented()).unwrap();
    paths
}

fn paths_in(dir: &Path) -> PorterPaths {
    let dir = dir.as_os_str().to_owned();
    PorterPaths::resolve(move |k| (k == "PORTER_HOME").then(|| dir.clone()), None).unwrap()
}

fn leftovers(paths: &PorterPaths) -> Vec<PathBuf> {
    fs::read_dir(&paths.home)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p != &paths.registry && p != &paths.lock)
        .collect()
}

#[test]
fn edit_writes_the_change() {
    let paths = home("edit");
    edit(&paths, |d| d.add_activity("demo-shop", stand())).unwrap();
    let text = fs::read_to_string(&paths.registry).unwrap();
    assert_eq!(
        text,
        insert_after(&commented(), API_CMD, STAND_IN_ACTIVITIES)
    );
    assert!(leftovers(&paths).is_empty(), "{:?}", leftovers(&paths));
}

#[test]
fn invalid_change_writes_nothing() {
    let paths = home("invalid");
    let before = fs::read(&paths.registry).unwrap();
    // Port 41000 already belongs to demo-shop/web.
    let clash = process(41000, "clash", &["npm", "start"], None);
    let err = edit(&paths, |d| {
        d.add_service_to_activity("demo-blog", "draft-review", clash.clone())
    })
    .unwrap_err();
    match err {
        WriteError::Invalid(report) => {
            let rules: Vec<_> = report.errors.iter().map(|f| f.rule).collect();
            assert!(rules.contains(&"port-duplicate"), "{rules:?}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(&paths.registry).unwrap(), before);
    assert!(leftovers(&paths).is_empty());
    // A schema error (an id the schema refuses) is refused the same way.
    let bad = process(41012, "Not An Id", &["npm"], None);
    assert!(matches!(
        edit(&paths, |d| d.add_service_to_activity(
            "demo-blog",
            "draft-review",
            bad.clone()
        )),
        Err(WriteError::Invalid(_))
    ));
    assert_eq!(fs::read(&paths.registry).unwrap(), before);
    // An edit error writes nothing either.
    assert!(matches!(
        edit(&paths, |d| d.add_activity("nope", stand())),
        Err(WriteError::Edit(EditError::NoProject(_)))
    ));
    assert_eq!(fs::read(&paths.registry).unwrap(), before);
}

#[test]
fn write_is_atomic_temp_then_rename() {
    let paths = home("atomic");
    let before = fs::read_to_string(&paths.registry).unwrap();
    let mut seen = Vec::new();
    let mut hook = |attempt: usize, temp: &Path| {
        // Just before the rename: the registry is untouched, the new text
        // sits complete in a temp file in the same folder.
        assert_eq!(fs::read_to_string(&paths.registry).unwrap(), before);
        assert_eq!(temp.parent(), paths.registry.parent());
        assert!(fs::read_to_string(temp).unwrap().contains("sample-stand"));
        seen.push((attempt, temp.to_path_buf()));
    };
    let options = EditOptions {
        before_rename: Some(&mut hook),
        ..EditOptions::default()
    };
    edit_with(&paths, options, |d| d.add_activity("demo-shop", stand())).unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].1.exists(), "temp file left behind");
    assert!(fs::read_to_string(&paths.registry)
        .unwrap()
        .contains("sample-stand"));
}

#[test]
fn writer_does_not_clobber_concurrent_hand_edit() {
    // Review focus 1: a hand edit lands between the writer's read and its rename.
    // Every call is a new edit: a comment line appended by hand.
    let hand = |path: &Path| {
        let mut text = fs::read_to_string(path).unwrap();
        text.push_str("# edited by hand\n");
        fs::write(path, text).unwrap();
    };

    // Once: the writer re-reads, re-applies its change, and keeps both.
    let paths = home("hand-once");
    let mut hook = |attempt: usize, _: &Path| {
        if attempt == 0 {
            hand(&paths.registry);
        }
    };
    let mut applied = 0;
    edit_with(
        &paths,
        EditOptions {
            before_rename: Some(&mut hook),
            ..EditOptions::default()
        },
        |d| {
            applied += 1;
            d.add_activity("demo-shop", stand())
        },
    )
    .unwrap();
    assert_eq!(applied, 2);
    let text = fs::read_to_string(&paths.registry).unwrap();
    assert!(
        text.ends_with(
            "# edited by hand
"
        ) && text.contains("sample-stand"),
        "{text}"
    );

    // Every time: after one retry the writer gives up and the hand edit stays.
    let paths = home("hand-always");
    let mut hook = |_: usize, _: &Path| hand(&paths.registry);
    let err = edit_with(
        &paths,
        EditOptions {
            before_rename: Some(&mut hook),
            ..EditOptions::default()
        },
        |d| d.add_activity("demo-shop", stand()),
    )
    .unwrap_err();
    assert!(matches!(err, WriteError::ChangedDuringWrite), "{err:?}");
    let text = fs::read_to_string(&paths.registry).unwrap();
    assert_eq!(
        text,
        format!(
            "{}# edited by hand
# edited by hand
",
            commented()
        )
    );
    assert!(leftovers(&paths).is_empty(), "{:?}", leftovers(&paths));
}

#[test]
fn missing_registry_is_an_io_error() {
    let paths = home("missing");
    fs::remove_file(&paths.registry).unwrap();
    match edit(&paths, |d| d.add_block("demo-shop", 41030)) {
        Err(WriteError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound),
        other => panic!("{other:?}"),
    }
}

// ── a second process ─────────────────────────────────────────────────────────

const HELPER_HOME: &str = "PORTER_WRITER_TEST_HOME";
const HELPER_HOLD_MS: &str = "PORTER_WRITER_TEST_HOLD_MS";

/// Run only as a child of the tests below: takes the lock through `edit`,
/// writes `locked` next to the registry, holds the lock, then adds a block.
#[test]
#[ignore = "helper process for the lock tests; does nothing when run directly"]
fn helper_hold_lock() {
    let (Some(home), Some(ms)) = (
        std::env::var_os(HELPER_HOME),
        std::env::var(HELPER_HOLD_MS).ok(),
    ) else {
        return;
    };
    let paths = paths_in(Path::new(&home));
    let marker = Path::new(&home).join("locked");
    edit(&paths, |d| {
        fs::write(&marker, "locked").unwrap();
        std::thread::sleep(Duration::from_millis(ms.parse().unwrap()));
        d.add_block("demo-docs", 41040)
    })
    .unwrap();
}

/// Starts the helper and waits until it holds the lock.
fn hold_lock_in_child(paths: &PorterPaths, ms: u64) -> Child {
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "helper_hold_lock",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER_HOME, OsString::from(&paths.home))
        .env(HELPER_HOLD_MS, ms.to_string())
        .spawn()
        .unwrap();
    let marker = paths.home.join("locked");
    let started = Instant::now();
    while !marker.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "helper never took the lock"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child
}

#[test]
fn second_writer_waits_for_lock() {
    let paths = home("second-writer");
    let mut child = hold_lock_in_child(&paths, 700);
    let started = Instant::now();
    edit(&paths, |d| d.add_block("demo-shop", 41030)).unwrap();
    let waited = started.elapsed();
    assert!(child.wait().unwrap().success());
    assert!(
        waited >= Duration::from_millis(300),
        "did not wait: {waited:?}"
    );
    // Both writes landed: neither overwrote the other.
    let text = fs::read_to_string(&paths.registry).unwrap();
    assert!(text.contains("blocks: [41000, 41030]"), "{text}");
    assert!(text.contains("blocks: [41020, 41040]"), "{text}");
}

/// Named for the platform where locking is least obvious (`LockFileEx`); it
/// runs on every CI runner.
#[test]
fn lock_works_on_windows() {
    let paths = home("lock-timeout");
    let mut child = hold_lock_in_child(&paths, 1500);
    let started = Instant::now();
    let err = edit_with(
        &paths,
        EditOptions {
            lock_timeout: Duration::from_millis(300),
            ..EditOptions::default()
        },
        |d| d.add_block("demo-shop", 41030),
    )
    .unwrap_err();
    assert!(matches!(err, WriteError::Locked), "{err:?}");
    assert!(started.elapsed() < Duration::from_millis(1200));
    assert!(child.wait().unwrap().success());
    // The lock is free again once the holder is gone.
    edit(&paths, |d| d.add_block("demo-shop", 41030)).unwrap();
    assert!(fs::read_to_string(&paths.registry)
        .unwrap()
        .contains("blocks: [41000, 41030]"));
}

#[test]
fn flow_activity_is_archived_canonically() {
    let mut d = doc(&commented());
    d.add_activity("demo-docs", stand()).unwrap();
    d.archive_activity("demo-docs", "sample-stand", "2026-11-28")
        .unwrap();
    let line = "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [], activities: [], archive: [{ id: sample-stand, title: a stand on sample data, opened: \"2026-11-27\", released: \"2026-11-28\", services: [{ port: 41005, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: . }] }] }";
    assert_eq!(
        d.text(),
        commented().replace(
            "  - { id: demo-docs, title: Demo docs, blocks: [41020], services: [] }",
            line
        )
    );
}

#[test]
fn services_of_activities_are_edited_and_deleted_in_place() {
    let original = commented();
    let mut d = doc(&original);
    d.update_service_fields(&ServiceKey::new("demo-blog", "drafts"), None, Some(41015))
        .unwrap();
    assert_eq!(
        d.text(),
        original.replace("{ port: 41011, id: drafts", "{ port: 41015, id: drafts")
    );
}

// ── review round 1 (2026-11-27): comments, line ends, quoting ────────────────

const HEAD: &str = "version: 2\nallocation:\n  block_size: 10\n  first_block: 41000\nprojects:\n";

#[test]
fn emptied_list_keeps_the_key_comment() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services:   # permanent ones\n      - {{ port: 41000, id: web, kind: reserved }}\n");
    let mut d = doc(&text);
    d.delete_service(&ServiceKey::new("a", "web")).unwrap();
    assert_eq!(
        d.text(),
        format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: []   # permanent ones\n")
    );
}

#[test]
fn empty_list_with_a_comment_becomes_a_block_list_after_it() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    activities: []   # none yet\n");
    let mut d = doc(&text);
    d.add_activity("a", stand()).unwrap();
    assert_eq!(
        d.text(),
        format!(
            "{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n{}",
            STAND_IN_ACTIVITIES.replacen("    activities:\n", "    activities:   # none yet\n", 1)
        )
    );
}

#[test]
fn multi_line_flow_list_loses_whole_lines() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: [\n      {{ port: 41000, id: web, kind: reserved }},  # web\n      {{ port: 41001, id: api, kind: reserved }}   # api\n    ]\n");
    let mut d = doc(&text);
    d.delete_service(&ServiceKey::new("a", "web")).unwrap();
    assert_eq!(
        d.text(),
        text.replace(
            "      { port: 41000, id: web, kind: reserved },  # web\n",
            ""
        )
    );
}

#[test]
fn deleting_an_item_leaves_the_previous_items_trailing_comment() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: web\n        kind: reserved\n        # note that belongs to web\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    let mut d = doc(&text);
    d.delete_service(&ServiceKey::new("a", "api")).unwrap();
    assert_eq!(
        d.text(),
        text.replace("      - { port: 41001, id: api, kind: reserved }\n", "")
    );
}

#[test]
fn mixed_line_ends_are_patched_without_normalising() {
    // One CRLF line in an LF file: CRLF mode would rewrite every line.
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n")
        .replacen("version: 2\n", "version: 2\r\n", 1);
    let mut d = doc(&text);
    d.add_block("a", 41010).unwrap();
    assert_eq!(
        d.text(),
        text.replace("blocks: [41000]", "blocks: [41000, 41010]")
    );
}

#[test]
fn values_other_yaml_readers_misread_are_quoted() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000]\n    services: [{{ port: 41000, id: web, kind: reserved }}]\n");
    for (title, written) in [
        ("yes", "\"yes\""),
        ("Off", "\"Off\""),
        ("1:20", "\"1:20\""),
        ("bom\u{feff}x", "\"bom\\ufeffx\""),
    ] {
        let mut d = doc(&text);
        d.update_service_fields(&ServiceKey::new("a", "web"), Some(title), None)
            .unwrap();
        assert!(
            d.text().contains(&format!("title: {written}")),
            "{title:?}: {}",
            d.text()
        );
        assert_eq!(
            d.registry().unwrap().projects[0].services[0]
                .title
                .as_deref(),
            Some(title)
        );
    }
    let mut d = doc(&text);
    assert_eq!(
        d.update_service_fields(&ServiceKey::new("a", "web"), Some(""), None),
        Err(EditError::EmptyValue("title"))
    );
    assert_eq!(d.text(), text);
}

// ── review round 1: symlinks, file mode, stale temp files ────────────────────

#[cfg(unix)]
#[test]
fn symlinked_registry_stays_a_symlink() {
    let paths = home("symlink");
    let real = paths.home.join("real registry.yaml");
    fs::rename(&paths.registry, &real).unwrap();
    std::os::unix::fs::symlink(&real, &paths.registry).unwrap();
    edit(&paths, |d| d.add_activity("demo-shop", stand())).unwrap();
    assert!(fs::symlink_metadata(&paths.registry)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains("sample-stand"));
}

#[cfg(windows)]
#[test]
fn symlinked_registry_stays_a_symlink() {
    let paths = home("symlink");
    let real = paths.home.join("real registry.yaml");
    fs::rename(&paths.registry, &real).unwrap();
    if std::os::windows::fs::symlink_file(&real, &paths.registry).is_err() {
        eprintln!("skipped: this Windows account may not create symbolic links (needs Developer Mode or admin)");
        return;
    }
    edit(&paths, |d| d.add_activity("demo-shop", stand())).unwrap();
    assert!(fs::symlink_metadata(&paths.registry)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains("sample-stand"));
}

#[cfg(unix)]
#[test]
fn file_mode_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let paths = home("mode");
    fs::set_permissions(&paths.registry, fs::Permissions::from_mode(0o600)).unwrap();
    edit(&paths, |d| d.add_activity("demo-shop", stand())).unwrap();
    assert_eq!(
        fs::metadata(&paths.registry).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn read_only_registry_is_refused() {
    let paths = home("read-only");
    let mut perms = fs::metadata(&paths.registry).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&paths.registry, perms.clone()).unwrap();
    let before = fs::read(&paths.registry).unwrap();
    let err = edit(&paths, |d| d.add_activity("demo-shop", stand())).unwrap_err();
    match &err {
        WriteError::Io(e) => assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(err.to_string().contains("read-only"), "{err}");
    assert_eq!(fs::read(&paths.registry).unwrap(), before);
    assert!(leftovers(&paths).is_empty(), "{:?}", leftovers(&paths));
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&paths.registry, perms).unwrap();
}

#[test]
fn stale_temp_files_are_removed() {
    let paths = home("stale-temp");
    let stale = paths.home.join(".registry.yaml.porter-tmp-1");
    let fresh = paths.home.join(".registry.yaml.porter-tmp-2");
    fs::write(&stale, "left by a crash").unwrap();
    fs::write(&fresh, "another writer's, just now").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(2 * 3600);
    fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();
    edit(&paths, |d| d.add_block("demo-shop", 41030)).unwrap();
    assert!(!stale.exists(), "a temp file older than an hour stays");
    assert!(fresh.exists(), "a recent temp file was removed");
}

#[test]
fn a_trailing_comma_in_a_flow_list_stays() {
    let text = format!("{HEAD}  - id: a\n    title: A\n    blocks: [41000,]\n    services: [ {{ port: 41000, id: web, kind: reserved }}, ]\n");
    let mut d = doc(&text);
    d.add_block("a", 41010).unwrap();
    assert_eq!(
        d.text(),
        text.replace("blocks: [41000,]", "blocks: [41000, 41010,]")
    );
    d.delete_service(&ServiceKey::new("a", "web")).unwrap();
    assert_eq!(
        d.text(),
        text.replace("blocks: [41000,]", "blocks: [41000, 41010,]")
            .replace(
                "services: [ { port: 41000, id: web, kind: reserved }, ]",
                "services: [ ]"
            )
    );
}

#[test]
fn editing_a_value_an_alias_refers_to_is_refused_clearly() {
    // The service's title is anchored and the project's title refers to it:
    // changing one would change both.
    let text = format!("{HEAD}  - id: a\n    title: *t\n    blocks: [41000]\n    services:\n      - {{ port: 41000, id: web, title: &t Web, kind: reserved }}\n");
    let text = text.replacen("  - id: a\n    title: *t\n    blocks: [41000]\n    services:\n      - { port: 41000, id: web, title: &t Web, kind: reserved }\n", "  - id: a\n    blocks: [41000]\n    services:\n      - { port: 41000, id: web, title: &t Web, kind: reserved }\n    title: *t\n", 1);
    let mut d = doc(&text);
    let err = d
        .update_service_fields(&ServiceKey::new("a", "web"), Some("New"), None)
        .unwrap_err();
    assert!(matches!(err, EditError::Unsupported(_)), "{err:?}");
    assert!(!err.to_string().contains("please report"), "{err}");
    assert_eq!(d.text(), text);
}

#[test]
fn a_missing_registry_leaves_no_lock_file() {
    let paths = home("missing-no-lock");
    fs::remove_file(&paths.registry).unwrap();
    let _ = fs::remove_file(&paths.lock);
    assert!(matches!(
        edit(&paths, |d| d.add_block("demo-shop", 41030)),
        Err(WriteError::Io(_))
    ));
    assert!(
        !paths.lock.exists(),
        "registry.lock created for a registry that does not exist"
    );
}

#[test]
fn create_never_overwrites_and_leaves_no_temp() {
    let paths = home("create");
    let before = fs::read(&paths.registry).unwrap();
    assert!(!porter::registry::writer::create(&paths, "version: 2\n").unwrap());
    assert_eq!(fs::read(&paths.registry).unwrap(), before);
    fs::remove_file(&paths.registry).unwrap();
    assert!(porter::registry::writer::create(&paths, &commented()).unwrap());
    assert_eq!(fs::read_to_string(&paths.registry).unwrap(), commented());
    assert!(leftovers(&paths).is_empty(), "{:?}", leftovers(&paths));
}

/// A file made without the lock after the last existence check (by hand,
/// by an editor, under another `PORTER_HOME`) is not replaced: the publish
/// itself refuses an existing target (POR-30 review S1).
#[test]
fn create_never_replaces_a_file_made_after_the_check() {
    use porter::registry::writer::{create_with, CreateOptions};

    let paths = home("create-race");
    fs::remove_file(&paths.registry).unwrap();
    let registry = paths.registry.clone();
    let mut hook = |_: &Path| fs::write(&registry, "# made by hand\n").unwrap();
    let created = create_with(
        &paths,
        CreateOptions {
            before_publish: Some(&mut hook),
        },
        &commented(),
    )
    .unwrap();
    assert!(!created, "create reported that it made the registry");
    assert_eq!(
        fs::read_to_string(&paths.registry).unwrap(),
        "# made by hand\n",
        "the hand-made file was replaced"
    );
    assert!(leftovers(&paths).is_empty(), "{:?}", leftovers(&paths));
}

/// A `PORTER_HOME` that cannot hold `registry.lock` is reported as the lock
/// file, not as the registry (POR-30 review S2).
#[test]
fn an_unusable_lock_folder_names_the_lock_file() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("writer-lock-home-is-a-file");
    let _ = fs::remove_dir_all(&dir);
    fs::write(&dir, "a file, not a folder\n").unwrap();
    let paths = paths_in(&dir);
    let err = porter::registry::writer::create(&paths, &commented()).unwrap_err();
    let _ = fs::remove_file(&dir);
    match &err {
        WriteError::Lock { path, .. } => assert_eq!(path, &paths.lock),
        other => panic!("{other:?}"),
    }
    assert!(err.to_string().contains("registry.lock"), "{err}");
}
