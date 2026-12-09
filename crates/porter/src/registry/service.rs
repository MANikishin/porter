//! `porter service <project>/<service>`: how one of a project's own services
//! starts (POR-47). `porter add` does the same for an activity's booked port;
//! this is its counterpart for the permanent services `porter adopt` records
//! as `reserved`, so nobody has to edit the YAML by hand (spec §6).

use super::doc::{EditError, RegistryDoc};
use super::model::{Project, Service, ServiceKey, ServiceKind};

/// One `porter service` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub project: String,
    /// The service's id now.
    pub id: String,
    /// `--port`: required for a new service, else it must be the service's.
    pub port: Option<u16>,
    /// `--id`: a new id, for a `reserved` service that has no log yet.
    pub new_id: Option<String>,
    /// `--replace`: write over a service that already says how it starts.
    pub replace: bool,
    /// The description; its `port` and `id` are set here.
    pub service: Service,
    /// Ids among `id` and `new_id` that have a log in the project: the
    /// daemon started a service under them (now, or an earlier one).
    pub logged: Vec<String>,
}

/// What the call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A new service in the project.
    Created,
    /// A `reserved` service now says how it starts.
    Described,
    /// A described service, written over with `--replace`.
    Replaced,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub outcome: Outcome,
    /// The service as written.
    pub service: Service,
    /// The id before `--id`, when it changed.
    pub renamed_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    NoProject(String),
    /// The id is a service of this open activity: `porter add` describes it.
    InActivity {
        activity: String,
    },
    /// A new service needs `--port`.
    NeedsPort,
    /// `--port` differs from the existing service's port.
    PortDiffers {
        port: u16,
    },
    /// The service already says how it starts and `--replace` is missing.
    Described(Box<Service>),
    /// `--id` for a service that is not in the registry.
    RenameMissing,
    /// `--id` for a service that already says how it starts.
    RenameDescribed,
    /// `--id` for a service the daemon has started: its log is under the id.
    RenameHasLog,
    /// The id is a service or an open activity of the project already.
    IdTaken(String),
    /// A new id (a new service, or `--id`) that has a log: an earlier
    /// service had it, and the new one would inherit its log.
    IdHasLog(String),
    /// A new service's port is booked by another entry (its key, and the
    /// activity when it is one's).
    PortBooked {
        port: u16,
        holder: String,
        activity: Option<String>,
    },
    Edit(EditError),
}

impl From<EditError> for ServiceError {
    fn from(e: EditError) -> Self {
        ServiceError::Edit(e)
    }
}

/// Ids in use in `p`: its services, its open activities and their services
/// (they share one namespace, rule `service-id-duplicate`).
fn taken(p: &Project, id: &str) -> bool {
    p.services.iter().any(|s| s.id == id)
        || p.activities
            .iter()
            .any(|a| a.id == id || a.services.iter().any(|s| s.id == id))
}

/// Who books `port` already: any project's service or open activity's
/// service. Named here, because the registry's rule would name whichever
/// entry comes first in the file, possibly the new one.
fn booked(projects: &[Project], port: u16) -> Option<ServiceError> {
    projects.iter().find_map(|p| {
        let own = p.services.iter().map(|s| (s, None));
        let open = p
            .activities
            .iter()
            .flat_map(|a| a.services.iter().map(move |s| (s, Some(a.id.clone()))));
        own.chain(open)
            .find(|(s, _)| s.port == port)
            .map(|(s, activity)| ServiceError::PortBooked {
                port,
                holder: ServiceKey::new(&p.id, &s.id).0,
                activity,
            })
    })
}

