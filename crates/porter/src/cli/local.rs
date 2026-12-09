//! Commands that read the registry in-process and never need the daemon
//! (spec §4, §6): `check`, `list`, `migrate`, and the registry commands
//! `book`, `add`, `release`, `history`, `adopt`.

use std::io::{self, Write};
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::paths::PorterPaths;
use crate::registry::check::{check as run_rules, Finding};
use crate::registry::migrate::{self, MigrateError};
use crate::registry::model::{
    Activity, DockerTarget, Project, Registry, Service, ServiceKey, ServiceKind,
};
use crate::registry::parse::{parse_all, parse_v1_json, LineIndex, ParseError};
use crate::strings::cli as msg;
use crate::ExitCode;

/// The registry text, or the exit code and message for why there is none.
fn read_registry(
    explicit: Option<PathBuf>,
    err: &mut dyn Write,
) -> Result<(PathBuf, String), ExitCode> {
    let (path, named) = match explicit {
        Some(p) => (p, true),
        None => match PorterPaths::from_env() {
            Ok(paths) => (paths.registry, false),
            Err(e) => {
                let _ = writeln!(err, "{e}");
                return Err(ExitCode::from(&e));
            }
        },
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok((path, text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if named {
                let _ = writeln!(err, "{}", msg::no_file(path.display()));
            } else {
                let _ = writeln!(
                    err,
                    "{}\n{}",
                    msg::NO_REGISTRY,
                    msg::looked_for(path.display())
                );
            }
            Err(ExitCode::NoRegistry)
        }
        Err(e) => {
            let _ = writeln!(err, "{}", msg::cannot_read(path.display(), e));
            Err(ExitCode::User)
        }
    }
}

fn finding_json(f: &Finding, index: &LineIndex) -> Value {
    json!({ "rule": f.rule, "message": f.message, "path": f.path, "line": index.line(&f.path) })
}

fn parse_error_json(e: &ParseError) -> Value {
    json!({ "rule": msg::SCHEMA_RULE, "message": e.message, "path": null, "line": e.line })
}

/// `porter check [file] [--json]`: 0 valid (warnings allowed), 1 invalid,
/// 2 no file.
pub fn check(
    file: Option<PathBuf>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let (path, text) = match read_registry(file, err) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let shown = path.display();
    let (reg, index) = match parse_all(&text) {
        Ok(parsed) => parsed,
        Err(errors) => {
            if json {
                let errors: Vec<Value> = errors.iter().map(parse_error_json).collect();
                let doc = json!({ "file": path, "valid": false, "errors": errors, "warnings": [] });
                let _ = writeln!(out, "{doc:#}");
            } else {
                for e in &errors {
                    let _ = writeln!(
                        out,
                        "{}",
                        msg::line(&shown, e.line, msg::ERROR, msg::SCHEMA_RULE, &e.message)
                    );
                }
                let _ = writeln!(out, "{}", msg::check_invalid(errors.len(), 0));
            }
            return ExitCode::User;
        }
    };
    let report = run_rules(&reg);
    let projects = reg.projects.len();
    let services = reg.services().count();
    let valid = report.errors.is_empty();
    if json {
        let doc = json!({
            "file": path,
            "valid": valid,
            "errors": report.errors.iter().map(|f| finding_json(f, &index)).collect::<Vec<_>>(),
            "warnings": report.warnings.iter().map(|f| finding_json(f, &index)).collect::<Vec<_>>(),
            "projects": projects,
            "services": services,
        });
        let _ = writeln!(out, "{doc:#}");
    } else {
        let mut lines: Vec<(usize, &str, &Finding)> = report
            .errors
            .iter()
            .map(|f| (index.line(&f.path), msg::ERROR, f))
            .chain(
                report
                    .warnings
                    .iter()
                    .map(|f| (index.line(&f.path), msg::WARNING, f)),
            )
            .collect();
        lines.sort_by_key(|(line, _, _)| *line);
        for (line, level, f) in lines {
            let _ = writeln!(
                out,
                "{}",
                msg::line(&shown, line, level, f.rule, &f.message)
            );
        }
        let summary = if valid {
            msg::check_ok(projects, services, report.warnings.len())
        } else {
            msg::check_invalid(report.errors.len(), report.warnings.len())
        };
        let _ = writeln!(out, "{summary}");
    }
    if valid {
        ExitCode::Ok
    } else {
        ExitCode::User
    }
}

/// `porter list [project] [--json]`: what the registry books, not what runs.
/// Archived activities are left out (`porter history` shows them). A registry
/// with rule errors is still listed, with a note on stderr.
pub fn list(
    project: Option<&str>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let (path, text) = match read_registry(None, err) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let reg = match parse_all(&text) {
        Ok((reg, _)) => reg,
        Err(errors) => {
            for e in &errors {
                let _ = writeln!(
                    err,
                    "{}",
                    msg::line(
                        path.display(),
                        e.line,
                        msg::ERROR,
                        msg::SCHEMA_RULE,
                        &e.message
                    )
                );
            }
            return ExitCode::User;
        }
    };
    let projects: Vec<&Project> = match project {
        Some(id) => match reg.projects.iter().find(|p| p.id == id) {
            Some(p) => vec![p],
            None => {
                let _ = writeln!(err, "{}", msg::no_project(id));
                return ExitCode::User;
            }
        },
        None => reg.projects.iter().collect(),
    };
    let errors = run_rules(&reg).errors.len();
    if errors > 0 {
        let _ = writeln!(err, "{}", msg::list_has_errors(errors));
    }
    if json {
        let doc =
            json!({ "projects": projects.iter().map(|p| project_json(p)).collect::<Vec<_>>() });
        let _ = writeln!(out, "{doc:#}");
    } else {
        print_list(&reg, &projects, out);
    }
    ExitCode::Ok
}

fn service_json(project: &str, s: &Service) -> Value {
    let mut v = json!({
        "key": ServiceKey::new(project, &s.id).0,
        "port": s.port,
        "id": s.id,
        "title": s.title,
        "kind": s.kind.name(),
        "outside_block": s.outside_block,
        "health": s.health.as_ref().map(|h| h.http.clone()),
        "env": s.env,
    });
    match &s.kind {
        ServiceKind::Process { cmd, cwd } => {
            v["cmd"] = json!(cmd);
            v["cwd"] = json!(cwd);
        }
        ServiceKind::Docker(DockerTarget::Container(name)) => v["container"] = json!(name),
        ServiceKind::Docker(DockerTarget::Compose { file, service }) => {
            v["compose"] = json!({ "file": file, "service": service });
        }
        ServiceKind::Reserved => {}
    }
    v
}

fn activity_json(project: &str, a: &Activity) -> Value {
    json!({
        "id": a.id,
        "title": a.title,
        "opened": a.opened,
        "services": a.services.iter().map(|s| service_json(project, s)).collect::<Vec<_>>(),
    })
}

fn project_json(p: &Project) -> Value {
    json!({
        "id": p.id,
        "title": p.title,
        "path": p.path,
        "blocks": p.blocks,
        "services": p.services.iter().map(|s| service_json(&p.id, s)).collect::<Vec<_>>(),
        "activities": p.activities.iter().map(|a| activity_json(&p.id, a)).collect::<Vec<_>>(),
    })
}

/// What a service runs, in one line.
fn describe(s: &Service) -> String {
    match &s.kind {
        ServiceKind::Process { cmd, .. } => cmd.join(" "),
        ServiceKind::Docker(DockerTarget::Container(name)) => name.clone(),
        ServiceKind::Docker(DockerTarget::Compose { file, service }) => format!("{file} {service}"),
        ServiceKind::Reserved => s.title.clone().unwrap_or_default(),
    }
}

fn print_list(reg: &Registry, projects: &[&Project], out: &mut dyn Write) {
    if projects.is_empty() {
        let _ = writeln!(out, "{}", msg::NO_PROJECTS);
        return;
    }
    let size = u32::from(reg.allocation.block_size);
    // One key width for the whole listing, so the columns line up under each
    // other across projects and activities.
    let width = projects
        .iter()
        .flat_map(|p| {
            p.services
                .iter()
                .chain(p.activities.iter().flat_map(|a| a.services.iter()))
                .map(move |s| p.id.len() + 1 + s.id.len())
        })
        .max()
        .unwrap_or(0);
    for (n, p) in projects.iter().enumerate() {
        if n > 0 {
            let _ = writeln!(out);
        }
        let ranges = p
            .blocks
            .iter()
            .map(|b| format!("{b}–{}", u32::from(*b) + size - 1))
            .collect::<Vec<_>>()
            .join(", ");
        let mut head = vec![p.id.clone(), p.title.clone(), msg::blocks(&ranges)];
        head.extend(p.path.clone());
        let _ = writeln!(out, "{}", head.join("  "));
        // Activity services sit one level (two spaces) deeper; their key
        // column is two narrower, so kind and command still line up.
        let row = |depth: usize, s: &Service| {
            let key = ServiceKey::new(&p.id, &s.id).0;
            let indent = "  ".repeat(depth);
            let width = width + 2 * (2 - depth);
            format!(
                "{indent}{:>5}  {key:<width$}  {:<8}  {}",
                s.port,
                s.kind.name(),
                describe(s)
            )
            .trim_end()
            .to_string()
        };
        for s in &p.services {
            let _ = writeln!(out, "{}", row(1, s));
        }
        for a in &p.activities {
            let _ = writeln!(out, "  {}", msg::activity(&a.id, &a.opened, &a.title));
            for s in &a.services {
                let _ = writeln!(out, "{}", row(2, s));
            }
        }
    }
}

// ── book, add, release, history, adopt (T4) ──────────────────────────────────

use crate::registry::adopt::{self, AdoptError, Found};
use crate::registry::book::{self as booking, AddError, BookError, ReleaseError};
use crate::registry::doc::EditError;
use crate::registry::history::{self, HistoryEntry, Query};
use crate::registry::writer::{self, WriteError};
use crate::strings::registry as rmsg;

/// The paths, or the exit code after printing why there are none.
fn paths(err: &mut dyn Write) -> Result<PorterPaths, ExitCode> {
    PorterPaths::from_env().map_err(|e| {
        let _ = writeln!(err, "{e}");
        ExitCode::from(&e)
    })
}

/// Prints why a write did not happen and returns the exit code: no registry
/// is 2 with the hint (Review Focus 2), everything else 1.
fn write_failed(e: WriteError, paths: &PorterPaths, err: &mut dyn Write) -> ExitCode {
    match e {
        WriteError::Io(io) if io.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(
                err,
                "{}\n{}",
                msg::NO_REGISTRY,
                msg::looked_for(paths.registry.display())
            );
            ExitCode::NoRegistry
        }
        WriteError::Invalid(report) => {
            for f in &report.errors {
                let _ = writeln!(err, "{}", msg::finding_line(msg::ERROR, f.rule, &f.message));
            }
            let _ = writeln!(err, "{}", rmsg::write_invalid(report.errors.len()));
            ExitCode::User
        }
        other => {
            let _ = writeln!(err, "{other}");
            ExitCode::User
        }
    }
}

