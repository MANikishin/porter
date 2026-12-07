//! `porter adopt`: the pure core (listeners injected) and the text of a new
//! registry. The live path through discovery is in `tests/cli_registry.rs`.

use porter::registry::adopt::{adopt, new_registry_text, AdoptError, Found};
use porter::registry::check::check_with;
use porter::registry::doc::RegistryDoc;
use porter::registry::model::ServiceKind;

const HEAD: &str = "version: 2\nallocation:\n  block_size: 10\n  first_block: 41000\n";

fn doc(rest: &str) -> RegistryDoc {
    RegistryDoc::parse(&format!("{HEAD}{rest}")).unwrap()
}

fn found(port: u16, name: &str) -> Found {
    Found {
        port,
        name: name.into(),
    }
}

#[test]
fn adopt_registers_listening_ports_and_warns_on_avoid() {
    let mut d = doc("avoid:\n  - { ports: [41003], reason: a tool grabs it }\nprojects:\n  - { id: other, title: Other, blocks: [41010], services: [] }\n");
    let project = adopt(
        &mut d,
        "~/code/Demo App",
        None,
        None,
        &[found(41003, "node"), found(41001, "Python")],
    )
    .unwrap();
    assert_eq!(project.id, "demo-app");
    assert_eq!(project.title, "Demo App");
    assert_eq!(project.path.as_deref(), Some("~/code/Demo App"));
    assert_eq!(project.blocks, vec![41000]);
    let services: Vec<(u16, &str)> = project
        .services
        .iter()
        .map(|s| (s.port, s.id.as_str()))
        .collect();
    assert_eq!(services, vec![(41001, "python"), (41003, "node")]);
    assert!(project
        .services
        .iter()
        .all(|s| s.kind == ServiceKind::Reserved));
    let reg = d.registry().unwrap();
    assert_eq!(reg.projects[1], project);
    // An avoid port in use is only a warning (spec §5.5).
    let report = check_with(&reg, &|_| true, None);
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        report.warnings.iter().map(|f| f.rule).collect::<Vec<_>>(),
        ["port-in-avoid"]
    );
}

#[test]
fn adopt_rounds_ports_down_to_blocks() {
    let mut d = doc("projects: []\n");
    let project = adopt(
        &mut d,
        "/srv/web",
        Some("web"),
        Some("Web"),
        &[
            found(5173, "vite"),
            found(3000, "node"),
            found(3001, "node"),
        ],
    )
    .unwrap();
    assert_eq!(project.blocks, vec![3000, 5170]);
    let ids: Vec<&str> = project.services.iter().map(|s| s.id.as_str()).collect();
    // Two processes of one name: the second is told apart by its port.
    assert_eq!(ids, ["node", "node-3001", "vite"]);
}

#[test]
fn adopt_with_nothing_listening_gets_the_next_free_block() {
    let mut d = doc("projects:\n  - { id: other, title: Other, blocks: [41000], services: [] }\n");
    let project = adopt(&mut d, "~/code/quiet", None, None, &[]).unwrap();
    assert_eq!(project.blocks, vec![41010]);
    assert!(project.services.is_empty());
}

#[test]
fn adopt_refuses_known_paths_and_ids() {
    let mut d = doc("projects:\n  - { id: demo, title: Demo, path: ~/code/demo, blocks: [41000], services: [] }\n");
    let before = d.text();
    assert_eq!(
        adopt(&mut d, "~/code/demo", None, None, &[]),
        Err(AdoptError::PathTaken {
            project: "demo".into()
        })
    );
    assert_eq!(
        adopt(&mut d, "~/elsewhere/demo", None, None, &[]),
        Err(AdoptError::IdTaken("demo".into()))
    );
    assert_eq!(
        adopt(&mut d, "~/code/x", Some("Not An Id"), None, &[]),
        Err(AdoptError::BadId("Not An Id".into()))
    );
    assert_eq!(
        adopt(&mut d, "~/code/!!!", None, None, &[]),
        Err(AdoptError::BadId("!!!".into()))
    );
    assert_eq!(d.text(), before);
}

#[test]
fn new_registry_starts_outside_the_ephemeral_range_and_avoids_porter() {
    let text = new_registry_text();
    let d = RegistryDoc::parse(&text).unwrap();
    let reg = d.registry().unwrap();
    assert_eq!(
        (reg.allocation.block_size, reg.allocation.first_block),
        (10, 7600)
    );
    let avoid: Vec<u16> = reg.avoid.iter().flat_map(|a| a.ports.clone()).collect();
    for port in (7720..=7729).chain([5000, 7000]) {
        assert!(avoid.contains(&port), "{port} not in avoid");
    }
    assert!(reg.projects.is_empty());
    assert!(text.contains(porter::identity::SCHEMA_URL));
}

#[test]
fn adopt_rounds_to_the_allocation_grid() {
    // The grid starts at 41005: port 41012 belongs to block 41005, not 41010.
    let mut d = RegistryDoc::parse(
        "version: 2\nallocation:\n  block_size: 10\n  first_block: 41005\nprojects: []\n",
    )
    .unwrap();
    let project = adopt(
        &mut d,
        "/srv/grid",
        None,
        None,
        &[found(41012, "node"), found(3001, "node")],
    )
    .unwrap();
    assert_eq!(project.blocks, vec![2995, 41005]);
}

#[test]
fn adopt_refuses_ports_booked_by_another_project() {
    let mut d = doc("projects:\n  - { id: other, title: Other, blocks: [3000], services: [] }\n");
    let before = d.text();
    assert_eq!(
        adopt(
            &mut d,
            "~/code/web",
            None,
            None,
            &[found(3001, "node"), found(5173, "vite")]
        ),
        Err(AdoptError::PortTaken {
            port: 3001,
            project: "other".into()
        })
    );
    assert_eq!(d.text(), before);
    // A port another project's service uses outside its blocks counts too.
    let mut d = doc("projects:\n  - { id: other, title: Other, blocks: [41000], services: [{ port: 5173, id: v, kind: reserved, outside_block: legacy }] }\n");
    assert_eq!(
        adopt(&mut d, "~/code/web", None, None, &[found(5173, "vite")]),
        Err(AdoptError::PortTaken {
            port: 5173,
            project: "other".into()
        })
    );
}
