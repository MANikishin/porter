//! `porter migrate <v1-file>`: a v1 registry (`schema/port-registry.v1.json`)
//! → a new v2 file (spec §5.7). The one command that writes a whole new file
//! instead of patching one (spec §5.6).
//!
//! - Every project and service is kept as it is, in the same order.
//! - `history` becomes `notes`; v1's project `booked` date, which v2 has no
//!   field for, becomes the first note ("blocks … booked").
//! - Nothing is guessed: no service is moved into an activity.
//! - The v1 file is not touched.
//!
//! The v1 text is read the same way as v2 (js-yaml scalar rules) and checked
//! against the v1 schema; the v2 text is rendered by `registry::doc` in its
//! canonical form, read back, compared with the intended model and checked
//! against the v2 rules before anything is written.

use serde_json::{json, Value};

use super::check::{check, Finding};
use super::doc::{quoted, scalar, RegistryDoc};
use super::model::Registry;
use std::collections::BTreeMap;

use super::parse::{
    parse, parse_v1_json, pointer_segment, registry_from_json, validate_v2, ParseError,
};
use crate::identity;
use crate::strings::migrate as msg;

/// The v2 text and what it holds.
#[derive(Debug, Clone)]
pub struct Migrated {
    pub text: String,
    pub registry: Registry,
}

impl Migrated {
    /// Notes written, booked dates included.
    pub fn notes(&self) -> usize {
        self.registry.projects.iter().map(|p| p.notes.len()).sum()
    }
}

/// Why there is no v2 text.
#[derive(Debug, Clone)]
pub enum MigrateError {
    /// The file is not a valid v1 registry; every error with its line.
    V1Invalid(Vec<ParseError>),
    /// A valid v1 registry that v2's schema does not allow (a `block_size`
    /// above v2's limit, for one); every error with its line in the v1 file.
    SchemaInvalid(Vec<ParseError>),
    /// The v2 result breaks a rule (a port booked twice, for one): v0.1's
    /// `check` would have said so too. `text` is what would have been written.
    ResultInvalid { errors: Vec<Finding>, text: String },
    /// The rendered text did not read back as the intended registry: a bug.
    Internal(String),
}

/// Converts the v1 text. `source` is the v1 path as the user gave it and
/// `today` the date (`YYYY-MM-DD`); both go into the header comment only.
pub fn migrate(v1_text: &str, source: &str, today: &str) -> Result<Migrated, MigrateError> {
    let v1 = parse_v1_json(v1_text).map_err(MigrateError::V1Invalid)?;
    let v2 = to_v2(&v1.value, &v1.ran);
    // The pointers of v1 and v2 are the same for everything v2 checks, so
    // the errors point at the v1 file's lines.
    let schema_errors = validate_v2(&v2, &v1.index);
    if !schema_errors.is_empty() {
        return Err(MigrateError::SchemaInvalid(schema_errors));
    }
    let intended = registry_from_json(&v2).map_err(|e| MigrateError::Internal(e.message))?;

    let mut doc = RegistryDoc::parse(&top_level(&intended, source, today)).map_err(|errors| {
        let lines: Vec<String> = errors
            .iter()
            .map(|e| format!("line {}: {}", e.line, e.message))
            .collect();
        MigrateError::Internal(lines.join("; "))
    })?;
    for project in &intended.projects {
        doc.add_project(project.clone())
            .map_err(|e| MigrateError::Internal(e.to_string()))?;
    }
    let text = doc.text();

    let written = parse(&text).map_err(|e| MigrateError::Internal(e.message))?;
    if written != intended {
        return Err(MigrateError::Internal(msg::NOT_INTENDED.into()));
    }
    let report = check(&written);
    if !report.errors.is_empty() {
        return Err(MigrateError::ResultInvalid {
            errors: report.errors,
            text,
        });
    }
    Ok(Migrated {
        text,
        registry: written,
    })
}