fn edit_error(e: &EditError, err: &mut dyn Write) -> ExitCode {
    let _ = writeln!(err, "{e}");
    ExitCode::User
}

fn print_json(out: &mut dyn Write, value: &Value) {
    let _ = writeln!(out, "{value:#}");
}

/// `porter book <project> <activity> --ports N [--title T]` (spec §5.4).
pub fn book(
    project: &str,
    activity: &str,
    n: usize,
    title: Option<String>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let paths = match paths(err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let today = crate::clock::today();
    let result = writer::edit(&paths, |doc| {
        let before = blocks_of(doc, project);
        let booked = booking::book(
            doc,
            project,
            activity,
            n,
            title.clone(),
            &today,
            &crate::net::is_listening,
        );
        Ok(booked.map(|ports| {
            let added: Vec<u16> = blocks_of(doc, project)
                .into_iter()
                .filter(|b| !before.contains(b))
                .collect();
            (ports, added)
        }))
    });
    let (ports, added) = match result {
        Ok(Ok(done)) => done,
        Ok(Err(e)) => return book_error(&e, err),
        Err(e) => return write_failed(e, &paths, err),
    };
    if json {
        print_json(
            out,
            &json!({ "project": project, "activity": activity, "ports": ports, "blocks_added": added, "opened": today }),
        );
    } else {
        let _ = writeln!(
            out,
            "{}",
            msg::booked(&format!("{project}/{activity}"), &join(&ports))
        );
        if !added.is_empty() {
            let _ = writeln!(out, "{}", msg::blocks_added(&join(&added)));
        }
    }
    ExitCode::Ok
}

fn blocks_of(doc: &crate::registry::doc::RegistryDoc, project: &str) -> Vec<u16> {
    doc.registry()
        .ok()
        .and_then(|r| r.projects.into_iter().find(|p| p.id == project))
        .map(|p| p.blocks)
        .unwrap_or_default()
}

fn join(ports: &[u16]) -> String {
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn book_error(e: &BookError, err: &mut dyn Write) -> ExitCode {
    let text = match e {
        BookError::NoProject(id) => rmsg::edit_no_project(id),
        BookError::ActivityExists { project, activity } => msg::activity_exists(project, activity),
        BookError::BadCount => msg::PORTS_AT_LEAST_ONE.into(),
        BookError::NoFreePorts { wanted } => msg::no_free_ports(*wanted),
        BookError::Edit(e) => return edit_error(e, err),
    };
    let _ = writeln!(err, "{text}");
    ExitCode::User
}

/// `porter add <project> <activity> <service-id> --port N … (-- <cmd>… | --container | --compose --service)`.
pub fn add(
    project: &str,
    activity: &str,
    service: Service,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let paths = match paths(err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let before = current_warnings(&paths);
    let log =
        crate::daemon::supervisor::log_path(&paths.logs, &ServiceKey::new(project, &service.id).0);
    let id_has_log = log.exists();
    let result = writer::edit(&paths, |doc| {
        Ok(booking::add_service(
            doc,
            project,
            activity,
            service.clone(),
            id_has_log,
        ))
    });
    match result {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            let text = match &e {
                AddError::NoProject(id) => rmsg::edit_no_project(id),
                AddError::NoActivity { project, activity } => {
                    rmsg::edit_no_activity(project, activity)
                }
                AddError::PortOutsideActivity { port, ports } => {
                    msg::port_outside_activity(*port, activity, &join(ports))
                }
                AddError::PortInUse { port, service } => msg::port_in_use(*port, service),
                AddError::IdHasLog(id) => {
                    msg::id_has_log(&ServiceKey::new(project, id).0, log.display())
                }
                AddError::Edit(e) => return edit_error(e, err),
            };
            let _ = writeln!(err, "{text}");
            return ExitCode::User;
        }
        Err(e) => return write_failed(e, &paths, err),
    }
    let warnings = new_warnings(&before, &paths);
    if json {
        print_json(
            out,
            &json!({ "project": project, "activity": activity, "service": service_json(project, &service), "warnings": warnings_json(&warnings) }),
        );
    } else {
        let key = ServiceKey::new(project, &service.id);
        let _ = writeln!(out, "{}", msg::added(&key.0, service.port, activity));
        print_warnings(out, &warnings);
    }
    ExitCode::Ok
}

/// How `s` starts, in a line: the command and its folder, or the container.
fn how_it_starts(s: &Service) -> String {
    match &s.kind {
        ServiceKind::Process { cmd, cwd } => msg::starts_with(&cmd.join(" "), cwd.as_deref()),
        ServiceKind::Docker(DockerTarget::Container(name)) => msg::starts_container(name),
        ServiceKind::Docker(DockerTarget::Compose { file, service }) => {
            msg::starts_compose(service, file)
        }
        ServiceKind::Reserved => msg::STARTS_NOTHING.into(),
    }
}

/// `porter service <project>/<service> … (-- <cmd>… | --container | --compose --service)`:
/// how one of a project's own services starts (POR-47).
pub fn service(
    mut req: crate::registry::service::Request,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use crate::registry::service::{describe, Outcome, ServiceError};

    let paths = match paths(err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let key = ServiceKey::new(&req.project, &req.id);
    let log_of = |id: &str| {
        crate::daemon::supervisor::log_path(&paths.logs, &ServiceKey::new(&req.project, id).0)
    };
    let log = log_of(&req.id);
    req.logged = [Some(req.id.clone()), req.new_id.clone()]
        .into_iter()
        .flatten()
        .filter(|id| log_of(id).exists())
        .collect();
    let (project, id) = (req.project.clone(), req.id.clone());
    let before = current_warnings(&paths);
    let result = writer::edit(&paths, |doc| Ok(describe(doc, req.clone())));
    let done = match result {
        Ok(Ok(done)) => done,
        Ok(Err(e)) => {
            let text = match &e {
                ServiceError::NoProject(p) => rmsg::edit_no_project(p),
                ServiceError::InActivity { activity } => {
                    msg::service_in_activity(&key.0, &project, activity, &id)
                }
                ServiceError::NeedsPort => msg::service_needs_port(&key.0),
                ServiceError::PortDiffers { port } => msg::service_port_differs(&key.0, *port),
                ServiceError::Described(current) => {
                    msg::service_described(&key.0, &how_it_starts(current))
                }
                ServiceError::RenameMissing => msg::rename_missing(&key.0),
                ServiceError::RenameDescribed => msg::rename_described(&key.0),
                ServiceError::RenameHasLog => msg::rename_has_log(&key.0, log.display()),
                ServiceError::IdTaken(taken) => rmsg::service_id_duplicate(taken, &project),
                ServiceError::IdHasLog(new) => {
                    msg::id_has_log(&ServiceKey::new(&project, new).0, log_of(new).display())
                }
                ServiceError::PortBooked {
                    port,
                    holder,
                    activity,
                } => msg::port_booked_by(*port, holder, activity.as_deref()),
                ServiceError::Edit(e) => return edit_error(e, err),
            };
            let _ = writeln!(err, "{text}");
            return ExitCode::User;
        }
        Err(e) => return write_failed(e, &paths, err),
    };
    let warnings = new_warnings(&before, &paths);
    let outcome = match done.outcome {
        Outcome::Created => "created",
        Outcome::Described => "described",
        Outcome::Replaced => "replaced",
    };
    let new_key = ServiceKey::new(&project, &done.service.id);
    if json {
        print_json(
            out,
            &json!({
                "project": project,
                "service": service_json(&project, &done.service),
                "outcome": outcome,
                "renamed_from": done.renamed_from.as_ref().map(|old| ServiceKey::new(&project, old).0),
                "warnings": warnings_json(&warnings),
            }),
        );
    } else {
        if done.renamed_from.is_some() {
            let _ = writeln!(out, "{}", msg::renamed(&key.0, &new_key.0));
        }
        let how = how_it_starts(&done.service);
        let line = match done.outcome {
            Outcome::Created => msg::service_created(&new_key.0, done.service.port, &how),
            Outcome::Described => msg::service_now(&new_key.0, done.service.port, &how),
            Outcome::Replaced => msg::service_replaced(&new_key.0, done.service.port, &how),
        };
        let _ = writeln!(out, "{line}");
        print_warnings(out, &warnings);
        let _ = writeln!(out, "{}", msg::start_it(&new_key.0));
    }
    ExitCode::Ok
}

/// `porter release <project> <activity>`.
pub fn release(
    project: &str,
    activity: &str,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let paths = match paths(err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let today = crate::clock::today();
    let result = writer::edit(&paths, |doc| {
        Ok(booking::release(
            doc,
            project,
            activity,
            &today,
            &crate::net::is_listening,
        ))
    });
    let ports = match result {
        Ok(Ok(ports)) => ports,
        Ok(Err(e)) => {
            let text = match &e {
                ReleaseError::NoProject(id) => rmsg::edit_no_project(id),
                ReleaseError::NoActivity { project, activity } => {
                    rmsg::edit_no_activity(project, activity)
                }
                ReleaseError::Listening(ports) => msg::release_listening(&join(ports)),
                ReleaseError::Edit(e) => return edit_error(e, err),
            };
            let _ = writeln!(err, "{text}");
            return ExitCode::User;
        }
        Err(e) => return write_failed(e, &paths, err),
    };
    if json {
        print_json(
            out,
            &json!({ "project": project, "activity": activity, "ports": ports, "released": today }),
        );
    } else {
        let _ = writeln!(
            out,
            "{}",
            msg::released(&format!("{project}/{activity}"), &join(&ports))
        );
    }
    ExitCode::Ok
}

/// `porter history <port> | --project P | --since DATE`.
pub fn history(query: &Query, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let (path, text) = match read_registry(None, err) {
        Ok(found) => found,
        Err(code) => return code,
    };
    let reg = match parse_all(&text) {
        Ok((reg, _)) => reg,
        Err(errors) => {
            for e in &errors {
                let _ = writeln!(
                    err,
                    "{}",
                    msg::line(
                        path.display(),
                        e.line,
                        msg::ERROR,
                        msg::SCHEMA_RULE,
                        &e.message
                    )
                );
            }
            return ExitCode::User;
        }
    };
    let hits = history::search(&reg, query);
    if json {
        let hits: Vec<Value> = hits
            .iter()
            .map(|h| match &h.entry {
                HistoryEntry::Archived(a) => json!({
                    "project": h.project,
                    "date": h.date(),
                    "kind": "archived",
                    "activity": {
                        "id": a.id, "title": a.title, "opened": a.opened, "released": a.released,
                        "services": a.services.iter().map(|s| service_json(&h.project, s)).collect::<Vec<_>>(),
                    },
                }),
                HistoryEntry::Note(n) => json!({ "project": h.project, "date": h.date(), "kind": "note", "note": n.note }),
            })
            .collect();
        print_json(out, &json!({ "hits": hits }));
        return ExitCode::Ok;
    }
    if hits.is_empty() {
        let _ = writeln!(out, "{}", msg::NOTHING_IN_HISTORY);
    }
    for h in &hits {
        match &h.entry {
            HistoryEntry::Archived(a) => {
                let _ = writeln!(
                    out,
                    "{}",
                    msg::history_archived(h.date(), &h.project, &a.id, &a.title, &a.opened)
                );
                for s in &a.services {
                    let _ = writeln!(
                        out,
                        "    {:>5}  {:<20}  {:<8}  {}",
                        s.port,
                        s.id,
                        s.kind.name(),
                        describe(s)
                    );
                }
            }
            HistoryEntry::Note(n) => {
                let _ = writeln!(out, "{}", msg::history_note(h.date(), &h.project, &n.note));
            }
        }
    }
    ExitCode::Ok
}

/// `porter adopt <path> [--id ID] [--title T] [--skip-port N]...` (spec
/// §5.5). On a first run the registry is created — only once everything
/// that can refuse the adopt has been checked, and removed again if the
/// write still fails, so a refused adopt leaves no registry behind.
pub fn adopt(
    path: &std::path::Path,
    id: Option<String>,
    title: Option<String>,
    skip: &[u16],
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let paths = match paths(err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let Ok(folder) = std::fs::canonicalize(path) else {
        let _ = writeln!(err, "{}", msg::no_folder(path.display()));
        return ExitCode::User;
    };
    let home = std::env::home_dir().and_then(|h| std::fs::canonicalize(h).ok());
    let shown = shown_path(&folder, home.as_deref());
    let refused = |e: &AdoptError, err: &mut dyn Write| -> ExitCode {
        let text = match e {
            AdoptError::BadId(id) => msg::bad_project_id(id),
            AdoptError::PathTaken { project } => msg::already_adopted(&shown, project),
            AdoptError::IdTaken(id) => msg::project_id_taken(id),
            AdoptError::PortTaken { port, project } => msg::port_booked_elsewhere(*port, project),
            AdoptError::NoFreeBlock => msg::NO_FREE_BLOCK.into(),
            AdoptError::Edit(e) => return edit_error(e, err),
        };
        let _ = writeln!(err, "{text}");
        ExitCode::User
    };
    // Everything that can refuse comes before the registry is created.
    if let Err(e) = adopt::choose_id(id.as_deref(), &shown) {
        return refused(&e, err);
    }
    let known = known_projects(&paths, home.as_deref());
    if let Some((project, _)) = known.projects.iter().find(|(_, p)| p == &folder) {
        return refused(
            &AdoptError::PathTaken {
                project: project.clone(),
            },
            err,
        );
    }
    let listening = match listening_in(&known, &folder, home.as_deref()) {
        Ok(found) => found
            .into_iter()
            .filter(|(f, _)| !skip.contains(&f.port))
            .collect::<Vec<_>>(),
        Err(e) => {
            let _ = writeln!(err, "{}", msg::discovery_failed(&e));
            return ExitCode::User;
        }
    };
    let found: Vec<Found> = listening.iter().map(|(f, _)| f.clone()).collect();
    let before = current_warnings(&paths);
    let created = match writer::create(&paths, &adopt::new_registry_text()) {
        Ok(created) => created,
        Err(e) => return write_failed(e, &paths, err),
    };
    let result = writer::edit(&paths, |doc| {
        Ok(adopt::adopt(
            doc,
            &shown,
            id.as_deref(),
            title.as_deref(),
            &found,
        ))
    });
    let outcome = match result {
        Ok(Ok(project)) => Ok(project),
        Ok(Err(e)) => Err(refused(&e, err)),
        Err(e) => Err(write_failed(e, &paths, err)),
    };
    let project = match outcome {
        Ok(project) => project,
        Err(code) => {
            if created {
                let _ = std::fs::remove_file(&paths.registry);
            }
            return code;
        }
    };
    let warnings = new_warnings(&before, &paths);
    // What listens on each adopted port, as observed: a hint for
    // `porter service`, never written (POR-47: the process on the port is
    // often not the command that was typed, `node …/vite` for `npm run dev`).
    let pids: Vec<u32> = listening.iter().map(|(_, pid)| *pid).collect();
    let lines: std::collections::BTreeMap<u32, Vec<String>> =
        crate::daemon::discovery::process::command_lines(&pids)
            .into_iter()
            .map(|(pid, cmd)| (pid, mask_secrets(&cmd)))
            .collect();
    let observed: Vec<(&Service, Option<&Vec<String>>)> = project
        .services
        .iter()
        .map(|s| {
            let pid = listening
                .iter()
                .find(|(f, _)| f.port == s.port)
                .map(|(_, p)| p);
            (s, pid.and_then(|p| lines.get(p)))
        })
        .collect();
    if json {
        let listening: Vec<Value> = observed
            .iter()
            .map(|(s, cmd)| json!({ "key": ServiceKey::new(&project.id, &s.id).0, "port": s.port, "cmd": cmd }))
            .collect();
        print_json(
            out,
            &json!({ "project": project_json(&project), "created_registry": created, "listening": listening, "warnings": warnings_json(&warnings) }),
        );
    } else {
        if created {
            let _ = writeln!(out, "{}", msg::registry_created(paths.registry.display()));
        }
        let ports: Vec<String> = project
            .services
            .iter()
            .map(|s| format!("{} {}", s.port, s.id))
            .collect();
        let _ = writeln!(
            out,
            "{}",
            msg::adopted(&project.id, &join(&project.blocks), &ports.join(", "))
        );
        print_warnings(out, &warnings);
        if !observed.is_empty() {
            let _ = writeln!(out, "{}", msg::ADOPT_NEXT);
            for (s, cmd) in &observed {
                let key = ServiceKey::new(&project.id, &s.id);
                let now = cmd.map(|c| c.join(" "));
                let _ = writeln!(out, "{}", msg::adopt_hint(&key.0, now.as_deref()));
            }
        }
    }
    ExitCode::Ok
}

/// The registry's warnings now (none without a registry).
fn current_warnings(paths: &PorterPaths) -> Vec<Finding> {
    std::fs::read_to_string(&paths.registry)
        .ok()
        .and_then(|t| parse_all(&t).ok())
        .map(|(reg, _)| run_rules(&reg).warnings)
        .unwrap_or_default()
}

/// Warnings the last write brought in: those not present `before` it.
fn new_warnings(before: &[Finding], paths: &PorterPaths) -> Vec<Finding> {
    current_warnings(paths)
        .into_iter()
        .filter(|w| {
            !before
                .iter()
                .any(|b| b.rule == w.rule && b.message == w.message)
        })
        .collect()
}

fn warnings_json(warnings: &[Finding]) -> Vec<Value> {
    warnings
        .iter()
        .map(|f| json!({ "rule": f.rule, "message": f.message, "path": f.path }))
        .collect()
}

fn print_warnings(out: &mut dyn Write, warnings: &[Finding]) {
    for w in warnings {
        let _ = writeln!(
            out,
            "{}",
            msg::finding_line(msg::WARNING, w.rule, &w.message)
        );
    }
}

/// The registry's projects by canonical path, and its system paths, for
/// classification and for "is this folder registered already".
struct Known {
    projects: Vec<(String, PathBuf)>,
    system_paths: Vec<PathBuf>,
}

fn known_projects(paths: &PorterPaths, home: Option<&std::path::Path>) -> Known {
    let mut known = Known {
        projects: Vec::new(),
        system_paths: Vec::new(),
    };
    let Some((reg, _)) = std::fs::read_to_string(&paths.registry)
        .ok()
        .and_then(|t| parse_all(&t).ok())
    else {
        return known;
    };
    for p in &reg.projects {
        if let Some(path) = p
            .path
            .as_deref()
            .and_then(|s| crate::registry::rules::expand_home(s, home))
        {
            if let Ok(canon) = std::fs::canonicalize(path) {
                known.projects.push((p.id.clone(), canon));
            }
        }
    }
    known.system_paths = reg
        .settings
        .system_paths
        .iter()
        .filter_map(|s| std::fs::canonicalize(s).ok())
        .collect();
    known
}

/// `~/rel/path` with `/` when `folder` is under `home`, else the folder as
/// the OS shows it (without Windows' `\\?\` prefix).
fn shown_path(folder: &std::path::Path, home: Option<&std::path::Path>) -> String {
    if let Some(rest) = home.and_then(|h| folder.strip_prefix(h).ok()) {
        let parts: Vec<String> = rest
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        return if parts.is_empty() {
            "~".into()
        } else {
            format!("~/{}", parts.join("/"))
        };
    }
    let text = folder.display().to_string();
    text.strip_prefix(r"\\?\").map(String::from).unwrap_or(text)
}

/// Ports whose owner works inside `folder` (T6 discovery and classification,
/// canonical paths), with the owners' names. The registry's other projects
/// take part, so a project nested inside keeps its own ports.
fn listening_in(
    known: &Known,
    folder: &std::path::Path,
    home: Option<&std::path::Path>,
) -> Result<Vec<(Found, u32)>, String> {
    use crate::daemon::classify::{classify, Class};
    use crate::daemon::discovery::Discovery;

    let home = home.map(std::path::Path::to_path_buf).unwrap_or_default();
    const NEW: &str = "\u{0}adopt";
    let mut projects: Vec<(String, PathBuf)> = vec![(NEW.to_string(), folder.to_path_buf())];
    projects.extend(known.projects.iter().cloned());
    let system_paths = &known.system_paths;
    let mut discovery = Discovery::new().map_err(|e| e.to_string())?;
    let (listeners, table) = discovery.refresh();
    if let Some(e) = discovery.last_error() {
        return Err(e.to_string());
    }
    let mut found = Vec::new();
    for l in &listeners {
        let Some(process) = table.get(l.pid) else {
            continue;
        };
        if classify(process, &projects, system_paths, &home) == Class::Project(NEW.to_string()) {
            found.push((
                Found {
                    port: l.port,
                    name: process.name.clone(),
                },
                l.pid,
            ));
        }
    }
    Ok(found)
}

/// `porter migrate <v1-file> [--json]` (spec §5.7): writes a new v2 registry
/// at the registry path (`~/.porter/registry.yaml`, `PORTER_HOME`,
/// `PORTER_REGISTRY`) and leaves the v1 file alone. 0 written; 1 the v1 file
/// is invalid, the result breaks a rule, or the target exists; 2 the v1 file
/// is not found. There is no default v1 path: v0.1's was a personal one.
pub fn migrate(
    file: Option<PathBuf>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use crate::strings::migrate as mig;

    let Some(file) = file else {
        let help = crate::strings::help::command("migrate").unwrap_or_default();
        let _ = writeln!(err, "{}", msg::bad_arguments(mig::NEEDS_FILE, &help));
        return ExitCode::User;
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(err, "{}", msg::no_file(file.display()));
            return ExitCode::NoRegistry;
        }
        Err(e) => {
            let _ = writeln!(err, "{}", msg::cannot_read(file.display(), e));
            return ExitCode::User;
        }
    };
    let paths = match PorterPaths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(&e);
        }
    };
    let target = paths.registry.clone();
    if target.exists() {
        let _ = writeln!(err, "{}", mig::target_exists(target.display()));
        return ExitCode::User;
    }
    let source = file.display().to_string();
    let migrated = match migrate::migrate(&text, &source, &migrate::today_utc()) {
        Ok(m) => m,
        Err(MigrateError::V1Invalid(errors)) => {
            for e in &errors {
                let _ = writeln!(
                    err,
                    "{}",
                    msg::line(&source, e.line, msg::ERROR, msg::SCHEMA_RULE, &e.message)
                );
            }
            let _ = writeln!(err, "{}", mig::v1_invalid(errors.len()));
            return ExitCode::User;
        }
        Err(MigrateError::SchemaInvalid(errors)) => {
            for e in &errors {
                let _ = writeln!(
                    err,
                    "{}",
                    msg::line(&source, e.line, msg::ERROR, msg::SCHEMA_RULE, &e.message)
                );
            }
            let _ = writeln!(err, "{}", mig::v2_schema_invalid(errors.len()));
            return ExitCode::User;
        }
        Err(MigrateError::ResultInvalid { errors, .. }) => {
            // The pointers are the same in v1 and v2 for every rule: show v1 lines.
            let index = parse_v1_json(&text).map(|v1| v1.index).unwrap_or_default();
            for f in &errors {
                let line = index.line(&f.path);
                let _ = writeln!(
                    err,
                    "{}",
                    msg::line(&source, line, msg::ERROR, f.rule, &f.message)
                );
            }
            let _ = writeln!(err, "{}", mig::result_invalid(errors.len()));
            return ExitCode::User;
        }
        Err(MigrateError::Internal(detail)) => {
            let _ = writeln!(err, "{}", mig::internal(detail));
            return ExitCode::User;
        }
    };
    // The one writer (POR-30): under `registry.lock`, a temp file renamed
    // into place, never over a registry that exists by then.
    let message = match writer::create(&paths, &migrated.text) {
        Ok(true) => None,
        Ok(false) => Some(mig::target_exists(target.display())),
        Err(WriteError::Io(e)) => Some(mig::cannot_write(target.display(), e)),
        Err(e) => Some(e.to_string()),
    };
    if let Some(message) = message {
        let _ = writeln!(err, "{message}");
        return ExitCode::User;
    }
    let projects = migrated.registry.projects.len();
    let services = migrated.registry.services().count();
    let notes = migrated.notes();
    if json {
        let doc = json!({
            "source": source,
            "target": target,
            "projects": projects,
            "services": services,
            "notes": notes,
        });
        let _ = writeln!(out, "{doc:#}");
    } else {
        let _ = writeln!(
            out,
            "{}",
            mig::done(target.display(), projects, services, notes)
        );
    }
    ExitCode::Ok
}

/// Words of an option or variable name that mark its value as a secret.
const SECRET_WORDS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "key",
    "auth",
    "credential",
];

fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|w| name.contains(w))
}

