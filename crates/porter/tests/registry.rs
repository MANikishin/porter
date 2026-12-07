//! Registry v2: parse, schema and rules against the made-up fixtures in
//! `tests/fixtures/registry/`. Each fixture's first line says what it expects:
//! `# expect: valid`, `# expect: schema`, `# expect: error <rule>` or
//! `# expect: warning <rule>`. The ajv-cli parity test in
//! `tests/ajv-cli-parity.test.ts` reads the same files.

use std::fs;
use std::path::{Path, PathBuf};

use porter::registry::check::{check_with, Report};
use porter::registry::model::{DockerTarget, Origin, ReleasePolicy, ServiceKind};
use porter::registry::parse::{parse, parse_all};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/registry")
}

fn fixture(name: &str) -> String {
    fs::read_to_string(fixtures().join(name)).expect("fixture")
}

/// Rules over a fixture, with every project path treated as present.
fn report(name: &str) -> Report {
    let reg = parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    check_with(&reg, &|_| true, None)
}

fn rules(findings: &[porter::registry::check::Finding]) -> Vec<&'static str> {
    findings.iter().map(|f| f.rule).collect()
}

#[test]
fn every_fixture_meets_its_expectation() {
    let mut seen = 0;
    for entry in fs::read_dir(fixtures()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = fs::read_to_string(&path).unwrap();
        let expect = text
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("# expect: "))
            .unwrap_or_else(|| panic!("{name}: no `# expect:` header"));
        let parsed = parse(&text);
        match expect.split_once(' ').unwrap_or((expect, "")) {
            ("schema", _) => assert!(parsed.is_err(), "{name}: should fail the schema"),
            (kind, rule) => {
                let reg = parsed.unwrap_or_else(|e| panic!("{name}: {e:?}"));
                let r = check_with(&reg, &|_| true, None);
                let (errors, warnings) = (rules(&r.errors), rules(&r.warnings));
                match kind {
                    "valid" => assert!(errors.is_empty() && warnings.is_empty(), "{name}: {r:?}"),
                    "error" => assert_eq!(errors, vec![rule], "{name}: {r:?}"),
                    "warning" => {
                        assert!(errors.is_empty(), "{name}: {r:?}");
                        assert_eq!(warnings, vec![rule], "{name}: {r:?}");
                    }
                    other => panic!("{name}: unknown expectation {other}"),
                }
            }
        }
        seen += 1;
    }
    assert!(seen >= 15, "only {seen} fixtures");
}

#[test]
fn valid_fixture_parses_into_the_model() {
    let reg = parse(&fixture("valid.yaml")).unwrap();
    assert_eq!(reg.version, 2);
    assert_eq!(reg.settings.release, ReleasePolicy::NextTask);
    assert_eq!(reg.settings.system_paths, vec!["/opt/demo-tools"]);
    assert_eq!(
        (reg.allocation.block_size, reg.allocation.first_block),
        (10, 41000)
    );
    assert_eq!(reg.avoid[0].ports, vec![41009]);
    let shop = &reg.projects[0];
    assert_eq!(shop.path.as_deref(), Some("~/code/demo-shop"));
    assert_eq!(
        shop.services[0].kind,
        ServiceKind::Process {
            cmd: ["npm", "run", "dev", "--port", "41000"]
                .map(String::from)
                .to_vec(),
            cwd: Some(".".into()),
        }
    );
    let api = &shop.services[1];
    assert_eq!(api.title.as_deref(), Some("API server"));
    assert_eq!(api.env.get("WORKERS").map(String::as_str), Some("2"));
    assert_eq!(api.env.get("VERBOSE").map(String::as_str), Some("true"));
    assert_eq!(
        api.health.as_ref().map(|h| h.http.as_str()),
        Some("/health")
    );
    assert_eq!(
        shop.services[2].kind,
        ServiceKind::Docker(DockerTarget::Container("demo-shop-db".into()))
    );
    assert_eq!(
        shop.services[3].kind,
        ServiceKind::Docker(DockerTarget::Compose {
            file: "compose.yaml".into(),
            service: "cache".into()
        })
    );
    assert_eq!(shop.services[4].kind, ServiceKind::Reserved);
    assert_eq!(
        shop.services[5].outside_block.as_deref(),
        Some("fixed by the preview host")
    );
    assert_eq!(shop.activities[0].opened, "2026-11-24");
    assert_eq!(shop.activities[0].released, None);
    assert_eq!(shop.archive[0].released.as_deref(), Some("2026-10-03"));
    assert_eq!(shop.notes[0].date, "2026-09-01");
}

