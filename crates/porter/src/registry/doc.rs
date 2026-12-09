//! `RegistryDoc`: the registry text with typed edits that keep everything
//! they do not touch (spec §5.6).
//!
//! There is no re-serialiser. Each edit builds a fresh span tree of the text
//! (the same `saphyr-parser` events `parse` reads), finds the node it changes
//! and patches the text at that node's byte span: a scalar is replaced in
//! place, an item or key is inserted or cut as whole lines (block style) or as
//! a `, item` inside the brackets (flow style). Inserted nodes are written in
//! canonical form at the indentation of their neighbours. Comments, blank lines
//! and the style of every other node stay byte for byte.
//!
//! The text is kept with LF line ends; a CRLF file is written back as CRLF,
//! and a byte-order mark is kept.

use std::fmt;

use saphyr_parser::{Event, Parser, ScalarStyle};

use super::model::{
    Activity, DockerTarget, Note, Project, Registry, Service, ServiceKey, ServiceKind,
};
use super::parse::{parse_all, plain_reads_as_text, ParseError};
use crate::strings::registry as msg;

/// Why an edit could not be applied to the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NoProject(String),
    NoActivity {
        project: String,
        activity: String,
    },
    NoService(String),
    /// A value the registry cannot hold (an empty title).
    EmptyValue(&'static str),
    /// A layout the writer does not edit (named in the message); the file is
    /// left as it is and can be edited by hand.
    Unsupported(String),
    /// An edit produced text that is not YAML, or not the intended change: a
    /// bug in the writer. The document is left as it was before that edit.
    Internal(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            EditError::NoProject(id) => msg::edit_no_project(id),
            EditError::NoActivity { project, activity } => msg::edit_no_activity(project, activity),
            EditError::NoService(key) => msg::edit_no_service(key),
            EditError::EmptyValue(field) => msg::edit_empty_value(field),
            EditError::Unsupported(what) => msg::edit_unsupported(what),
            EditError::Internal(detail) => msg::edit_internal(detail),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for EditError {}

/// A registry file being edited. Created from text that `parse` accepts.
#[derive(Debug, Clone)]
pub struct RegistryDoc {
    /// No byte-order mark; LF line ends when the file was all CRLF (written
    /// back as CRLF), otherwise the file's own bytes.
    text: String,
    crlf: bool,
    bom: bool,
}

// ── span tree ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Kind {
    Scalar(String),
    Seq(Vec<Node>),
    Map(Vec<(Node, Node)>),
}

/// A node and its bytes in the (LF) text. For a block collection `end` is the
/// end of its last descendant: the parser's own end marker points at the next
/// token, past comments and blank lines that are not the node's.
#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    flow: bool,
    start: usize,
    end: usize,
}

impl Node {
    fn entries(&self) -> &[(Node, Node)] {
        match &self.kind {
            Kind::Map(e) => e,
            _ => &[],
        }
    }
    fn items(&self) -> &[Node] {
        match &self.kind {
            Kind::Seq(i) => i,
            _ => &[],
        }
    }
    fn scalar(&self) -> Option<&str> {
        match &self.kind {
            Kind::Scalar(s) => Some(s),
            _ => None,
        }
    }
    fn get(&self, key: &str) -> Option<(&Node, &Node)> {
        self.entries()
            .iter()
            .find(|(k, _)| k.scalar() == Some(key))
            .map(|(k, v)| (k, v))
    }
    fn id(&self) -> Option<&str> {
        self.get("id").and_then(|(_, v)| v.scalar())
    }
}

/// Past `&anchor` and `!tag` tokens (and the blanks after them) at `pos`.
fn skip_properties(text: &str, mut pos: usize) -> usize {
    while text[pos..].starts_with(['&', '!']) {
        let token = text[pos..]
            .find(|c: char| c.is_whitespace())
            .map_or(text.len(), |i| pos + i);
        pos = token + text[token..].len() - text[token..].trim_start().len();
    }
    pos
}

/// `end` moved back over trailing spaces, tabs and line breaks.
fn trim_end_blank(text: &str, start: usize, end: usize) -> usize {
    start
        + text[start..end]
            .trim_end_matches([' ', '\t', '\n', '\r'])
            .len()
}

/// The first anchor defined inside `range` (`&name`) that an alias outside
/// it uses (`*name`): replacing the range would leave that alias dangling.
fn anchor_used_outside(text: &str, range: std::ops::Range<usize>) -> Option<String> {
    // Byte offsets of the aliases, from the parser (characters → bytes).
    let bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let aliases: Vec<String> = Parser::new_from_str(text)
        .filter_map(|e| match e {
            Ok((Event::Alias(_), span)) => {
                let at = bytes[span.start.index().min(bytes.len() - 1)];
                (!range.contains(&at)).then(|| alias_name(&text[at..]))
            }
            _ => None,
        })
        .flatten()
        .collect();
    let inside = &text[range];
    aliases.into_iter().find(|name| {
        let anchor = format!("&{name}");
        inside.match_indices(&anchor).any(|(i, _)| {
            let before = inside[..i].chars().next_back();
            let after = inside[i + anchor.len()..].chars().next();
            before.is_none_or(|c| c.is_whitespace() || "[{,:-".contains(c))
                && after.is_none_or(|c| c.is_whitespace() || ",]}".contains(c))
        })
    })
}

/// `name` of an alias token `*name` at the start of `text`.
fn alias_name(text: &str) -> Option<String> {
    let rest = text.strip_prefix('*')?;
    let end = rest
        .find(|c: char| c.is_whitespace() || ",[]{}".contains(c))
        .unwrap_or(rest.len());
    (end > 0).then(|| rest[..end].to_string())
}

