//! Adversarial cases for the registry writer, from the independent review
//! of T3 (2026-11-27): hand-kept layouts, comments, scalars, anchors, flow
//! and indentless lists. Each case applies one typed edit to the text and the
//! same change to the model, then requires: no panic, the edit succeeds (or is
//! one of the expected refusals), the output parses, the re-parsed model
//! equals the intended one, and CRLF and BOM are kept. Every failure is
//! collected, so one run shows them all.

use std::collections::BTreeMap;

use porter::registry::doc::{EditError, RegistryDoc};
use porter::registry::model::*;
use porter::registry::parse::parse_all;

#[derive(Default)]
struct Failures {
    cases: usize,
    failed: Vec<String>,
}

impl Failures {
    fn run(&mut self, name: &str, yaml: &str, (op, model_op): (Op, ModelOp)) {
        self.cases += 1;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            check_case(yaml, &op, &model_op)
        }));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(why)) => self.failed.push(format!("{name}: {why}")),
            Err(_) => self.failed.push(format!("{name}: PANIC")),
        }
    }
    fn assert(&self) {
        assert!(
            self.failed.is_empty(),
            "{} of {} cases failed:\n{}",
            self.failed.len(),
            self.cases,
            self.failed.join("\n")
        );
    }
}

/// Edits the writer may refuse on purpose, with a message for the user.
fn expected_refusal(e: &EditError) -> bool {
    matches!(e, EditError::Unsupported(_) | EditError::EmptyValue(_))
}

fn check_case(yaml: &str, op: &Op, model_op: &ModelOp) -> Result<(), String> {
    let mut d = RegistryDoc::parse(yaml).map_err(|e| format!("input rejected: {e:?}"))?;
    let before = d.registry().map_err(|e| format!("{e:?}"))?;
    if let Err(e) = op(&mut d) {
        if d.text() != yaml {
            return Err(format!("text changed after error {e:?}"));
        }
        return if expected_refusal(&e) {
            Ok(())
        } else {
            Err(format!("edit error {e:?}"))
        };
    }
    let out = d.text();
    if yaml.contains("\r\n") != out.contains("\r\n") {
        return Err("CRLF changed".into());
    }
    if yaml.starts_with('\u{feff}') != out.starts_with('\u{feff}') {
        return Err("BOM changed".into());
    }
    let (got, _) = parse_all(&out).map_err(|e| format!("output does not parse: {e:?}\n{out}"))?;
    let mut want = before;
    model_op(&mut want);
    if got != want {
        return Err(format!("model mismatch\n{out}"));
    }
    Ok(())
}

fn svc(port: u16, id: &str) -> Service {
    Service {
        port,
        id: id.into(),
        title: None,
        kind: ServiceKind::Process {
            cmd: vec!["npm".into(), "run".into(), "dev".into()],
            cwd: None,
        },
        env: BTreeMap::new(),
        health: None,
        outside_block: None,
    }
}
fn act(id: &str, port: u16) -> Activity {
    Activity {
        id: id.into(),
        title: "a stand".into(),
        opened: "2026-11-27".into(),
        released: None,
        services: vec![svc(port, &format!("{id}-web"))],
    }
}

type Op = Box<dyn Fn(&mut RegistryDoc) -> Result<(), EditError>>;
type ModelOp = Box<dyn Fn(&mut Registry)>;

fn p<'a>(r: &'a mut Registry, id: &str) -> &'a mut Project {
    r.projects.iter_mut().find(|p| p.id == id).unwrap()
}
fn find_svc<'a>(r: &'a mut Registry, pid: &str, sid: &str) -> &'a mut Service {
    let pr = p(r, pid);
    if let Some(i) = pr.services.iter().position(|s| s.id == sid) {
        return &mut pr.services[i];
    }
    for a in pr.activities.iter_mut() {
        if let Some(i) = a.services.iter().position(|s| s.id == sid) {
            return &mut a.services[i];
        }
    }
    panic!("no svc")
}

const HEAD: &str = "version: 2\nsettings:\n  release: manual\nallocation:\n  block_size: 10\n  first_block: 41000\navoid: []\n";