/// v1 JSON → v2 JSON: `version: 2`, `history` → `notes`, `booked` → a note,
/// and every plain `cmd` item and `env` value replaced by the text v0.1 ran
/// for it (`ran`, by pointer): v0.1 turned `0755` into 755, `0o17` into 15
/// and `1e21` into "1e+21", and the migrated service must run the same.
fn to_v2(v1: &Value, ran: &BTreeMap<String, String>) -> Value {
    let mut out = v1.as_object().cloned().unwrap_or_default();
    out.insert("version".into(), json!(2));
    if let Some(Value::Array(projects)) = out.get_mut("projects") {
        for (i, project) in projects.iter_mut().enumerate() {
            let Some(p) = project.as_object_mut() else {
                continue;
            };
            if let Some(Value::Array(services)) = p.get_mut("services") {
                for (j, service) in services.iter_mut().enumerate() {
                    keep_what_v01_ran(service, &format!("/projects/{i}/services/{j}"), ran);
                }
            }
            let mut notes = Vec::new();
            if let Some(Value::String(date)) = p.remove("booked") {
                let blocks: Vec<String> = p
                    .get("blocks")
                    .and_then(Value::as_array)
                    .map(|b| b.iter().map(|v| v.to_string()).collect())
                    .unwrap_or_default();
                notes.push(json!({ "date": date, "note": msg::booked_note(&blocks.join(", ")) }));
            }
            if let Some(Value::Array(history)) = p.remove("history") {
                notes.extend(history);
            }
            if !notes.is_empty() {
                p.insert("notes".into(), Value::Array(notes));
            }
        }
    }
    Value::Object(out)
}

/// `cmd` items and `env` values of one service as the text v0.1 ran.
fn keep_what_v01_ran(service: &mut Value, at: &str, ran: &BTreeMap<String, String>) {
    if let Some(Value::Array(cmd)) = service.get_mut("cmd") {
        for (k, item) in cmd.iter_mut().enumerate() {
            if let Some(text) = ran.get(&format!("{at}/cmd/{k}")) {
                *item = Value::String(text.clone());
            }
        }
    }
    if let Some(Value::Object(env)) = service.get_mut("env") {
        for (key, value) in env.iter_mut() {
            if let Some(text) = ran.get(&format!("{at}/env/{}", pointer_segment(key))) {
                *value = Value::String(text.clone());
            }
        }
    }
}

/// Everything above the projects, which `RegistryDoc::add_project` renders.
fn top_level(reg: &Registry, source: &str, today: &str) -> String {
    let mut text = format!(
        "# yaml-language-server: $schema={}\n# {}\nversion: 2\nallocation:\n  block_size: {}\n  first_block: {}\n",
        identity::SCHEMA_URL,
        msg::header(source, today),
        reg.allocation.block_size,
        reg.allocation.first_block,
    );
    if !reg.avoid.is_empty() {
        text.push_str("avoid:\n");
        for a in &reg.avoid {
            let ports: Vec<String> = a.ports.iter().map(u16::to_string).collect();
            text.push_str(&format!("  - ports: [{}]\n", ports.join(", ")));
            text.push_str(&format!("    reason: {}\n", scalar(&a.reason, false)));
            if let Some(checked) = &a.checked {
                text.push_str(&format!("    checked: {}\n", quoted(checked)));
            }
        }
    }
    text.push_str("projects: []\n");
    text
}

/// Today's date in UTC as `YYYY-MM-DD`, for the header comment.
pub fn today_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    civil_date((secs / 86_400) as i64)
}

/// Days since 1970-01-01 → `YYYY-MM-DD` (Howard Hinnant's civil-from-days).
fn civil_date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::civil_date;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(59), "1970-03-01");
        assert_eq!(civil_date(11_016), "2000-02-29");
        assert_eq!(civil_date(20_784), "2026-11-27");
        assert_eq!(civil_date(-1), "1969-12-31");
    }
}
