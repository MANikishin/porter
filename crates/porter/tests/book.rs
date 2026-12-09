//! `porter book` (spec §5.4) and `porter history`: the pure cores, with the
//! listening probe injected. Made-up registries.

use std::net::{Ipv6Addr, TcpListener};

use porter::registry::book::{book, BookError};
use porter::registry::doc::RegistryDoc;
use porter::registry::history::{search, HistoryEntry, Query};
use porter::registry::model::{ServiceKey, ServiceKind};

const HEAD: &str = "version: 2\nallocation:\n  block_size: 10\n  first_block: 41000\n";

fn doc(projects: &str, avoid: &str) -> RegistryDoc {
    RegistryDoc::parse(&format!("{HEAD}{avoid}projects:\n{projects}")).unwrap()
}

const SHOP: &str = "  - id: shop
    title: Shop
    blocks: [41000]
    services:
      - { port: 41000, id: web, kind: process, cmd: [npm, run, dev] }
      - { port: 41001, id: api, kind: reserved }
";

/// Tests that bind or probe the real test ports run one at a time: libtest
/// runs the tests of a binary in parallel threads.
static LIVE_PORTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn live_ports() -> std::sync::MutexGuard<'static, ()> {
    LIVE_PORTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn nothing_listens(_: u16) -> bool {
    false
}

fn ports_of(d: &RegistryDoc, project: &str, activity: &str) -> Vec<u16> {
    let reg = d.registry().unwrap();
    let p = reg.projects.iter().find(|p| p.id == project).unwrap();
    p.activities
        .iter()
        .find(|a| a.id == activity)
        .unwrap()
        .services
        .iter()
        .map(|s| s.port)
        .collect()
}