fn book(pid: &'static str, aid: &'static str, port: u16) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.add_activity(pid, act(aid, port))),
        Box::new(move |r| p(r, pid).activities.push(act(aid, port))),
    )
}
fn release(pid: &'static str, aid: &'static str) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.archive_activity(pid, aid, "2026-11-28")),
        Box::new(move |r| {
            let pr = p(r, pid);
            let i = pr.activities.iter().position(|a| a.id == aid).unwrap();
            let mut a = pr.activities.remove(i);
            a.released = Some("2026-11-28".into());
            pr.archive.push(a);
        }),
    )
}
fn del_svc(pid: &'static str, sid: &'static str) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.delete_service(&ServiceKey::new(pid, sid))),
        Box::new(move |r| {
            let pr = p(r, pid);
            pr.services.retain(|s| s.id != sid);
            for a in pr.activities.iter_mut() {
                a.services.retain(|s| s.id != sid);
            }
        }),
    )
}
fn title(pid: &'static str, sid: &'static str, t: &'static str) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.update_service_fields(&ServiceKey::new(pid, sid), Some(t), None)),
        Box::new(move |r| find_svc(r, pid, sid).title = Some(t.into())),
    )
}
fn port(pid: &'static str, sid: &'static str, n: u16) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.update_service_fields(&ServiceKey::new(pid, sid), None, Some(n))),
        Box::new(move |r| find_svc(r, pid, sid).port = n),
    )
}
fn add_svc(pid: &'static str, aid: &'static str, n: u16, sid: &'static str) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.add_service_to_activity(pid, aid, svc(n, sid))),
        Box::new(move |r| {
            p(r, pid)
                .activities
                .iter_mut()
                .find(|a| a.id == aid)
                .unwrap()
                .services
                .push(svc(n, sid))
        }),
    )
}
fn block(pid: &'static str, b: u16) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.add_block(pid, b)),
        Box::new(move |r| p(r, pid).blocks.push(b)),
    )
}
fn del_proj(pid: &'static str) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.delete_project(pid)),
        Box::new(move |r| r.projects.retain(|x| x.id != pid)),
    )
}
fn newp(id: &str, b: u16) -> Project {
    Project {
        id: id.into(),
        title: "New".into(),
        path: None,
        blocks: vec![b],
        services: vec![svc(b, "web")],
        activities: vec![],
        archive: vec![],
        notes: vec![],
    }
}
fn add_proj(id: &'static str, b: u16) -> (Op, ModelOp) {
    (
        Box::new(move |d| d.add_project(newp(id, b))),
        Box::new(move |r| r.projects.push(newp(id, b))),
    )
}
fn seq(ops: Vec<(Op, ModelOp)>) -> (Op, ModelOp) {
    let (a, b): (Vec<Op>, Vec<ModelOp>) = ops.into_iter().unzip();
    (
        Box::new(move |d| {
            for o in &a {
                o(d)?;
            }
            Ok(())
        }),
        Box::new(move |r| {
            for o in &b {
                o(r);
            }
        }),
    )
}
#[test]
fn adversarial() {
    let mut f = Failures::default();
    let mut run = |name: &str, yaml: &str, o: (Op, ModelOp)| f.run(name, yaml, o);
    let base_block = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: web\n        kind: reserved\n");

    // ---- layout
    let four = String::from("version: 2\nsettings:\n    release: manual\nallocation:\n    block_size: 10\n    first_block: 41000\navoid: []\nprojects:\n    -   id: a\n        title: A\n        blocks: [41000]\n        services:\n            -   port: 41000\n                id: web\n                kind: reserved\n");
    run("4-space + '-   ' book", &four, book("a", "s1", 41001));
    run(
        "4-space release after book",
        &four,
        seq(vec![book("a", "s1", 41001), release("a", "s1")]),
    );
    let zero = format!("{HEAD}projects:\n- id: a\n  title: A\n  blocks: [41000]\n  services:\n  - port: 41000\n    id: web\n    kind: reserved\n");
    run("zero-offset book", &zero, book("a", "s1", 41001));
    run(
        "zero-offset lists book+release",
        &zero,
        seq(vec![book("a", "s1", 41001), release("a", "s1")]),
    );
    run("zero-offset add project", &zero, add_proj("b", 41010));
    let crlf_bom = format!(
        "\u{feff}# yaml-language-server: $schema=x\r\n---\r\n{}",
        base_block.replace('\n', "\r\n")
    );
    run("CRLF+BOM+doc start book", &crlf_bom, book("a", "s1", 41001));
    let mixed = base_block.replacen('\n', "\r\n", 1);
    run(
        "mixed line ends (one CRLF) title",
        &mixed,
        title("a", "web", "Web"),
    );
    let noeol = base_block.trim_end().to_string();
    run("no trailing newline book", &noeol, book("a", "s1", 41001));
    run(
        "no trailing newline del service",
        &format!("{noeol}\n      - {{ port: 41001, id: api, kind: reserved }}"),
        del_svc("a", "api"),
    );
    let trailing = base_block
        .replace("kind: reserved\n", "kind: reserved   \n")
        .replace("title: A\n", "title: A  \t# tab\tin comment  \n");
    run(
        "trailing spaces/tabs in comment, title update",
        &trailing,
        title("a", "web", "Web"),
    );

    // ---- comments
    let cm = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:   # permanent ones\n      # first service comment\n      - {{ port: 41000, id: web, kind: reserved }}  # web inline\n      # services: [this looks like yaml]\n      - port: 41001\n        id: api\n        kind: reserved\n        # trailing note about api, deeper\n      # end of services list\n    # after services, key column\n");
    run(
        "delete last (api): trailing deeper comment",
        &cm,
        del_svc("a", "api"),
    );
    run(
        "delete first (web): comment above + inline",
        &cm,
        del_svc("a", "web"),
    );
    run(
        "delete both -> []",
        &cm,
        seq(vec![del_svc("a", "web"), del_svc("a", "api")]),
    );
    run("book on commented", &cm, book("a", "s1", 41002));
    let prev_trailing = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: web\n        kind: reserved\n        # note that belongs to web\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    run(
        "delete api: does it take web's trailing comment?",
        &prev_trailing,
        del_svc("a", "api"),
    );
    let blank_in_list = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n\n      - {{ port: 41000, id: web, kind: reserved }}\n\n      - {{ port: 41001, id: api, kind: reserved }}\n\n    activities:\n      - id: s0\n        title: zero\n        opened: \"2026-11-01\"\n        services: []\n");
    run(
        "blank lines: delete api",
        &blank_in_list,
        del_svc("a", "api"),
    );
    run(
        "blank lines: release s0 (only activity, archive missing)",
        &blank_in_list,
        release("a", "s0"),
    );
    let flowc = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: [\n      {{ port: 41000, id: web, kind: reserved }},  # web\n      {{ port: 41001, id: api, kind: reserved }}   # api\n    ]\n");
    run(
        "multi-line flow list w/ comments: delete api",
        &flowc,
        del_svc("a", "api"),
    );
    run(
        "multi-line flow list w/ comments: delete web",
        &flowc,
        del_svc("a", "web"),
    );
    let flowtc = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000,]\n    services: [\n      {{ port: 41000, id: web, kind: reserved }},\n      {{ port: 41001, id: api, kind: reserved }},\n    ]\n");
    run("flow trailing comma: add block", &flowtc, block("a", 41010));
    run(
        "flow trailing comma: delete api",
        &flowtc,
        del_svc("a", "api"),
    );
    let flowtc1 = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: [ {{ port: 41000, id: web, kind: reserved }}, ]\n");
    run(
        "flow trailing comma single: delete web",
        &flowtc1,
        del_svc("a", "web"),
    );
    let mlflowmap = format!("{HEAD}projects:\n  - {{\n      id: a, title: A, blocks: [41000],\n      services: [{{ port: 41000, id: web, kind: reserved }}]\n    }}\n");
    run(
        "multi-line flow project: book",
        &mlflowmap,
        book("a", "s1", 41001),
    );
    let flowmaptc =
        format!("{HEAD}projects:\n  - {{ id: a, title: A, blocks: [41000], services: [], }}\n");
    run(
        "flow project trailing comma: book",
        &flowmaptc,
        book("a", "s1", 41001),
    );

    // ---- scalars
    let sc = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: \"web\"\n        title: 'it''s web'\n        kind: reserved\n      - port: 41001\n        id: api\n        title: |\n          multi\n          line\n        kind: reserved\n      - port: 41002\n        id: db\n        kind: reserved\n        title: >-\n          folded\n          text\n\n      - {{ port: 41003, id: \"q\", kind: reserved }}\n");
    run("replace single-quoted title", &sc, title("a", "web", "New"));
    run("replace literal | title", &sc, title("a", "api", "New"));
    run(
        "replace folded title (last key) ",
        &sc,
        title("a", "db", "New"),
    );
    run(
        "insert title after double-quoted id (flow)",
        &sc,
        title("a", "q", "Q"),
    );
    run(
        "delete db (folded last key, blank after)",
        &sc,
        del_svc("a", "db"),
    );
    run("book after block-scalar service", &format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: api\n        kind: reserved\n        title: |\n          multi\n\n    activities:\n      - id: s0\n        title: |\n          x\n        opened: \"2026-11-01\"\n        services:\n          - port: 41005\n            id: x\n            kind: reserved\n            title: |\n              keep\n\n"), seq(vec![add_svc("a", "s0", 41006, "y"), release("a", "s0")]));
    for t in [
        "# hash",
        "a #b",
        "a: b",
        "-lead",
        "- lead",
        "2026-11-27",
        "41000",
        "1:20",
        "1_000",
        "0x1F",
        "0o17",
        ".inf",
        "~",
        "null",
        "yes",
        "True",
        "Привет мир",
        "🚀 rocket",
        "a\tb",
        "line\nbreak",
        "\u{2028}sep",
        "\u{85}nel",
        "\u{feff}bom",
        " lead",
        "trail ",
        "",
        "'q",
        "\"dq",
        "x,y",
        "[x]",
        "{x}",
        "@at",
        "`tick",
        "%pct",
        "!bang",
        "&amp",
        "*star",
        "|pipe",
        ">gt",
        "?q",
        "? q",
        ": c",
        "a:",
        "---",
        "...",
        "a\\b",
        "=",
        "<<",
        "2001-12-14t21:59:43.10-05:00",
        "1e3",
        "+1",
        "-.5",
        ".5",
        "012",
        "+.inf",
        "NaN",
        ".NaN",
        "on",
        "y",
        "1,000",
    ] {
        let t: &'static str = Box::leak(t.to_string().into_boxed_str());
        run(
            &format!("title block-ctx {t:?}"),
            &base_block,
            title("a", "web", t),
        );
        let flow = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: [{{ port: 41000, id: web, kind: reserved }}]\n");
        run(
            &format!("title flow-ctx {t:?}"),
            &flow,
            title("a", "web", t),
        );
    }

    // ---- structure
    let anch = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: &b [41000]\n    services:\n      - &w {{ port: 41000, id: web, kind: reserved }}\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    run("anchor on flow list: add block", &anch, block("a", 41010));
    run(
        "anchor on flow item: delete web",
        &anch,
        del_svc("a", "web"),
    );
    run(
        "anchor on flow item: title web",
        &anch,
        title("a", "web", "W"),
    );
    run(
        "anchor on flow item: delete api (after anchored)",
        &anch,
        del_svc("a", "api"),
    );
    let anchmap = format!("{HEAD}projects:\n  - &pa\n    id: a\n    title: A\n    blocks: [41000]\n    services: []\n");
    run(
        "anchor on block project: book",
        &anchmap,
        book("a", "s1", 41001),
    );
    let tag = format!("{HEAD}projects:\n  - id: a\n    title: !!str 2026\n    blocks: [41000]\n    services:\n      - !!map {{ port: 41000, id: web, kind: reserved }}\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    run("tagged flow item: delete api", &tag, del_svc("a", "api"));
    run(
        "tagged flow item: add svc via book",
        &tag,
        book("a", "s1", 41002),
    );
    let order = format!("{HEAD}projects:\n  - services:\n      - {{ kind: reserved, id: web, port: 41000 }}\n    blocks: [41000]\n    title: A\n    id: a\n");
    run("keys in odd order: book", &order, book("a", "s1", 41001));
    run(
        "keys in odd order: book+release",
        &order,
        seq(vec![book("a", "s1", 41001), release("a", "s1")]),
    );
    let emptyact = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    activities: []   # none yet\n    archive: []\n");
    run(
        "activities: [] + archive: [] book+release",
        &emptyact,
        seq(vec![book("a", "s1", 41001), release("a", "s1")]),
    );
    run(
        "book release book same id",
        &base_block,
        seq(vec![
            book("a", "s1", 41001),
            release("a", "s1"),
            book("a", "s1", 41001),
        ]),
    );
    let flow_svc_in_act = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    activities: [{{ id: s0, title: z, opened: \"2026-11-01\", services: [] }}]\n");
    run(
        "flow activities: add svc + release",
        &flow_svc_in_act,
        seq(vec![add_svc("a", "s0", 41001, "x"), release("a", "s0")]),
    );
    let mixed_flow = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - {{ port: 41000, id: web, kind: process,\n          cmd: [npm, run, dev] }}   # spans two lines\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    run(
        "flow item over 2 lines: delete web",
        &mixed_flow,
        del_svc("a", "web"),
    );
    run(
        "flow item over 2 lines: port web",
        &mixed_flow,
        port("a", "web", 41005),
    );
    run(
        "flow item over 2 lines: book",
        &mixed_flow,
        book("a", "s1", 41002),
    );

    // ---- sequences
    let two = format!("{HEAD}projects:\n  # only project\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n# tail\n");
    run("delete only project", &two, del_proj("a"));
    run(
        "delete only project then add",
        &two,
        seq(vec![del_proj("a"), add_proj("b", 41010)]),
    );
    run(
        "add after delete service",
        &cm,
        seq(vec![
            del_svc("a", "api"),
            book("a", "s1", 41003),
            add_svc("a", "s1", 41004, "x"),
            port("a", "web", 41005),
            title("a", "x", "X"),
            release("a", "s1"),
        ]),
    );
    let projcm = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - {{ port: 41000, id: web, kind: reserved }}\n      # comment between, belongs to whom?\n\n      # api comment\n      - {{ port: 41001, id: api, kind: reserved }}\n");
    run(
        "delete web with comment block between",
        &projcm,
        del_svc("a", "web"),
    );
    run(
        "delete api with comment block between",
        &projcm,
        del_svc("a", "api"),
    );
    let two_proj = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    # trailing comment of a, deeper\n  # comment for b\n  - id: b\n    title: B\n    blocks: [41010]\n    services: []\n");
    run(
        "delete a (trailing deeper comment)",
        &two_proj,
        del_proj("a"),
    );
    run("delete b", &two_proj, del_proj("b"));
    run("add block where blocks block style", &format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks:\n      - 41000   # first\n    services: []\n"), block("a", 41010));
    run("archive key at file end, release", &format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    activities:\n      - id: s0\n        title: z\n        opened: \"2026-11-01\"  # opened by hand\n        services: []\n    archive:\n      - {{ id: old, title: o, opened: \"2026-10-01\", released: \"2026-10-02\", services: [] }}"), release("a", "s0"));
    run("unicode before edit point", &format!("{HEAD}# Привет 🚀🚀 комментарий\nprojects:\n  - id: a\n    title: Проект 🚀\n    blocks: [41000]\n    services:\n      - {{ port: 41000, id: web, title: Веб 🚀, kind: reserved }}\n"), seq(vec![title("a", "web", "Новый 🎉"), port("a", "web", 41001), book("a", "s1", 41002), release("a", "s1")]));
    drop(run);
    f.assert();
}

#[test]
fn focus() {
    let mut f = Failures::default();
    let mut run = |name: &str, yaml: &str, o: (Op, ModelOp)| f.run(name, yaml, o);
    let z = |s: &str| format!("{HEAD}projects:\n{s}");
    // panic narrowing
    run("Z1 zero-offset release hand activity at EOF", &z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n  activities:\n  - id: s0\n    title: z\n    opened: \"2026-11-01\"\n    services:\n    - { port: 41001, id: x, kind: reserved }\n"), release("a", "s0"));
    run("Z2 zero-offset release, not at EOF", &z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n  activities:\n  - id: s0\n    title: z\n    opened: \"2026-11-01\"\n    services:\n    - { port: 41001, id: x, kind: reserved }\n# tail\n"), release("a", "s0"));
    run("Z3 zero-offset delete service in activity", &z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n  activities:\n  - id: s0\n    title: z\n    opened: \"2026-11-01\"\n    services:\n    - { port: 41001, id: x, kind: reserved }\n    - { port: 41002, id: y, kind: reserved }\n"), del_svc("a", "y"));
    run("Z4 zero-offset delete project (2nd, EOF)", &z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n- id: b\n  title: B\n  blocks: [41010]\n  services:\n  - { port: 41010, id: x, kind: reserved }\n"), del_proj("b"));
    run("Z5 zero-offset delete project (1st)", &z("- id: a\n  title: A\n  blocks: [41000]\n  services:\n  - { port: 41000, id: x, kind: reserved }\n- id: b\n  title: B\n  blocks: [41010]\n  services: []\n"), del_proj("a"));
    run("Z6 zero-offset add svc to activity", &z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n  activities:\n  - id: s0\n    title: z\n    opened: \"2026-11-01\"\n    services:\n    - { port: 41001, id: x, kind: reserved }\n- id: b\n  title: B\n  blocks: [41010]\n  services: []\n"), add_svc("a", "s0", 41002, "y"));
    run("Z7 zero-offset delete svc mid (block svc)", &z("- id: a\n  title: A\n  blocks: [41000]\n  services:\n  - port: 41000\n    id: x\n    kind: reserved\n  - port: 41001\n    id: y\n    kind: reserved\n- id: b\n  title: B\n  blocks: [41010]\n  services: []\n"), del_svc("a", "x"));
    // block scalar narrowing
    let s = |t: &str, tail: &str| {
        format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - port: 41000\n        id: web\n        kind: reserved\n        title: {t}\n{tail}      - {{ port: 41001, id: api, kind: reserved }}\n      - {{ port: 41002, id: db, kind: reserved }}\n")
    };
    for t in [
        "|\n          multi",
        ">\n          multi",
        ">-\n          multi",
        "|+\n          multi",
        "|-\n          multi",
        "\"quoted\"",
        "plain",
    ] {
        for tail in ["", "\n", "        # c\n"] {
            run(
                &format!("B del web title={t:?} tail={tail:?}"),
                &s(t, tail),
                del_svc("a", "web"),
            );
            run(&format!("B append (book) title={t:?} tail={tail:?}"), &format!("{}    activities:\n      - id: s0\n        opened: \"2026-11-01\"\n        services: []\n        title: {t}\n{tail}      - id: s1\n        title: z\n        opened: \"2026-11-02\"\n        services: []\n", s(t, tail)), seq(vec![release("a", "s0")]));
        }
    }
    // multi-line plain scalar
    run(
        "B plain multiline title, delete web",
        &s("first\n          second", ""),
        del_svc("a", "web"),
    );
    drop(run);
    f.assert();
}