/// Whether the text uses YAML aliases (`*name`).
fn has_aliases(text: &str) -> bool {
    Parser::new_from_str(text).any(|e| matches!(e, Ok((Event::Alias(_), _))))
}

fn build_tree(text: &str) -> Result<Node, String> {
    // saphyr reports positions in characters; patches need bytes.
    let bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let at = |chars: usize| bytes[chars.min(bytes.len() - 1)];
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut pending_key: Vec<Option<Node>> = Vec::new();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| e.info().to_string())?;
        let (start, end) = (at(span.start.index()), at(span.end.index()));
        let done = match event {
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                // Flow or block is decided by the bracket that matches the
                // kind, after any `&anchor` / `!tag`. An indentless block list
                // (`key:\n- { … }`) starts at its first item's `{`, so a test
                // for "any bracket" would take it for a flow list.
                let is_seq = matches!(event, Event::SequenceStart(..));
                let body = &text[skip_properties(text, start)..];
                let flow = if is_seq {
                    body.starts_with('[')
                } else {
                    body.starts_with('{')
                };
                let kind = if is_seq {
                    Kind::Seq(vec![])
                } else {
                    Kind::Map(vec![])
                };
                stack.push(Node {
                    kind,
                    flow,
                    start,
                    end: start,
                });
                pending_key.push(None);
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                pending_key.pop();
                let mut node = stack.pop().ok_or("unbalanced events")?;
                node.end = if node.flow {
                    // The end event starts at the closing bracket; its own
                    // end runs on over a comment that follows on the line.
                    (start + 1).min(text.len())
                } else {
                    let last = match &node.kind {
                        Kind::Seq(items) => items.last().map(|n| n.end),
                        Kind::Map(entries) => entries.last().map(|(_, v)| v.end),
                        Kind::Scalar(_) => None,
                    };
                    last.unwrap_or(node.start)
                };
                node
            }
            // A block scalar (`|`, `>`) ends where the next line starts, and
            // a multi-line plain scalar may end past spaces: the node ends at
            // its last character, or the next item would be counted as its.
            // With "keep" chomping (`|+`, `>+`) the blank lines are part of
            // the value: only the final line break is dropped.
            Event::Scalar(value, style, ..) => {
                let block = matches!(style, ScalarStyle::Literal | ScalarStyle::Folded);
                let keep = block && text[start..line_end(text, start)].contains('+');
                // The parser's end marker sits after the next line's
                // indentation; the value's last line break is the one before.
                let end = if keep {
                    text[start..end].rfind('\n').map_or(end, |i| start + i)
                } else {
                    trim_end_blank(text, start, end)
                };
                Node {
                    kind: Kind::Scalar(value.into_owned()),
                    flow: false,
                    start,
                    end,
                }
            }
            Event::Alias(_) => Node {
                kind: Kind::Scalar(String::new()),
                flow: false,
                start,
                end,
            },
            _ => continue,
        };
        match stack.last_mut() {
            None => root = Some(done),
            Some(parent) => match &mut parent.kind {
                Kind::Seq(items) => items.push(done),
                Kind::Map(entries) => {
                    let slot = pending_key.last_mut().expect("a slot per container");
                    match slot.take() {
                        None => *slot = Some(done),
                        Some(key) => entries.push((key, done)),
                    }
                }
                Kind::Scalar(_) => unreachable!("scalars are never on the stack"),
            },
        }
    }
    root.ok_or_else(|| "empty document".to_string())
}

// ── canonical text of new nodes ──────────────────────────────────────────────

/// A string as YAML: plain when that reads back as the same text, otherwise
/// double-quoted. `pub(crate)` for `registry::migrate`, which writes the
/// top-level keys of a new file around the projects this module renders.
pub(crate) fn scalar(s: &str, flow: bool) -> String {
    if plain_is_safe(s, flow) {
        s.to_string()
    } else {
        quoted(s)
    }
}

/// A `cmd` item: like [`scalar`], but a plain decimal number stays plain
/// (`--port, 41000`). `cmd` items may be numbers and read back as the same
/// text, so this is lossless and matches how such lists are written by hand.
fn cmd_item(s: &str) -> String {
    let decimal =
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    if decimal {
        s.to_string()
    } else {
        scalar(s, true)
    }
}

fn plain_is_safe(s: &str, flow: bool) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    if s != s.trim() || !plain_reads_as_text(s) || s.chars().any(needs_escape) {
        return false;
    }
    // Other YAML readers (YAML 1.1: PyYAML, js-yaml's default) take these for
    // booleans or sexagesimal numbers (`1:20` is 80); quote them for everyone.
    let lower = s.to_ascii_lowercase();
    if ["yes", "no", "on", "off", "y", "n"].contains(&lower.as_str()) || is_sexagesimal(s) {
        return false;
    }
    if "!&*|>'\"%@`#,[]{}".contains(first) {
        return false;
    }
    if "-?:".contains(first) && (s.len() == 1 || s[1..].starts_with(' ')) {
        return false;
    }
    if s.contains(": ") || s.contains(" #") || s.ends_with(':') {
        return false;
    }
    !(flow && s.contains([',', '[', ']', '{', '}', ':']))
}

/// Characters a double-quoted scalar must escape: controls, the byte-order
/// mark (not allowed inside a document) and the Unicode line and paragraph
/// separators (which YAML would fold into a space).
fn needs_escape(c: char) -> bool {
    c.is_control() || matches!(c, '\u{feff}' | '\u{2028}' | '\u{2029}')
}