#[test]
fn settings_default_to_manual_release() {
    let reg = parse(&fixture("rule-blocks-overlap.yaml")).unwrap();
    assert_eq!(reg.settings.release, ReleasePolicy::Manual);
    assert!(reg.settings.system_paths.is_empty());
}

#[test]
fn services_yields_project_and_open_activity_services_but_not_archive() {
    let reg = parse(&fixture("valid.yaml")).unwrap();
    let keys: Vec<(String, Origin)> = reg.services().map(|(k, _, o)| (k.0, o)).collect();
    assert!(keys.contains(&("demo-shop/web".into(), Origin::Project)));
    assert!(keys.contains(&(
        "demo-shop/stand-web".into(),
        Origin::Activity("sample-data-stand")
    )));
    assert!(keys.contains(&("demo-blog/web".into(), Origin::Project)));
    assert!(
        !keys.iter().any(|(k, _)| k == "demo-shop/deck"),
        "archived service yielded"
    );
    assert_eq!(keys.len(), 8);
}

#[test]
fn rule_blocks_overlap() {
    let r = report("rule-blocks-overlap.yaml");
    assert_eq!(rules(&r.errors), ["block-overlap"]);
    let f = &r.errors[0];
    assert!(
        f.message.contains("41005") && f.message.contains("alpha") && f.message.contains("beta"),
        "{}",
        f.message
    );
    assert_eq!(f.path, "/projects/1/blocks/0");
}

#[test]
fn rule_port_booked_twice_across_services_and_activities() {
    let r = report("rule-port-booked-twice.yaml");
    assert_eq!(rules(&r.errors), ["port-duplicate"]);
    assert!(
        r.errors[0].message.contains("alpha/web"),
        "{}",
        r.errors[0].message
    );
    assert_eq!(r.errors[0].path, "/projects/0/activities/0/services/0/port");
}

#[test]
fn rule_outside_block_requires_reason() {
    let r = report("rule-outside-block-no-reason.yaml");
    assert_eq!(rules(&r.errors), ["port-outside-block"]);
    assert!(
        r.errors[0].message.contains("outside_block"),
        "{}",
        r.errors[0].message
    );
    // With a reason it is accepted: the valid fixture has one such service.
    assert!(report("valid.yaml").errors.is_empty());
}

#[test]
fn rule_avoid_port_in_registry_is_warning_only() {
    let r = report("rule-avoid-port.yaml");
    assert!(r.errors.is_empty(), "{r:?}");
    assert_eq!(rules(&r.warnings), ["port-in-avoid"]);
    assert!(r.warnings[0].message.contains("a demo tool grabs it"));
}

#[test]
fn rule_ids_unique_project_service_activity() {
    assert_eq!(
        rules(&report("rule-project-id-duplicate.yaml").errors),
        ["project-id-duplicate"]
    );
    assert_eq!(
        rules(&report("rule-service-id-duplicate.yaml").errors),
        ["service-id-duplicate"]
    );
    assert_eq!(
        rules(&report("rule-activity-id-duplicate.yaml").errors),
        ["activity-id-duplicate"]
    );
}

#[test]
fn rule_port_in_foreign_block_single_error() {
    let r = report("rule-port-in-foreign-block.yaml");
    // Exactly one finding: no `outside_block` hint next to it.
    assert_eq!(rules(&r.errors), ["port-in-foreign-block"]);
    assert!(r.warnings.is_empty());
    assert!(
        r.errors[0].message.contains("beta"),
        "{}",
        r.errors[0].message
    );
}

#[test]
fn rule_archive_ports_not_checked_against_bookings() {
    let r = report("rule-archive-ports-not-checked.yaml");
    assert_eq!(r, Report::default());
}