#[test]
fn focus2() {
    let mut f = Failures::default();
    let mut run = |name: &str, yaml: &str, o: (Op, ModelOp)| f.run(name, yaml, o);
    let z = |s: &str| format!("{HEAD}projects:\n{s}");
    let three = z("- id: a\n  title: A\n  blocks: [41000]\n  services:\n  - { port: 41000, id: x, kind: reserved }\n- id: b\n  title: B\n  blocks: [41010]\n  services:\n  - { port: 41010, id: y, kind: reserved }\n- id: c\n  title: C\n  path: /tmp/c\n  blocks: [41020]\n  services: []\n");
    run(
        "I1 indentless delete middle project b",
        &three,
        del_proj("b"),
    );
    run("I2 indentless add project", &three, add_proj("d", 41030));
    run("I3 indentless book on b", &three, book("b", "s1", 41011));
    run("I4 indentless add block on a", &three, block("a", 41040));
    let acts = z("- id: a\n  title: A\n  blocks: [41000]\n  services: []\n  activities:\n  - id: s0\n    title: z\n    opened: \"2026-11-01\"\n    services:\n    - { port: 41001, id: x, kind: reserved }\n  - id: s1\n    title: o\n    opened: \"2026-11-02\"\n    services:\n    - { port: 41002, id: y, kind: reserved }\n  archive: []\n");
    run(
        "I5 indentless release s0 (s1 follows)",
        &acts,
        release("a", "s0"),
    );
    // block scalar as last key, then neighbour; other ops
    let nb = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    notes:\n      - date: \"2026-01-01\"\n        note: |\n          long note\n  - id: b\n    title: B\n    blocks: [41010]\n    services: []\n  - id: c\n    title: C\n    blocks: [41020]\n    services: []\n");
    run("N1 delete project a (note | last)", &nb, del_proj("a"));
    run("N2 book on a (note | last)", &nb, book("a", "s1", 41001));
    let act_bs = format!("{HEAD}projects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services: []\n    activities:\n      - id: s0\n        title: z\n        opened: \"2026-11-01\"\n        services:\n          - port: 41001\n            id: x\n            kind: reserved\n            title: >\n              folded\n      - id: s1\n        title: o\n        opened: \"2026-11-02\"\n        services: []\n      - id: s2\n        title: o\n        opened: \"2026-11-02\"\n        services: []\n        title2: x\n");
    run(
        "A1 add svc to s0 (last svc has > title)",
        &act_bs.replace("        title2: x\n", ""),
        add_svc("a", "s0", 41003, "y"),
    );
    run(
        "A2 release s0 (s1, s2 follow)",
        &act_bs.replace("        title2: x\n", ""),
        release("a", "s0"),
    );
    drop(run);
    f.assert();
}