/// `1:20`, `-1:30:00.5`: base-60 numbers in YAML 1.1.
fn is_sexagesimal(s: &str) -> bool {
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (whole, _fraction) = body.split_once('.').unwrap_or((body, ""));
    let mut parts = whole.split(':');
    let first = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    !first.is_empty()
        && first.chars().all(|c| c.is_ascii_digit() || c == '_')
        && !rest.is_empty()
        && rest
            .iter()
            .all(|p| (1..=2).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if needs_escape(c) => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn flow_map(pairs: &[(&str, String)]) -> String {
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    format!("{{ {} }}", body.join(", "))
}

fn flow_list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

fn service_flow(s: &Service) -> String {
    let mut pairs = vec![("port", s.port.to_string()), ("id", scalar(&s.id, true))];
    if let Some(t) = &s.title {
        pairs.push(("title", scalar(t, true)));
    }
    pairs.push(("kind", s.kind.name().to_string()));
    match &s.kind {
        ServiceKind::Process { cmd, cwd } => {
            pairs.push(("cmd", flow_list(cmd.iter().map(|c| cmd_item(c)))));
            if let Some(cwd) = cwd {
                pairs.push(("cwd", scalar(cwd, true)));
            }
        }
        ServiceKind::Docker(DockerTarget::Container(name)) => {
            pairs.push(("container", scalar(name, true)))
        }
        ServiceKind::Docker(DockerTarget::Compose { file, service }) => pairs.push((
            "compose",
            flow_map(&[
                ("file", scalar(file, true)),
                ("service", scalar(service, true)),
            ]),
        )),
        ServiceKind::Reserved => {}
    }
    if !s.env.is_empty() {
        let env: Vec<String> = s
            .env
            .iter()
            .map(|(k, v)| format!("{}: {}", scalar(k, true), scalar(v, true)))
            .collect();
        pairs.push(("env", format!("{{ {} }}", env.join(", "))));
    }
    if let Some(h) = &s.health {
        pairs.push(("health", flow_map(&[("http", scalar(&h.http, true))])));
    }
    if let Some(reason) = &s.outside_block {
        pairs.push(("outside_block", scalar(reason, true)));
    }
    flow_map(&pairs)
}

fn activity_pairs(a: &Activity) -> Vec<(&'static str, String)> {
    let mut pairs = vec![
        ("id", scalar(&a.id, true)),
        ("title", scalar(&a.title, true)),
        ("opened", quoted(&a.opened)),
    ];
    if let Some(r) = &a.released {
        pairs.push(("released", quoted(r)));
    }
    pairs
}

fn activity_flow(a: &Activity) -> String {
    let mut pairs = activity_pairs(a);
    pairs.push(("services", flow_list(a.services.iter().map(service_flow))));
    flow_map(&pairs)
}

/// A block item: `- key: value` lines at `dash` columns, nested lists `offset`
/// deeper than their key. No trailing newline.
fn block_item(
    dash: usize,
    offset: usize,
    pairs: &[(&str, String)],
    lists: &[(&str, Vec<String>)],
) -> String {
    let pad = " ".repeat(dash);
    let key_pad = " ".repeat(dash + 2);
    let mut lines = Vec::new();
    for (i, (k, v)) in pairs.iter().enumerate() {
        let lead = if i == 0 {
            format!("{pad}- ")
        } else {
            key_pad.clone()
        };
        lines.push(format!("{lead}{k}: {v}"));
    }
    for (k, items) in lists {
        if items.is_empty() {
            lines.push(format!("{key_pad}{k}: []"));
        } else {
            lines.push(format!("{key_pad}{k}:"));
            let item_pad = " ".repeat(dash + 2 + offset);
            lines.extend(items.iter().map(|i| format!("{item_pad}- {i}")));
        }
    }
    lines.join("\n")
}

fn activity_block(a: &Activity, dash: usize, offset: usize) -> String {
    let services = a.services.iter().map(service_flow).collect();
    block_item(dash, offset, &activity_pairs(a), &[("services", services)])
}

/// `{ date: "YYYY-MM-DD", note: … }`: a v1 `history` line kept as a note.
fn note_flow(n: &Note) -> String {
    flow_map(&[("date", quoted(&n.date)), ("note", scalar(&n.note, true))])
}

fn project_flow(p: &Project) -> String {
    let mut pairs = project_pairs(p);
    pairs.push(("services", flow_list(p.services.iter().map(service_flow))));
    if !p.activities.is_empty() {
        pairs.push((
            "activities",
            flow_list(p.activities.iter().map(activity_flow)),
        ));
    }
    if !p.archive.is_empty() {
        pairs.push(("archive", flow_list(p.archive.iter().map(activity_flow))));
    }
    if !p.notes.is_empty() {
        pairs.push(("notes", flow_list(p.notes.iter().map(note_flow))));
    }
    flow_map(&pairs)
}

fn project_pairs(p: &Project) -> Vec<(&'static str, String)> {
    let mut pairs = vec![
        ("id", scalar(&p.id, true)),
        ("title", scalar(&p.title, true)),
    ];
    if let Some(path) = &p.path {
        pairs.push(("path", scalar(path, true)));
    }
    pairs.push(("blocks", flow_list(p.blocks.iter().map(u16::to_string))));
    pairs
}

fn project_block(p: &Project, dash: usize, offset: usize) -> String {
    let mut lists = vec![("services", p.services.iter().map(service_flow).collect())];
    if !p.activities.is_empty() {
        lists.push((
            "activities",
            p.activities.iter().map(activity_flow).collect(),
        ));
    }
    if !p.archive.is_empty() {
        lists.push(("archive", p.archive.iter().map(activity_flow).collect()));
    }
    if !p.notes.is_empty() {
        lists.push(("notes", p.notes.iter().map(note_flow).collect()));
    }
    block_item(dash, offset, &project_pairs(p), &lists)
}

/// What is appended to a list.
enum Item {
    /// New text: block form at a given dash column, or flow form.
    New {
        block: Box<dyn Fn(usize, usize) -> String>,
        flow: String,
    },
    /// Lines cut from elsewhere in the file (comments included), first dash at
    /// `dash`; re-indented to fit. `flow` is used inside a flow list.
    Moved {
        lines: String,
        dash: usize,
        flow: String,
    },
}

impl Item {
    fn block(&self, dash: usize, offset: usize) -> String {
        match self {
            Item::New { block, .. } => block(dash, offset),
            Item::Moved {
                lines, dash: from, ..
            } => reindent(lines, *from, dash),
        }
    }
    fn flow(&self) -> &str {
        match self {
            Item::New { flow, .. } | Item::Moved { flow, .. } => flow,
        }
    }
}

fn reindent(lines: &str, from: usize, to: usize) -> String {
    lines
        .split('\n')
        .map(|line| {
            if to >= from {
                format!("{}{line}", " ".repeat(to - from))
            } else {
                let strip = line.len() - line.trim_start_matches(' ').len();
                line[strip.min(from - to)..].to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What becomes of a block list whose last item is removed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WhenEmpty {
    /// `key: []`: the key is required (`services`, `projects`).
    Brackets,
    /// The key goes too (`activities`).
    DropKey,
}

// ── the document ─────────────────────────────────────────────────────────────

impl RegistryDoc {
    /// Takes text that `parse` accepts (schema included); rule errors are
    /// allowed here, the writer checks the result.
    pub fn parse(text: &str) -> Result<RegistryDoc, Vec<ParseError>> {
        let (bom, rest) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        // CRLF mode only when every line ends in CRLF; a file with mixed
        // line ends is patched as it is, so untouched lines keep theirs.
        let lines = rest.matches('\n').count();
        let crlf = lines > 0 && rest.matches("\r\n").count() == lines;
        let text = if crlf {
            rest.replace("\r\n", "\n")
        } else {
            rest.to_string()
        };
        parse_all(&text)?;
        Ok(RegistryDoc { text, crlf, bom })
    }

    /// The text to write: original line ends and byte-order mark.
    pub fn text(&self) -> String {
        let body = if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        if self.bom {
            format!("\u{feff}{body}")
        } else {
            body
        }
    }

    /// The registry as it reads now, after the edits so far.
    pub fn registry(&self) -> Result<Registry, Vec<ParseError>> {
        parse_all(&self.text).map(|(r, _)| r)
    }

    // ── typed operations ──

    /// Adds an open activity to a project (`porter book`).
    pub fn add_activity(&mut self, project: &str, activity: Activity) -> Result<(), EditError> {
        let expected = activity.clone();
        let expect = move |r: &mut Registry| {
            model_project(r, project)?.activities.push(expected);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let owner = doc.project(&tree, project)?;
                let offset = doc.list_offset(&tree);
                let flow = activity_flow(&activity);
                let item = Item::New {
                    block: Box::new(move |dash, off| activity_block(&activity, dash, off)),
                    flow,
                };
                doc.append(owner, "activities", item, &["services"], offset)
            },
            expect,
        )
    }

    /// Adds a service to an open activity (`porter add`).
    pub fn add_service_to_activity(
        &mut self,
        project: &str,
        activity: &str,
        service: Service,
    ) -> Result<(), EditError> {
        let expected = service.clone();
        let expect = move |r: &mut Registry| {
            model_activity(r, project, activity)?
                .services
                .push(expected);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let (owner, _) = doc.activity(&tree, project, activity)?;
                let offset = doc.list_offset(&tree);
                let flow = service_flow(&service);
                let line = flow.clone();
                let item = Item::New {
                    block: Box::new(move |dash, _| format!("{}- {line}", " ".repeat(dash))),
                    flow,
                };
                doc.append(owner, "services", item, &["opened"], offset)
            },
            expect,
        )
    }

    /// Adds a service to a project's own `services` (`porter service`).
    pub fn add_service_to_project(
        &mut self,
        project: &str,
        service: Service,
    ) -> Result<(), EditError> {
        let expected = service.clone();
        let expect = move |r: &mut Registry| {
            model_project(r, project)?.services.push(expected);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let owner = doc.project(&tree, project)?;
                let offset = doc.list_offset(&tree);
                let flow = service_flow(&service);
                let line = flow.clone();
                let item = Item::New {
                    block: Box::new(move |dash, _| format!("{}- {line}", " ".repeat(dash))),
                    flow,
                };
                doc.append(
                    owner,
                    "services",
                    item,
                    &["blocks", "path", "title"],
                    offset,
                )
            },
            expect,
        )
    }

    /// Moves an open activity into the archive with `released` set
    /// (`porter release`). Its lines move as they are, comments included.
    pub fn archive_activity(
        &mut self,
        project: &str,
        activity: &str,
        released: &str,
    ) -> Result<(), EditError> {
        let expect = move |r: &mut Registry| {
            let p = model_project(r, project)?;
            let i = p
                .activities
                .iter()
                .position(|a| a.id == activity)
                .ok_or_else(|| no_activity(project, activity))?;
            let mut moved = p.activities.remove(i);
            moved.released = Some(released.to_string());
            p.archive.push(moved);
            Ok(())
        };
        self.transaction(
            |doc| {
                let mut model = doc
                    .registry()
                    .map_err(|e| EditError::Internal(format!("{e:?}")))?
                    .projects
                    .into_iter()
                    .find(|p| p.id == project)
                    .and_then(|p| p.activities.into_iter().find(|a| a.id == activity))
                    .ok_or_else(|| no_activity(project, activity))?;
                model.released = Some(released.to_string());
                let flow = activity_flow(&model);

                let tree = doc.tree()?;
                let (item_node, (list_owner, index)) = doc.activity(&tree, project, activity)?;
                let list = list_owner.get("activities").expect("found through it").1;
                let moved = if list.flow || item_node.flow {
                    None
                } else {
                    // The item's lines with `released` added after `opened`.
                    let (start, end) = doc.item_lines(list, index);
                    let dash = doc.dash_col(item_node);
                    let opened = item_node
                        .get("opened")
                        .ok_or_else(|| no_activity(project, activity))?;
                    let key_col = opened.0.start - line_start(&doc.text, opened.0.start);
                    let at = line_end(&doc.text, opened.1.end);
                    let line = format!("\n{}released: {}", " ".repeat(key_col), quoted(released));
                    let lines = format!("{}{line}{}", &doc.text[start..at], &doc.text[at..end]);
                    Some((lines, dash))
                };
                let list_owner_start = list_owner.start;
                drop(tree);
                doc.remove_from(list_owner_start, "activities", index, WhenEmpty::DropKey)?;

                let tree = doc.tree()?;
                let owner = doc.project(&tree, project)?;
                let offset = doc.list_offset(&tree);
                let item = match moved {
                    Some((lines, dash)) => Item::Moved { lines, dash, flow },
                    None => {
                        let model = model.clone();
                        Item::New {
                            block: Box::new(move |dash, off| activity_block(&model, dash, off)),
                            flow,
                        }
                    }
                };
                doc.append(owner, "archive", item, &["activities", "services"], offset)
            },
            expect,
        )
    }

    /// Adds a block to a project's `blocks`.
    pub fn add_block(&mut self, project: &str, block: u16) -> Result<(), EditError> {
        let expect = move |r: &mut Registry| {
            model_project(r, project)?.blocks.push(block);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let owner = doc.project(&tree, project)?;
                let offset = doc.list_offset(&tree);
                let text = block.to_string();
                let line = text.clone();
                let item = Item::New {
                    block: Box::new(move |dash, _| format!("{}- {line}", " ".repeat(dash))),
                    flow: text,
                };
                doc.append(owner, "blocks", item, &["path", "title"], offset)
            },
            expect,
        )
    }

    /// Adds a project at the end of `projects` (`porter adopt`).
    pub fn add_project(&mut self, project: Project) -> Result<(), EditError> {
        let expected = project.clone();
        let expect = move |r: &mut Registry| {
            r.projects.push(expected);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let offset = doc.list_offset(&tree);
                let flow = project_flow(&project);
                let item = Item::New {
                    block: Box::new(move |dash, off| project_block(&project, dash, off)),
                    flow,
                };
                doc.append(&tree, "projects", item, &[], offset)
            },
            expect,
        )
    }

    /// Changes a service's title and/or port in place; a missing `title` key
    /// is added after `id`.
    pub fn update_service_fields(
        &mut self,
        key: &ServiceKey,
        title: Option<&str>,
        port: Option<u16>,
    ) -> Result<(), EditError> {
        let expect = move |r: &mut Registry| {
            let s = model_service(r, key)?;
            if let Some(port) = port {
                s.port = port;
            }
            if let Some(title) = title {
                s.title = Some(title.to_string());
            }
            Ok(())
        };
        self.transaction(
            |doc| {
                if let Some(port) = port {
                    let tree = doc.tree()?;
                    let (service, _) = doc.service(&tree, key)?;
                    let (_, value) = service
                        .get("port")
                        .ok_or_else(|| EditError::NoService(key.0.clone()))?;
                    let range = skip_properties(&doc.text, value.start)..value.end;
                    drop(tree);
                    doc.text.replace_range(range, &port.to_string());
                    doc.tree()?;
                }
                if title == Some("") {
                    return Err(EditError::EmptyValue("title"));
                }
                if let Some(title) = title {
                    let tree = doc.tree()?;
                    let (service, _) = doc.service(&tree, key)?;
                    let text = scalar(title, service.flow);
                    match service.get("title") {
                        Some((_, value)) => {
                            let range = skip_properties(&doc.text, value.start)..value.end;
                            drop(tree);
                            doc.text.replace_range(range, &text);
                        }
                        None => {
                            let (id_key, id_value) = service
                                .get("id")
                                .ok_or_else(|| EditError::NoService(key.0.clone()))?;
                            let (at, insert) = if service.flow {
                                (id_value.end, format!(", title: {text}"))
                            } else {
                                let col = id_key.start - line_start(&doc.text, id_key.start);
                                (
                                    line_end(&doc.text, id_value.end),
                                    format!("\n{}title: {text}", " ".repeat(col)),
                                )
                            };
                            drop(tree);
                            doc.text.insert_str(at, &insert);
                        }
                    }
                }
                Ok(())
            },
            expect,
        )
    }

    /// Replaces a service, at the same place in its list, by `service`
    /// written canonically (`porter add` replacing a booking placeholder).
    /// The replaced entry is a node "replaced whole" (spec §5.6): its own
    /// lines become one flow line; everything around it stays.
    pub fn replace_service(&mut self, key: &ServiceKey, service: Service) -> Result<(), EditError> {
        let expected = service.clone();
        let expect = move |r: &mut Registry| {
            *model_service(r, key)? = expected;
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let (node, _) = doc.service(&tree, key)?;
                // The anchor of the entry itself may sit before its span.
                let whole = line_start(&doc.text, node.start).min(node.start)..node.end;
                if let Some(name) = anchor_used_outside(&doc.text, whole) {
                    return Err(EditError::Unsupported(msg::anchor_used_elsewhere(&name)));
                }
                let range = skip_properties(&doc.text, node.start)..node.end;
                drop(tree);
                doc.text.replace_range(range, &service_flow(&service));
                Ok(())
            },
            expect,
        )
    }

    /// Removes a service from its project or open activity.
    pub fn delete_service(&mut self, key: &ServiceKey) -> Result<(), EditError> {
        let expect = move |r: &mut Registry| {
            model_service(r, key)?;
            let (project, service) = key.0.split_once('/').unwrap_or_default();
            let p = model_project(r, project)?;
            p.services.retain(|s| s.id != service);
            for a in &mut p.activities {
                a.services.retain(|s| s.id != service);
            }
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let (_, (owner, index)) = doc.service(&tree, key)?;
                let owner_start = owner.start;
                drop(tree);
                doc.remove_from(owner_start, "services", index, WhenEmpty::Brackets)
            },
            expect,
        )
    }

    /// Removes a project.
    pub fn delete_project(&mut self, id: &str) -> Result<(), EditError> {
        let expect = move |r: &mut Registry| {
            r.projects.retain(|p| p.id != id);
            Ok(())
        };
        self.transaction(
            |doc| {
                let tree = doc.tree()?;
                let index = doc
                    .projects(&tree)?
                    .items()
                    .iter()
                    .position(|p| p.id() == Some(id));
                let index = index.ok_or_else(|| EditError::NoProject(id.to_string()))?;
                let root_start = tree.start;
                drop(tree);
                doc.remove_from(root_start, "projects", index, WhenEmpty::Brackets)
            },
            expect,
        )
    }

    // ── machinery ──

    /// Runs an edit; on any error the text is restored and the result must
    /// still read as YAML.
    /// Runs one edit as a unit. `f` patches the text; `expect` applies the
    /// same change to the model. The edit is kept only if the text still
    /// reads as YAML and, when it parses, reads as exactly the expected model:
    /// a patch that touched more (or less) than intended is refused. A panic
    /// inside `f` is caught. On any refusal the text is restored.
    fn transaction(
        &mut self,
        f: impl FnOnce(&mut RegistryDoc) -> Result<(), EditError>,
        expect: impl FnOnce(&mut Registry) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let before = self.text.clone();
        let model_before = parse_all(&self.text).ok().map(|(r, _)| r);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        let result = match outcome {
            Ok(result) => result,
            Err(panic) => Err(EditError::Internal(panic_text(&*panic))),
        };
        let result = result
            .and_then(|()| self.tree().map(|_| ()))
            .and_then(|()| {
                // A result that fails the schema (a bad value from the caller)
                // is left to the writer's validation, which reports it.
                if let (Some(mut want), Ok((got, _))) = (model_before, parse_all(&self.text)) {
                    expect(&mut want)?;
                    if got != want {
                        // With aliases, one changed value shows up in every
                        // place that refers to it: a layout, not a bug.
                        return Err(if has_aliases(&before) {
                            EditError::Unsupported(msg::EDIT_THROUGH_ALIAS.into())
                        } else {
                            EditError::Internal(msg::EDIT_NOT_INTENDED.into())
                        });
                    }
                }
                Ok(())
            });
        if result.is_err() {
            self.text = before;
        }
        result
    }

    fn tree(&self) -> Result<Node, EditError> {
        build_tree(&self.text).map_err(EditError::Internal)
    }

    fn projects<'t>(&self, tree: &'t Node) -> Result<&'t Node, EditError> {
        tree.get("projects")
            .map(|(_, v)| v)
            .ok_or_else(|| EditError::Internal("no projects".into()))
    }

    fn project<'t>(&self, tree: &'t Node, id: &str) -> Result<&'t Node, EditError> {
        self.projects(tree)?
            .items()
            .iter()
            .find(|p| p.id() == Some(id))
            .ok_or_else(|| EditError::NoProject(id.to_string()))
    }

    /// The activity node, and its list owner (the project) with its index.
    fn activity<'t>(
        &self,
        tree: &'t Node,
        project: &str,
        id: &str,
    ) -> Result<(&'t Node, (&'t Node, usize)), EditError> {
        let p = self.project(tree, project)?;
        let list = p
            .get("activities")
            .map(|(_, v)| v.items())
            .unwrap_or_default();
        let index = list
            .iter()
            .position(|a| a.id() == Some(id))
            .ok_or_else(|| no_activity(project, id))?;
        Ok((&list[index], (p, index)))
    }

    /// The service node, and the map that owns its `services` list with its index.
    fn service<'t>(
        &self,
        tree: &'t Node,
        key: &ServiceKey,
    ) -> Result<(&'t Node, (&'t Node, usize)), EditError> {
        let missing = || EditError::NoService(key.0.clone());
        let (project, service) = key.0.split_once('/').ok_or_else(missing)?;
        let p = self.project(tree, project).map_err(|_| missing())?;
        let owners = std::iter::once(p).chain(
            p.get("activities")
                .map(|(_, v)| v.items())
                .unwrap_or_default()
                .iter(),
        );
        for owner in owners {
            let list = owner
                .get("services")
                .map(|(_, v)| v.items())
                .unwrap_or_default();
            if let Some(i) = list.iter().position(|s| s.id() == Some(service)) {
                return Ok((&list[i], (owner, i)));
            }
        }
        Err(missing())
    }

    /// How much deeper than its key this file indents a block list's dashes
    /// (`services:` → `  - …`). Taken from the first such list; 2 by default.
    fn list_offset(&self, tree: &Node) -> usize {
        fn find(doc: &RegistryDoc, node: &Node) -> Option<usize> {
            for (k, v) in node.entries() {
                if let (false, false, Some(first)) = (node.flow, v.flow, v.items().first()) {
                    let key_col = k.start - line_start(&doc.text, k.start);
                    return Some(doc.dash_col(first).saturating_sub(key_col));
                }
                if let Some(found) = find(doc, v) {
                    return Some(found);
                }
            }
            node.items().iter().find_map(|i| find(doc, i))
        }
        find(self, tree).unwrap_or(2)
    }

    /// Column of the `-` that introduces a block list item.
    fn dash_col(&self, item: &Node) -> usize {
        let before = &self.text[..item.start];
        let dash = before.trim_end_matches(' ').len().saturating_sub(1);
        dash - line_start(&self.text, dash)
    }

    /// Byte range of a block list item as whole lines, without the final
    /// newline: comment lines right above it (no blank line between) and
    /// comment lines below it that are indented deeper than its dash.
    fn item_lines(&self, list: &Node, index: usize) -> (usize, usize) {
        let item = &list.items()[index];
        let dash = self.dash_col(item);
        let mut start = line_start(&self.text, item.start);
        while start > 0 {
            let prev = line_start(&self.text, start - 1);
            let line = &self.text[prev..start - 1];
            // At the dash's own column: a deeper comment above belongs to
            // the previous item (its trailing note), not to this one.
            if is_comment_line(line) && indent(line) == dash {
                start = prev;
            } else {
                break;
            }
        }
        let mut end = line_end(&self.text, item.end);
        let next_item = list
            .items()
            .get(index + 1)
            .map(|n| line_start(&self.text, n.start));
        while end < self.text.len() {
            let next_end = line_end(&self.text, end + 1);
            let line = &self.text[end + 1..next_end];
            if is_comment_line(line) && indent(line) > dash && next_item.is_none_or(|n| end + 1 < n)
            {
                end = next_end;
            } else {
                break;
            }
        }
        (start, end)
    }

    /// Appends `item` to the list under `key` of the map `owner`, creating the
    /// key (after the last present of `after`) when it is missing.
    fn append(
        &mut self,
        owner: &Node,
        key: &str,
        item: Item,
        after: &[&str],
        offset: usize,
    ) -> Result<(), EditError> {
        let col = |pos: usize| pos - line_start(&self.text, pos);
        let (range, text) = match owner.get(key) {
            // A flow list: `, item` right after the last item, so a comment
            // or a trailing comma after it stays where it is
            // (`[41000,]` → `[41000, 41010,]`).
            Some((_, list)) if list.flow && !list.items().is_empty() => {
                let last = list.items().last().expect("not empty").end;
                (last..last, format!(", {}", item.flow()))
            }
            Some((_, list)) if list.flow && owner.flow => {
                let close = list.end - 1;
                (close..close, item.flow().to_string())
            }
            // `key: []` in a block mapping: becomes a block list; a comment
            // after the brackets stays on the key's line.
            Some((k, list)) if list.flow => {
                let key_col = col(k.start);
                let line = line_end(&self.text, list.end);
                let comment = self.text[list.end..line].to_string();
                (
                    k.end..line,
                    format!(":{comment}\n{}", item.block(key_col + offset, offset)),
                )
            }
            // A block list: new lines after the last item.
            Some((_, list)) => {
                let first = list
                    .items()
                    .first()
                    .ok_or_else(|| EditError::Internal("empty block list".into()))?;
                let dash = self.dash_col(first);
                let (_, end) = self.item_lines(list, list.items().len() - 1);
                (end..end, format!("\n{}", item.block(dash, offset)))
            }
            // No key in a flow mapping: `, key: [item]` after its last value
            // (the mapping may span lines and carry comments).
            None if owner.flow => {
                let last = owner
                    .entries()
                    .last()
                    .ok_or_else(|| EditError::Unsupported(msg_empty_flow()))?
                    .1
                    .end;
                (last..last, format!(", {key}: [{}]", item.flow()))
            }
            // No key in a block mapping: a new key after its neighbour.
            None => {
                let first_key = owner
                    .entries()
                    .first()
                    .ok_or_else(|| EditError::Internal("empty mapping".into()))?
                    .0
                    .start;
                let key_col = col(first_key);
                let anchor = owner
                    .entries()
                    .iter()
                    .filter(|(k, _)| after.contains(&k.scalar().unwrap_or("")))
                    .map(|(_, v)| v)
                    .max_by_key(|v| v.end)
                    .or_else(|| owner.entries().last().map(|(_, v)| v))
                    .expect("a non-empty mapping");
                let at = line_end(&self.text, anchor.end);
                let block = item.block(key_col + offset, offset);
                (at..at, format!("\n{}{key}:\n{block}", " ".repeat(key_col)))
            }
        };
        self.text.replace_range(range, &text);
        Ok(())
    }

    /// Removes item `index` of the list under `key` of the map that starts at
    /// `owner_start` (the tree is rebuilt, so positions are fresh).
    fn remove_from(
        &mut self,
        owner_start: usize,
        key: &str,
        index: usize,
        empty: WhenEmpty,
    ) -> Result<(), EditError> {
        let tree = self.tree()?;
        let owner = find_map_at(&tree, owner_start)
            .ok_or_else(|| EditError::Internal("owner moved".into()))?;
        let (k, list) = owner
            .get(key)
            .ok_or_else(|| EditError::Internal(format!("no {key}")))?;
        let items = list.items();
        let text = &self.text;
        let (range, replacement): (std::ops::Range<usize>, String) = if list.flow {
            let item = &items[index];
            // The comma that follows the item, if any.
            let rest = &text[item.end..];
            let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let comma = rest[gap..].starts_with(',').then_some(item.end + gap + 1);
            let first = line_start(text, item.start);
            let alone_on_line = text[first..item.start].trim().is_empty() && {
                let after = comma.unwrap_or(item.end);
                let tail = text[after..line_end(text, after)].trim();
                tail.is_empty() || tail.starts_with('#')
            };
            if alone_on_line && line_start(text, list.start) != first {
                // A multi-line flow list: the item's lines go, as in a block list.
                whole_lines(text, first, line_end(text, comma.unwrap_or(item.end)))
            } else if let Some(after_comma) = comma {
                let rest = &text[after_comma..];
                let spaces = rest.len() - rest.trim_start_matches(' ').len();
                (item.start..after_comma + spaces, String::new())
            } else if index > 0 {
                (items[index - 1].end..item.end, String::new())
            } else {
                (item.start..item.end, String::new())
            }
        } else {
            let (start, end) = self.item_lines(list, index);
            if items.len() == 1 {
                match empty {
                    // `key: []`, keeping a comment on the key's own line.
                    WhenEmpty::Brackets => {
                        let key_line = line_end(text, k.end);
                        let after_colon = text[k.end..key_line].trim_start_matches(':');
                        let comment = after_colon
                            [after_colon.len() - after_colon.trim_start().len()..]
                            .to_string();
                        let pad =
                            &after_colon[..after_colon.len() - after_colon.trim_start().len()];
                        let replacement = if comment.is_empty() {
                            ": []".to_string()
                        } else {
                            format!(": []{pad}{comment}")
                        };
                        (k.end..end, replacement)
                    }
                    WhenEmpty::DropKey => {
                        let from = line_start(&self.text, k.start);
                        whole_lines(&self.text, from, end)
                    }
                }
            } else {
                whole_lines(&self.text, start, end)
            }
        };
        drop(tree);
        self.text.replace_range(range, &replacement);
        Ok(())
    }
}