/// A command line with what may be a secret replaced by `***`, before
/// `porter adopt` prints it: the value of an option whose name holds a
/// secret word (`--token=…`, `--token …`), a `KEY=value` word whose key
/// does, and the user part of a URL (`postgres://user:pass@host`).
pub(crate) fn mask_secrets(cmd: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(cmd.len());
    let mut mask_next = false;
    for word in cmd {
        if std::mem::take(&mut mask_next) {
            out.push("***".to_string());
            continue;
        }
        let mut word = word.clone();
        if let Some((name, _)) = word.split_once('=') {
            if secret_name(name) {
                word = format!("{name}=***");
            }
        } else if word.starts_with('-') && secret_name(word.trim_start_matches('-')) {
            mask_next = true;
        }
        out.push(mask_url_user(&word));
    }
    out
}

/// `scheme://user:pass@host…` → `scheme://***@host…`, anywhere in `word`.
fn mask_url_user(word: &str) -> String {
    let Some(scheme_end) = word.find("://") else {
        return word.to_string();
    };
    let rest_start = scheme_end + 3;
    let rest = &word[rest_start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..authority_end].rfind('@') {
        Some(at) => format!("{}***{}", &word[..rest_start], &rest[at..]),
        None => word.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn secrets_in_a_command_line_are_masked() {
        for (line, want) in [
            ("node app --token abc", "node app --token ***"),
            (
                "node app --token=abc --port 7601",
                "node app --token=*** --port 7601",
            ),
            (
                "app --api-key k --db-password=p",
                "app --api-key *** --db-password=***",
            ),
            ("app --Auth x", "app --Auth ***"),
            (
                "env API_TOKEN=abc PORT=7601 node",
                "env API_TOKEN=*** PORT=7601 node",
            ),
            (
                "app postgres://u:p@h:5432/db",
                "app postgres://***@h:5432/db",
            ),
            (
                "app --db=postgres://u:p@h/db",
                "app --db=postgres://***@h/db",
            ),
            (
                "git https://tok@example.com/x",
                "git https://***@example.com/x",
            ),
            (
                "node node_modules/.bin/vite --port 7601",
                "node node_modules/.bin/vite --port 7601",
            ),
            ("app https://example.com/a@b", "app https://example.com/a@b"),
        ] {
            assert_eq!(mask_secrets(&words(line)).join(" "), want, "{line}");
        }
    }
}