/// Writes the service into `doc`. On an error `doc` is unchanged.
pub fn describe(doc: &mut RegistryDoc, req: Request) -> Result<Done, ServiceError> {
    let reg = doc
        .registry()
        .map_err(|e| EditError::Internal(format!("{e:?}")))?;
    let p = reg
        .projects
        .iter()
        .find(|p| p.id == req.project)
        .ok_or_else(|| ServiceError::NoProject(req.project.clone()))?;
    if let Some(a) = p
        .activities
        .iter()
        .find(|a| a.services.iter().any(|s| s.id == req.id))
    {
        return Err(ServiceError::InActivity {
            activity: a.id.clone(),
        });
    }
    let mut service = req.service;
    let Some(current) = p.services.iter().find(|s| s.id == req.id) else {
        if req.new_id.is_some() {
            return Err(ServiceError::RenameMissing);
        }
        if taken(p, &req.id) {
            return Err(ServiceError::IdTaken(req.id));
        }
        let port = req.port.ok_or(ServiceError::NeedsPort)?;
        if req.logged.contains(&req.id) {
            return Err(ServiceError::IdHasLog(req.id));
        }
        if let Some(err) = booked(&reg.projects, port) {
            return Err(err);
        }
        service.port = port;
        service.id = req.id;
        doc.add_service_to_project(&req.project, service.clone())?;
        return Ok(Done {
            outcome: Outcome::Created,
            service,
            renamed_from: None,
        });
    };
    if req.port.is_some_and(|port| port != current.port) {
        return Err(ServiceError::PortDiffers { port: current.port });
    }
    let reserved = current.kind == ServiceKind::Reserved;
    if !reserved && !req.replace {
        return Err(ServiceError::Described(Box::new(current.clone())));
    }
    let mut renamed_from = None;
    service.id = req.id.clone();
    if let Some(new_id) = req.new_id.filter(|n| *n != req.id) {
        if !reserved {
            return Err(ServiceError::RenameDescribed);
        }
        if req.logged.contains(&req.id) {
            return Err(ServiceError::RenameHasLog);
        }
        if taken(p, &new_id) {
            return Err(ServiceError::IdTaken(new_id));
        }
        if req.logged.contains(&new_id) {
            return Err(ServiceError::IdHasLog(new_id));
        }
        service.id = new_id;
        renamed_from = Some(req.id.clone());
    }
    service.port = current.port;
    // Naming and the reason for a port outside the blocks are not part of
    // how a service starts: they stay unless given.
    if service.title.is_none() {
        service.title = current.title.clone();
    }
    if service.outside_block.is_none() {
        service.outside_block = current.outside_block.clone();
    }
    doc.replace_service(&ServiceKey::new(&req.project, &req.id), service.clone())?;
    Ok(Done {
        outcome: if reserved {
            Outcome::Described
        } else {
            Outcome::Replaced
        },
        service,
        renamed_from,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const TEXT: &str = "version: 2
allocation:
  block_size: 10
  first_block: 7600
projects:
  - id: shop
    title: Shop
    blocks: [7600]
    services:
      - { port: 7601, id: node, kind: reserved }
      - { port: 7602, id: web, title: Web, kind: process, cmd: [npm, run, dev] }
      - { port: 7608, id: old, kind: reserved, outside_block: kept }
    activities:
      - id: stand
        title: stand
        opened: \"2026-12-01\"
        services:
          - { port: 7603, id: port-7603, kind: reserved }
          - { port: 7604, id: stand-web, kind: process, cmd: [npm, start] }
";

    fn doc() -> RegistryDoc {
        RegistryDoc::parse(TEXT).unwrap()
    }

    fn process(cmd: &[&str]) -> Service {
        Service {
            port: 0,
            id: String::new(),
            title: None,
            kind: ServiceKind::Process {
                cmd: cmd.iter().map(|s| s.to_string()).collect(),
                cwd: None,
            },
            env: BTreeMap::new(),
            health: None,
            outside_block: None,
        }
    }

    fn req(id: &str) -> Request {
        Request {
            project: "shop".into(),
            id: id.into(),
            port: None,
            new_id: None,
            replace: false,
            service: process(&["pnpm", "dev"]),
            logged: Vec::new(),
        }
    }

    fn service(d: &RegistryDoc, id: &str) -> Option<Service> {
        let reg = d.registry().unwrap();
        let p = reg.projects.into_iter().find(|p| p.id == "shop").unwrap();
        p.services.into_iter().find(|s| s.id == id)
    }

    #[test]
    fn a_reserved_service_is_described_in_place() {
        let mut d = doc();
        let done = describe(&mut d, req("node")).unwrap();
        assert_eq!(done.outcome, Outcome::Described);
        let s = service(&d, "node").unwrap();
        assert_eq!(s.port, 7601);
        assert_eq!(s.kind, process(&["pnpm", "dev"]).kind);
        // Same place in the list: before `web`.
        let text = d.text();
        assert!(text.find("id: node").unwrap() < text.find("id: web").unwrap());
        // The same port given explicitly is fine.
        let mut d = doc();
        let r = Request {
            port: Some(7601),
            ..req("node")
        };
        assert!(describe(&mut d, r).is_ok());
    }

    #[test]
    fn a_new_service_needs_a_port_and_joins_the_project() {
        let mut d = doc();
        assert_eq!(describe(&mut d, req("api")), Err(ServiceError::NeedsPort));
        assert_eq!(d.text(), TEXT);
        let r = Request {
            port: Some(7605),
            ..req("api")
        };
        let done = describe(&mut d, r).unwrap();
        assert_eq!(done.outcome, Outcome::Created);
        assert_eq!(service(&d, "api").unwrap().port, 7605);
    }

    #[test]
    fn a_described_service_needs_replace() {
        let mut d = doc();
        let Err(ServiceError::Described(current)) = describe(&mut d, req("web")) else {
            panic!()
        };
        assert_eq!(current.kind, process(&["npm", "run", "dev"]).kind);
        assert_eq!(d.text(), TEXT);
        let r = Request {
            replace: true,
            ..req("web")
        };
        assert_eq!(describe(&mut d, r).unwrap().outcome, Outcome::Replaced);
        let s = service(&d, "web").unwrap();
        assert_eq!(s.kind, process(&["pnpm", "dev"]).kind);
        // The title is naming, not how it starts: kept.
        assert_eq!(s.title.as_deref(), Some("Web"));
    }

    #[test]
    fn the_port_of_an_existing_service_stays() {
        let mut d = doc();
        let r = Request {
            port: Some(7605),
            ..req("node")
        };
        assert_eq!(
            describe(&mut d, r),
            Err(ServiceError::PortDiffers { port: 7601 })
        );
        assert_eq!(d.text(), TEXT);
        // outside_block is kept.
        describe(&mut d, req("old")).unwrap();
        assert_eq!(
            service(&d, "old").unwrap().outside_block.as_deref(),
            Some("kept")
        );
    }

    #[test]
    fn an_activity_service_belongs_to_add() {
        let mut d = doc();
        for id in ["port-7603", "stand-web"] {
            assert_eq!(
                describe(&mut d, req(id)),
                Err(ServiceError::InActivity {
                    activity: "stand".into()
                }),
                "{id}"
            );
        }
        // An activity's own id is taken for a new service.
        let r = Request {
            port: Some(7605),
            ..req("stand")
        };
        assert_eq!(
            describe(&mut d, r),
            Err(ServiceError::IdTaken("stand".into()))
        );
        assert_eq!(d.text(), TEXT);
    }

    #[test]
    fn an_unknown_project_is_refused() {
        let mut d = doc();
        let r = Request {
            project: "nope".into(),
            ..req("node")
        };
        assert_eq!(
            describe(&mut d, r),
            Err(ServiceError::NoProject("nope".into()))
        );
    }

    #[test]
    fn an_anchor_other_entries_use_is_refused_by_service_and_add() {
        // `node` defines &t, `web` uses it: replacing `node` would break `web`.
        let text = TEXT
            .replace(
                "{ port: 7601, id: node, kind: reserved }",
                "{ port: 7601, id: node, title: &t Node, kind: reserved }",
            )
            .replace("id: web, title: Web,", "id: web, title: *t,")
            .replace(
                "{ port: 7603, id: port-7603, kind: reserved }",
                "{ port: 7603, id: port-7603, title: &p Placeholder, kind: reserved }",
            )
            .replace("id: stand-web, kind:", "id: stand-web, title: *p, kind:");
        let mut d = RegistryDoc::parse(&text).unwrap();
        let want = EditError::Unsupported(crate::strings::registry::anchor_used_elsewhere("t"));
        assert_eq!(describe(&mut d, req("node")), Err(ServiceError::Edit(want)));
        let mut add = process(&["npm", "start"]);
        add.port = 7603;
        add.id = "stand-api".into();
        assert_eq!(
            crate::registry::book::add_service(&mut d, "shop", "stand", add, false),
            Err(crate::registry::book::AddError::Edit(
                EditError::Unsupported(crate::strings::registry::anchor_used_elsewhere("p"))
            ))
        );
        assert_eq!(d.text(), text);
        // An anchor used only inside the entry itself is fine.
        let own = TEXT.replace(
            "{ port: 7601, id: node, kind: reserved }",
            "{ port: 7601, id: node, title: &n Node, kind: reserved }",
        );
        let mut d = RegistryDoc::parse(&own).unwrap();
        assert!(describe(&mut d, req("node")).is_ok());
    }

    #[test]
    fn a_new_id_with_an_old_log_is_refused_by_service_and_add() {
        let mut d = doc();
        // A new service under an id an earlier service had.
        let r = Request {
            port: Some(7605),
            logged: vec!["api".into()],
            ..req("api")
        };
        assert_eq!(
            describe(&mut d, r),
            Err(ServiceError::IdHasLog("api".into()))
        );
        // A rename to it.
        let r = Request {
            new_id: Some("api".into()),
            logged: vec!["api".into()],
            ..req("node")
        };
        assert_eq!(
            describe(&mut d, r),
            Err(ServiceError::IdHasLog("api".into()))
        );
        let mut add = process(&["npm", "start"]);
        add.port = 7603;
        add.id = "api".into();
        assert_eq!(
            crate::registry::book::add_service(&mut d, "shop", "stand", add, true),
            Err(crate::registry::book::AddError::IdHasLog("api".into()))
        );
        assert_eq!(d.text(), TEXT);
    }

    #[test]
    fn a_new_service_on_a_booked_port_names_the_real_holder() {
        let two = format!(
            "{TEXT}  - id: other\n    title: Other\n    blocks: [7610]\n    services:\n      - {{ port: 7611, id: api, kind: reserved }}\n"
        );
        for (port, holder, activity) in [
            (7603, "shop/port-7603", Some("stand")),
            (7604, "shop/stand-web", Some("stand")),
            (7602, "shop/web", None),
            (7611, "other/api", None),
        ] {
            let mut d = RegistryDoc::parse(&two).unwrap();
            let r = Request {
                port: Some(port),
                ..req("fresh")
            };
            assert_eq!(
                describe(&mut d, r),
                Err(ServiceError::PortBooked {
                    port,
                    holder: holder.into(),
                    activity: activity.map(String::from),
                }),
                "{port}"
            );
            assert_eq!(d.text(), two);
        }
    }

    #[test]
    fn id_renames_only_a_reserved_service_without_a_log() {
        let rename = |id: &str, new: &str| Request {
            new_id: Some(new.into()),
            ..req(id)
        };
        let mut d = doc();
        let done = describe(&mut d, rename("node", "app")).unwrap();
        assert_eq!(done.renamed_from.as_deref(), Some("node"));
        assert!(service(&d, "node").is_none());
        assert_eq!(service(&d, "app").unwrap().port, 7601);

        let mut d = doc();
        for (r, e) in [
            (
                Request {
                    replace: true,
                    ..rename("web", "app")
                },
                ServiceError::RenameDescribed,
            ),
            (
                Request {
                    logged: vec!["node".into()],
                    ..rename("node", "app")
                },
                ServiceError::RenameHasLog,
            ),
            (rename("node", "web"), ServiceError::IdTaken("web".into())),
            (
                rename("node", "stand"),
                ServiceError::IdTaken("stand".into()),
            ),
            (
                Request {
                    port: Some(7605),
                    ..rename("api", "app")
                },
                ServiceError::RenameMissing,
            ),
        ] {
            assert_eq!(describe(&mut d, r.clone()), Err(e), "{r:?}");
        }
        assert_eq!(d.text(), TEXT);
        // `--id` equal to the id is no rename.
        let done = describe(&mut d, rename("node", "node")).unwrap();
        assert_eq!(done.renamed_from, None);
    }
}