/// Lines `start..end` (end without its newline) with one newline: the one
/// after them, or the one before them at the end of a file without a final
/// newline.
fn whole_lines(text: &str, start: usize, end: usize) -> (std::ops::Range<usize>, String) {
    if end < text.len() {
        (start..end + 1, String::new())
    } else {
        (start.saturating_sub(1)..end, String::new())
    }
}

fn model_project<'r>(r: &'r mut Registry, id: &str) -> Result<&'r mut Project, EditError> {
    r.projects
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| EditError::NoProject(id.to_string()))
}

fn model_activity<'r>(
    r: &'r mut Registry,
    project: &str,
    id: &str,
) -> Result<&'r mut Activity, EditError> {
    model_project(r, project)?
        .activities
        .iter_mut()
        .find(|a| a.id == id)
        .ok_or_else(|| no_activity(project, id))
}

fn model_service<'r>(r: &'r mut Registry, key: &ServiceKey) -> Result<&'r mut Service, EditError> {
    let missing = || EditError::NoService(key.0.clone());
    let (project, service) = key.0.split_once('/').ok_or_else(missing)?;
    let p = model_project(r, project).map_err(|_| missing())?;
    let own = p.services.iter_mut();
    let open = p.activities.iter_mut().flat_map(|a| a.services.iter_mut());
    own.chain(open)
        .find(|s| s.id == service)
        .ok_or_else(missing)
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    let detail = panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    msg::edit_panic(&detail)
}