#[test]
fn unquoted_date_rejected() {
    let e = parse(&fixture("schema-unquoted-date.yaml")).unwrap_err();
    assert_eq!(e.line, 14);
    assert!(e.message.contains("\"2026-11-24\""), "{}", e.message);
}

#[test]
fn cmd_as_string_rejected() {
    let e = parse(&fixture("schema-cmd-as-string.yaml")).unwrap_err();
    assert_eq!(e.line, 11);
    assert!(e.message.contains("cmd"), "{}", e.message);
}

#[test]
fn env_secret_like_key_warns() {
    // A warning, not an error: the check is a guess from the key name, and an
    // error would block every registry write, `porter book` included.
    let r = report("rule-env-secret.yaml");
    assert!(r.errors.is_empty(), "{r:?}");
    assert_eq!(rules(&r.warnings), ["env-secret"]);
    assert!(r.warnings[0].message.contains("API_TOKEN"));
    for key in ["DB_PASSWORD", "STRIPE_SECRET", "AWS_ACCESS_KEY", "gh_token"] {
        let text = fixture("rule-env-secret.yaml").replace("API_TOKEN", key);
        let r = check_with(&parse(&text).unwrap(), &|_| true, None);
        assert!(r.errors.is_empty(), "{key}: {r:?}");
        assert_eq!(rules(&r.warnings), ["env-secret"], "{key}");
    }
}

#[test]
fn missing_project_path_is_a_warning() {
    let reg = parse(&fixture("valid.yaml")).unwrap();
    let home = Path::new("/home/demo-user");
    let seen = std::cell::RefCell::new(Vec::new());
    let r = check_with(
        &reg,
        &|p| {
            seen.borrow_mut().push(p.to_path_buf());
            false
        },
        Some(home),
    );
    assert!(r.errors.is_empty());
    assert_eq!(rules(&r.warnings), ["path-missing"]);
    assert_eq!(seen.into_inner(), vec![home.join("code/demo-shop")]);
}

#[test]
fn schema_errors_are_all_reported_with_lines() {
    let text = fixture("schema-unknown-field.yaml").replace("kind: reserved", "kind: rocket");
    let errors = parse_all(&text).unwrap_err();
    assert!(errors.len() >= 2, "{errors:?}");
    assert!(errors.iter().all(|e| e.line == 11), "{errors:?}");
}

#[test]
fn yaml_syntax_error_has_a_line() {
    let e = parse("version: 2\nprojects: [\n").unwrap_err();
    assert!(e.line >= 2, "{e:?}");
}

#[test]
fn empty_file_rejected() {
    assert_eq!(parse("").unwrap_err().line, 1);
    assert_eq!(parse("# only a comment\n").unwrap_err().line, 1);
}

#[test]
fn duplicate_key_rejected() {
    let e = parse(
        "version: 2\nversion: 2\nallocation: {block_size: 10, first_block: 41000}\nprojects: []\n",
    )
    .unwrap_err();
    assert_eq!(e.line, 2);
    assert!(e.message.contains("version"), "{}", e.message);
}

#[test]
fn schema_v1_file_unchanged() {
    use sha2::{Digest, Sha256};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Line endings are not content: a checkout with core.autocrlf (Windows)
    // turns LF into CRLF, which must not count as a change of the schema.
    let text = fs::read_to_string(root.join("schema/port-registry.v1.json")).unwrap();
    let bytes = text.replace("\r\n", "\n").into_bytes();
    let hex: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // sha256 of schema/port-registry.v1.json at the tag v0.1.0-node-legacy.
    assert_eq!(
        hex,
        "77d06dd8a7be7bac6d644682c4372b12c256f8412131c5557b05c8edcefae9f4"
    );
}

#[test]
fn schema_v2_id_is_the_public_schema_url() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join("schema/porter-registry.v2.json")).unwrap();
    let schema: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(schema["$id"], porter::identity::SCHEMA_URL);
    assert_eq!(schema["$schema"], "http://json-schema.org/draft-07/schema#");
    assert!(
        !text.contains("\"format\""),
        "ajv-cli strict mode: use pattern, not format"
    );
}

// ── review fixes ─────────────────────────────────────────────────────────────