#[test]
fn book_takes_lowest_free_in_own_blocks() {
    let mut d = doc(SHOP, "");
    let ports = book(
        &mut d,
        "shop",
        "stand",
        2,
        Some("a stand".into()),
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    assert_eq!(ports, vec![41002, 41003]);
    assert_eq!(ports_of(&d, "shop", "stand"), vec![41002, 41003]);
    let reg = d.registry().unwrap();
    let stand = &reg.projects[0].activities[0];
    assert_eq!(
        (stand.title.as_str(), stand.opened.as_str()),
        ("a stand", "2026-11-27")
    );
    // Booked ports are placeholders: reserved services named after their port.
    assert_eq!(stand.services[0].id, "port-41002");
    assert_eq!(stand.services[0].kind, ServiceKind::Reserved);
    // A title defaults to the activity id.
    book(
        &mut d,
        "shop",
        "second",
        1,
        None,
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    let reg = d.registry().unwrap();
    assert_eq!(reg.projects[0].activities[1].title, "second");
}

#[test]
fn book_skips_booked_avoid_and_listening() {
    let blog = "  - id: blog
    title: Blog
    blocks: [41010]
    services: []
    activities:
      - { id: old, title: o, opened: \"2026-11-01\", services: [{ port: 41010, id: web, kind: reserved }] }
";
    let mut d = doc(
        blog,
        "avoid:\n  - { ports: [41011], reason: a tool grabs it }\n",
    );
    let listening = |port: u16| port == 41012;
    let ports = book(&mut d, "blog", "stand", 2, None, "2026-11-27", &listening).unwrap();
    // 41010 booked by an open activity, 41011 in avoid, 41012 listening.
    assert_eq!(ports, vec![41013, 41014]);
}

#[test]
fn book_ignores_archived_ports() {
    let shop = SHOP.to_string()
        + "    archive:\n      - { id: old, title: o, opened: \"2026-10-01\", released: \"2026-10-02\", services: [{ port: 41002, id: x, kind: reserved }] }\n";
    let mut d = doc(&shop, "");
    assert_eq!(
        book(
            &mut d,
            "shop",
            "stand",
            1,
            None,
            "2026-11-27",
            &nothing_listens
        )
        .unwrap(),
        vec![41002]
    );
}

#[test]
fn book_listening_on_ipv6_only_counts() {
    let _ports = live_ports();
    // A listener on ::1 only, at 7722 (a test port), inside the project's block.
    let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 7722)).unwrap();
    let project = "  - id: shop
    title: Shop
    blocks: [7720]
    services:
      - { port: 7720, id: web, kind: reserved }
      - { port: 7721, id: api, kind: reserved }
";
    let mut d = RegistryDoc::parse(&format!(
        "version: 2\nallocation:\n  block_size: 10\n  first_block: 7600\nprojects:\n{project}"
    ))
    .unwrap();
    let ports = book(
        &mut d,
        "shop",
        "stand",
        1,
        None,
        "2026-11-27",
        &porter::net::is_listening,
    )
    .unwrap();
    assert_eq!(ports, vec![7723]);
    drop(listener);
}

#[test]
fn book_adds_next_block_by_allocation() {
    // shop's block is nearly full; blog owns 41010; the next free block is 41020.
    let projects =
        format!("{SHOP}  - id: blog\n    title: Blog\n    blocks: [41010]\n    services: []\n");
    let mut d = doc(&projects, "");
    let ports = book(
        &mut d,
        "shop",
        "big",
        10,
        None,
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    let mut expected: Vec<u16> = (41002..=41009).collect();
    expected.extend([41020, 41021]);
    assert_eq!(ports, expected);
    let reg = d.registry().unwrap();
    assert_eq!(reg.projects[0].blocks, vec![41000, 41020]);
    // The registry stays valid: the new block is shop's own.
    assert!(porter::registry::check::check_with(&reg, &|_| true, None)
        .errors
        .is_empty());
}

#[test]
fn next_block_skips_blocks_that_overlap_avoid() {
    // Allocation from 7700 lands on 7710 (taken), then 7720, which holds
    // Porter's own ports in avoid: skipped, 7730 is next.
    let text = "version: 2
allocation:
  block_size: 10
  first_block: 7700
avoid:
  - { ports: [7720, 7721, 7722, 7723, 7724, 7725, 7726, 7727, 7728, 7729], reason: Porter itself }
projects:
  - id: shop
    title: Shop
    blocks: [7700]
    services: [{ port: 7700, id: web, kind: reserved }]
  - id: blog
    title: Blog
    blocks: [7710]
    services: []
";
    let mut d = RegistryDoc::parse(text).unwrap();
    let ports = book(
        &mut d,
        "shop",
        "big",
        10,
        None,
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    assert_eq!(ports[..9], (7701..=7709).collect::<Vec<_>>()[..]);
    assert_eq!(ports[9], 7730);
    assert_eq!(d.registry().unwrap().projects[0].blocks, vec![7700, 7730]);
}

#[test]
fn book_errors() {
    let mut d = doc(SHOP, "");
    assert_eq!(
        book(
            &mut d,
            "nope",
            "stand",
            1,
            None,
            "2026-11-27",
            &nothing_listens
        ),
        Err(BookError::NoProject("nope".into()))
    );
    assert_eq!(
        book(
            &mut d,
            "shop",
            "stand",
            0,
            None,
            "2026-11-27",
            &nothing_listens
        ),
        Err(BookError::BadCount)
    );
    book(
        &mut d,
        "shop",
        "stand",
        1,
        None,
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    assert_eq!(
        book(
            &mut d,
            "shop",
            "stand",
            1,
            None,
            "2026-11-27",
            &nothing_listens
        ),
        Err(BookError::ActivityExists {
            project: "shop".into(),
            activity: "stand".into()
        })
    );
    // Near the top of the port range there is no next block.
    let top = "  - id: top\n    title: Top\n    blocks: [65530]\n    services: []\n";
    let mut d = RegistryDoc::parse(&format!(
        "version: 2\nallocation:\n  block_size: 10\n  first_block: 65530\nprojects:\n{top}"
    ))
    .unwrap();
    let before = d.text();
    assert_eq!(
        book(
            &mut d,
            "top",
            "big",
            7,
            None,
            "2026-11-27",
            &nothing_listens
        ),
        Err(BookError::NoFreePorts { wanted: 7 })
    );
    assert_eq!(d.text(), before, "a failed booking changes nothing");
}

// ── history ──────────────────────────────────────────────────────────────────

const HISTORY: &str = "  - id: shop
    title: Shop
    blocks: [41000]
    services: []
    archive:
      - id: demo
        title: a demo
        opened: \"2026-10-01\"
        released: \"2026-10-03\"
        services:
          - { port: 41005, id: deck, kind: process, cmd: [npx, serve, slides], cwd: ./slides }
    notes:
      - { date: \"2026-09-01\", note: \"41007-41009 were demo stands, released\" }
  - id: blog
    title: Blog
    blocks: [41010]
    services: []
    archive:
      - { id: review, title: r, opened: \"2026-11-20\", released: \"2026-11-22\", services: [{ port: 41005, id: x, kind: reserved }] }
";

#[test]
fn history_finds_by_port_across_projects() {
    let reg = doc(HISTORY, "").registry().unwrap();
    let hits = search(&reg, &Query::Port(41005));
    let found: Vec<(&str, &str)> = hits
        .iter()
        .map(|h| match &h.entry {
            HistoryEntry::Archived(a) => (h.project.as_str(), a.id.as_str()),
            HistoryEntry::Note(n) => (h.project.as_str(), n.note.as_str()),
        })
        .collect();
    // Newest first, across projects.
    assert_eq!(found, vec![("blog", "review"), ("shop", "demo")]);
    // The archived activity keeps what is needed to bring it back.
    let HistoryEntry::Archived(demo) = &hits[1].entry else {
        panic!()
    };
    assert_eq!(
        demo.services[0].kind,
        ServiceKind::Process {
            cmd: vec!["npx".into(), "serve".into(), "slides".into()],
            cwd: Some("./slides".into())
        }
    );
    // A port inside a range in a note.
    let hits = search(&reg, &Query::Port(41008));
    assert_eq!(hits.len(), 1);
    assert!(matches!(&hits[0].entry, HistoryEntry::Note(n) if n.date == "2026-09-01"));
    assert!(search(&reg, &Query::Port(41006)).is_empty());
}

#[test]
fn history_by_project_and_since() {
    let reg = doc(HISTORY, "").registry().unwrap();
    assert_eq!(search(&reg, &Query::Project("shop".into())).len(), 2);
    let since = search(&reg, &Query::Since("2026-10-02".into()));
    assert_eq!(since.len(), 2, "{since:?}");
    assert!(since
        .iter()
        .all(|h| !matches!(&h.entry, HistoryEntry::Note(_))));
    let _ = ServiceKey::new("a", "b");
}

// ── add and release ──────────────────────────────────────────────────────────

use porter::registry::book::{add_service, release, AddError, ReleaseError};
use porter::registry::model::Service;

fn booked() -> RegistryDoc {
    let mut d = doc(SHOP, "");
    book(
        &mut d,
        "shop",
        "stand",
        2,
        Some("a stand".into()),
        "2026-11-27",
        &nothing_listens,
    )
    .unwrap();
    d
}

fn web(port: u16) -> Service {
    Service {
        port,
        id: "stand-web".into(),
        title: None,
        kind: ServiceKind::Process {
            cmd: vec!["npm".into(), "run".into(), "dev".into()],
            cwd: Some("./web".into()),
        },
        env: Default::default(),
        health: None,
        outside_block: None,
    }
}

#[test]
fn add_replaces_the_placeholder_in_place() {
    let mut d = booked();
    add_service(&mut d, "shop", "stand", web(41002), false).unwrap();
    let reg = d.registry().unwrap();
    let services = &reg.projects[0].activities[0].services;
    assert_eq!(services[0], web(41002), "same position as the placeholder");
    assert_eq!(services[1].id, "port-41003");
    let text = d.text();
    assert!(text.contains("          - { port: 41002, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: ./web }\n          - { port: 41003, id: port-41003, kind: reserved }\n"), "{text}");
}

#[test]
fn add_rejects_port_outside_activity() {
    let mut d = booked();
    let before = d.text();
    assert_eq!(
        add_service(&mut d, "shop", "stand", web(41004), false),
        Err(AddError::PortOutsideActivity {
            port: 41004,
            ports: vec![41002, 41003]
        })
    );
    // A port of the project, but not of this activity.
    assert!(matches!(
        add_service(&mut d, "shop", "stand", web(41000), false),
        Err(AddError::PortOutsideActivity { .. })
    ));
    add_service(&mut d, "shop", "stand", web(41002), false).unwrap();
    let mut second = web(41002);
    second.id = "again".into();
    assert_eq!(
        add_service(&mut d, "shop", "stand", second, false),
        Err(AddError::PortInUse {
            port: 41002,
            service: "stand-web".into()
        })
    );
    assert_eq!(
        add_service(&mut d, "shop", "nope", web(41002), false),
        Err(AddError::NoActivity {
            project: "shop".into(),
            activity: "nope".into()
        })
    );
    let _ = before;
}

#[test]
fn release_refuses_while_port_listening() {
    let _ports = live_ports();
    // Any holder counts: here a plain socket on 127.0.0.1, not started by Porter.
    // Only test ports (7722-7725) are booked: 7720 and 7721 are taken by
    // the project's own services, so nothing depends on what runs there.
    let project = "  - id: shop\n    title: Shop\n    blocks: [7720]\n    services:\n      - { port: 7720, id: web, kind: reserved }\n      - { port: 7721, id: api, kind: reserved }\n";
    let mut d = RegistryDoc::parse(&format!(
        "version: 2\nallocation:\n  block_size: 10\n  first_block: 7600\nprojects:\n{project}"
    ))
    .unwrap();
    let ports = book(&mut d, "shop", "stand", 4, None, "2026-11-27", &|_| false).unwrap();
    assert_eq!(ports, vec![7722, 7723, 7724, 7725]);
    let before = d.text();
    let listener = TcpListener::bind(("127.0.0.1", 7724)).unwrap();
    assert_eq!(
        release(
            &mut d,
            "shop",
            "stand",
            "2026-11-28",
            &porter::net::is_listening
        ),
        Err(ReleaseError::Listening(vec![7724]))
    );
    assert_eq!(d.text(), before);
    drop(listener);
    release(
        &mut d,
        "shop",
        "stand",
        "2026-11-28",
        &porter::net::is_listening,
    )
    .unwrap();
    assert_eq!(d.registry().unwrap().projects[0].archive[0].id, "stand");
}

#[test]
fn release_moves_whole_activity_with_cmd_cwd() {
    let mut d = booked();
    add_service(&mut d, "shop", "stand", web(41002), false).unwrap();
    let ports = release(&mut d, "shop", "stand", "2026-11-28", &nothing_listens).unwrap();
    assert_eq!(ports, vec![41002, 41003]);
    let reg = d.registry().unwrap();
    let shop = &reg.projects[0];
    assert!(shop.activities.is_empty());
    let archived = &shop.archive[0];
    assert_eq!(
        (archived.id.as_str(), archived.released.as_deref()),
        ("stand", Some("2026-11-28"))
    );
    assert_eq!(
        archived.services[0],
        web(41002),
        "cmd and cwd kept, so the activity can be brought back"
    );
    assert_eq!(archived.services.len(), 2);
    assert_eq!(
        release(&mut d, "shop", "stand", "2026-11-28", &nothing_listens),
        Err(ReleaseError::NoActivity {
            project: "shop".into(),
            activity: "stand".into()
        })
    );
}

// ── review round 1 (2026-11-27) ──────────────────────────────────────────────

#[test]
fn history_skips_dates_and_version_numbers() {
    let notes = "  - id: shop\n    title: Shop\n    blocks: [41000]\n    services: []\n    notes:\n      - { date: \"2026-09-01\", note: \"released on 2025-03-04, v2.3000\" }\n      - { date: \"2026-09-02\", note: \"41007—41009 were demo stands\" }\n";
    let reg = doc(notes, "").registry().unwrap();
    for port in [3, 2025, 3000, 2, 4] {
        assert!(
            search(&reg, &Query::Port(port)).is_empty(),
            "{port} matched a date or a version"
        );
    }
    // An em dash is a range too.
    assert_eq!(search(&reg, &Query::Port(41008)).len(), 1);
}

#[test]
fn book_probes_a_block_in_parallel() {
    let mut d = doc(SHOP, "");
    let slow = |_: u16| {
        std::thread::sleep(std::time::Duration::from_millis(200));
        false
    };
    let started = std::time::Instant::now();
    let ports = book(&mut d, "shop", "stand", 8, None, "2026-11-27", &slow).unwrap();
    let took = started.elapsed();
    assert_eq!(ports, (41002..=41009).collect::<Vec<_>>());
    // One after the other this is 8 x 200 ms; in parallel about one probe.
    assert!(
        took < std::time::Duration::from_millis(800),
        "took {took:?}"
    );
}

#[test]
fn a_new_block_without_a_usable_port_is_not_kept() {
    // shop's block is full; 41010 is the next block, but everything in it is
    // listening, so the ports come from 41020 and only 41020 is added.
    let full = "  - id: shop\n    title: Shop\n    blocks: [41000]\n    services:\n".to_string()
        + &(41000..41010)
            .map(|p| format!("      - {{ port: {p}, id: s{p}, kind: reserved }}\n"))
            .collect::<String>();
    let mut d = doc(&full, "");
    let busy = |port: u16| (41010..41020).contains(&port);
    let ports = book(&mut d, "shop", "stand", 2, None, "2026-11-27", &busy).unwrap();
    assert_eq!(ports, vec![41020, 41021]);
    assert_eq!(d.registry().unwrap().projects[0].blocks, vec![41000, 41020]);
}