fn msg_empty_flow() -> String {
    msg::EMPTY_FLOW_MAPPING.to_string()
}

fn find_map_at(node: &Node, start: usize) -> Option<&Node> {
    if node.start == start && matches!(node.kind, Kind::Map(_)) {
        return Some(node);
    }
    node.entries()
        .iter()
        .find_map(|(_, v)| find_map_at(v, start))
        .or_else(|| node.items().iter().find_map(|i| find_map_at(i, start)))
}

fn no_activity(project: &str, activity: &str) -> EditError {
    EditError::NoActivity {
        project: project.to_string(),
        activity: activity.to_string(),
    }
}

fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_comment_line(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "version: 2\nallocation: {block_size: 10, first_block: 41000}\nprojects:\n  - id: a\n    title: A\n    blocks: [41000]\n    services:\n      - { port: 41000, id: web, kind: reserved }\n      - { port: 41001, id: api, kind: reserved }\n";

    #[test]
    fn a_patch_that_changes_more_than_intended_is_refused() {
        // A faulty patch: deletes api while claiming to change nothing.
        let mut doc = RegistryDoc::parse(TEXT).unwrap();
        let result = doc.transaction(
            |d| {
                let at = d.text.find("      - { port: 41001").unwrap();
                d.text.truncate(at);
                Ok(())
            },
            |_model| Ok(()),
        );
        assert!(matches!(result, Err(EditError::Internal(_))), "{result:?}");
        assert_eq!(doc.text(), TEXT);
    }

    #[test]
    fn a_panic_inside_an_edit_is_an_internal_error() {
        let mut doc = RegistryDoc::parse(TEXT).unwrap();
        let result = doc.transaction(
            |d| {
                d.text.push_str("half-done");
                panic!("a bug in an edit");
            },
            |_model| Ok(()),
        );
        assert!(matches!(result, Err(EditError::Internal(_))), "{result:?}");
        assert_eq!(doc.text(), TEXT);
    }
}