#[test]
fn text_starting_with_a_date_is_text() {
    let reg = parse(&fixture("valid-date-first-text.yaml")).unwrap();
    assert_eq!(reg.projects[0].title, "2026-11-26 demo");
    assert_eq!(
        reg.projects[0].services[0].title.as_deref(),
        Some("2026-11-26T10:00")
    );
    assert_eq!(
        reg.projects[0].notes[0].note,
        "2026-09-24 demo stands released"
    );
    let e = parse(&fixture("schema-timestamp-with-time.yaml")).unwrap_err();
    assert!(e.message.starts_with("unquoted date"), "{}", e.message);
}

#[test]
fn integral_floats_are_integers() {
    let reg = parse(&fixture("valid-integral-floats.yaml")).unwrap();
    assert_eq!(reg.version, 2);
    assert_eq!(
        (reg.allocation.block_size, reg.allocation.first_block),
        (10, 41000)
    );
    assert_eq!(reg.projects[0].blocks, vec![41000]);
    assert_eq!(reg.projects[0].services[0].port, 41001);
}

#[test]
fn alias_bomb_fails_fast() {
    // Nine levels of nine aliases: 9^9 (about 387 million) nodes once expanded.
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x]\n");
    for i in 1..10 {
        let p = i - 1;
        text.push_str(&format!(
            "a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}]\n"
        ));
    }
    assert!(text.len() < 1000);
    let started = std::time::Instant::now();
    let e = parse(&text).unwrap_err();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(e.message.contains("aliases"), "{}", e.message);
}

#[test]
fn small_aliases_still_work() {
    let text = fixture("valid.yaml")
        .replace(
            "cmd: [npm, run, dev, --port, 41000], cwd: . }",
            "cmd: &dev [npm, run, dev, --port, 41000], cwd: . }",
        )
        .replace("cmd: [npm, run, dev], cwd: . }", "cmd: *dev, cwd: . }");
    let reg = parse(&text).unwrap();
    assert_eq!(
        reg.projects[0].services[0].kind,
        reg.projects[0].activities[0].services[0].kind
    );
}

#[test]
fn quoted_merge_key_is_a_plain_key() {
    let base = "version: 2\nallocation: {block_size: 10, first_block: 41000}\nprojects: []\n";
    let e = parse(&format!("{base}\"<<\": x\n")).unwrap_err();
    assert!(e.message.contains("unknown field \"<<\""), "{}", e.message);
    let e = parse(&format!("{base}<<: x\n")).unwrap_err();
    assert!(e.message.contains("merge keys"), "{}", e.message);
}

#[test]
fn foreign_block_with_duplicate_project_ids_is_still_one_error() {
    let text = "version: 2
allocation: {block_size: 10, first_block: 41000}
projects:
  - { id: alpha, title: A, blocks: [41000], services: [{ port: 41012, id: web, kind: reserved }] }
  - { id: alpha, title: B, blocks: [41010], services: [] }
";
    let reg = parse(text).unwrap();
    let mut errors = rules(&check_with(&reg, &|_| true, None).errors);
    errors.sort();
    assert_eq!(errors, ["port-in-foreign-block", "project-id-duplicate"]);
}

// ── line endings ─────────────────────────────────────────────────────────────

/// A Windows user's registry has CRLF line endings. Every fixture, converted
/// to CRLF, must parse exactly as its LF original: same model, same errors on
/// the same lines.
#[test]
fn crlf_registry_parses_like_lf() {
    let mut seen = 0;
    for entry in fs::read_dir(fixtures()).unwrap() {
        let path = entry.unwrap().path();
        let lf = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        match (parse_all(&lf), parse_all(&crlf)) {
            (Ok((a, _)), Ok((b, _))) => {
                assert_eq!(a, b, "{name}");
                assert_eq!(
                    check_with(&a, &|_| true, None),
                    check_with(&b, &|_| true, None),
                    "{name}"
                );
            }
            (Err(a), Err(b)) => assert_eq!(a, b, "{name}"),
            (a, b) => panic!("{name}: LF {:?} but CRLF {:?}", a.is_ok(), b.is_ok()),
        }
        seen += 1;
    }
    assert!(seen >= 20);
}
