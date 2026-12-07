//! Text → [`Registry`], in three steps:
//!
//! 1. YAML events → a tree that remembers the line of every node.
//! 2. The tree → JSON, resolving plain scalars the way js-yaml 3 does. That is
//!    what `ajv-cli` reads the file with, so `ajv-cli` against
//!    `schema/porter-registry.v2.json` and Porter agree on the shared fixtures
//!    (`tests/ajv-cli-parity.test.ts`). In particular an unquoted date is an
//!    error: js-yaml turns it into a `Date` and the schema rejects it. Known
//!    differences are kept on purpose and listed in
//!    `docs/functional/01-registry/check.md` (sexagesimal numbers, number-like
//!    keys, merge keys, the alias expansion cap).
//! 3. JSON → the schema (embedded, the one file is the source of truth) →
//!    the model.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use jsonschema::error::{TypeKind, ValidationErrorKind};
use regex::Regex;
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use serde_json::{Map, Number, Value};

use super::model::*;
use crate::strings::registry as msg;

/// The v2 schema, compiled into the binary.
pub const SCHEMA_V2: &str = include_str!("../../../../schema/porter-registry.v2.json");

/// The v1 schema, for `porter migrate` (`registry::migrate`). The file itself
/// never changes (spec §5.7).
pub const SCHEMA_V1: &str = include_str!("../../../../schema/port-registry.v1.json");

/// Why a registry file could not be read. `line` is 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

/// Maps a JSON pointer (`/projects/0/services/1/port`) to the line it was
/// written on. A pointer to something absent falls back to its nearest
/// present parent.
#[derive(Debug, Clone, Default)]
pub struct LineIndex(BTreeMap<String, usize>);

impl LineIndex {
    pub fn line(&self, pointer: &str) -> usize {
        let mut p = pointer;
        loop {
            if let Some(line) = self.0.get(p) {
                return *line;
            }
            match p.rfind('/') {
                Some(i) => p = &p[..i],
                None => return 1,
            }
        }
    }
}

/// The first error only. See [`parse_all`] for every schema error.
pub fn parse(text: &str) -> Result<Registry, ParseError> {
    parse_all(text).map(|(r, _)| r).map_err(|mut e| e.remove(0))
}

/// Parses and validates; on failure returns every error found (YAML errors
/// stop at the first one), sorted by line.
pub fn parse_all(text: &str) -> Result<(Registry, LineIndex), Vec<ParseError>> {
    let (value, index) = read_validated(text, validator())?;
    Ok((to_registry(&value).map_err(|e| vec![e])?, index))
}

/// A v1 registry as `porter migrate` reads it.
pub(crate) struct V1Json {
    pub value: Value,
    pub index: LineIndex,
    /// What v0.1 ran for each plain scalar, by JSON pointer (`String(value)`
    /// of its YAML 1.2 core reading).
    pub ran: BTreeMap<String, String>,
}

/// A v1 registry (`schema/port-registry.v1.json`) as JSON, read the way v0.1
/// read it — `yaml` 2.x with the YAML 1.2 core schema, an unquoted date an
/// error — and checked against the v1 schema with the same messages and lines
/// as v2. v0.1 checked its file this way, so a file it accepted is accepted.
pub(crate) fn parse_v1_json(text: &str) -> Result<V1Json, Vec<ParseError>> {
    let mut conv = Converter {
        v01: true,
        ..Converter::default()
    };
    let (value, index) = read_validated_with(text, &mut conv, validator_v1())?;
    Ok(V1Json {
        value,
        index,
        ran: conv.ran,
    })
}

/// The v2 schema over JSON built elsewhere (`porter migrate`'s result), with
/// lines from `index`.
pub(crate) fn validate_v2(value: &Value, index: &LineIndex) -> Vec<ParseError> {
    let mut errors = validate(validator(), value, index);
    errors.sort_by_key(|e| e.line);
    errors
}

/// A key as one JSON-pointer segment (`~` and `/` escaped).
pub(crate) fn pointer_segment(key: &str) -> String {
    escape(key)
}

/// A v2 registry that is already JSON → the model. The JSON must have passed
/// the v2 schema.
pub(crate) fn registry_from_json(value: &Value) -> Result<Registry, ParseError> {
    to_registry(value)
}

/// Steps 1 and 2, then the schema `schema` (step 3 without the model).
fn read_validated(
    text: &str,
    schema: &jsonschema::Validator,
) -> Result<(Value, LineIndex), Vec<ParseError>> {
    read_validated_with(text, &mut Converter::default(), schema)
}

fn read_validated_with(
    text: &str,
    conv: &mut Converter,
    schema: &jsonschema::Validator,
) -> Result<(Value, LineIndex), Vec<ParseError>> {
    let node = read_tree(text).map_err(|e| vec![e])?;
    let value = conv.convert(&node, "").map_err(|e| vec![e])?;
    let index = LineIndex(std::mem::take(&mut conv.lines));
    let mut errors = std::mem::take(&mut conv.dates);
    errors.extend(validate(schema, &value, &index));
    if !errors.is_empty() {
        errors.sort_by_key(|e| e.line);
        return Err(errors);
    }
    Ok((value, index))
}

// ── 1. YAML → tree ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Node {
    Scalar {
        value: String,
        plain: bool,
        tag: Option<String>,
        line: usize,
    },
    Seq {
        items: Vec<Node>,
        line: usize,
    },
    Map {
        entries: Vec<(Node, Node)>,
        line: usize,
    },
}

impl Node {
    fn line(&self) -> usize {
        match self {
            Node::Scalar { line, .. } | Node::Seq { line, .. } | Node::Map { line, .. } => *line,
        }
    }
}

fn tag_name(tag: &Option<Cow<'_, Tag>>) -> Option<String> {
    tag.as_ref().map(|t| format!("{}{}", t.handle, t.suffix))
}

fn read_tree(text: &str) -> Result<Node, ParseError> {
    // Containers being built: the node and its anchor id.
    let mut stack: Vec<(Node, usize)> = Vec::new();
    // Anchored nodes with their size in nodes. Every node, an alias's copy
    // included, counts towards MAX_NODES: a few hundred bytes of nested
    // aliases would otherwise expand to hundreds of millions of nodes.
    let mut anchors: HashMap<usize, (Node, usize)> = HashMap::new();
    let mut nodes: usize = 0;
    let mut root: Option<Node> = None;
    let mut documents = 0;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| ParseError {
            line: e.marker().line(),
            message: msg::yaml_syntax(e.info()),
        })?;
        let line = span.start.line();
        let (done, anchor) = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                if documents > 1 {
                    return Err(ParseError {
                        line,
                        message: msg::MANY_DOCUMENTS.into(),
                    });
                }
                continue;
            }
            Event::SequenceStart(anchor, _) => {
                nodes += 1;
                stack.push((
                    Node::Seq {
                        items: vec![],
                        line,
                    },
                    anchor,
                ));
                continue;
            }
            Event::MappingStart(anchor, _) => {
                nodes += 1;
                stack.push((
                    Node::Map {
                        entries: vec![],
                        line,
                    },
                    anchor,
                ));
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => stack.pop().expect("balanced events"),
            Event::Scalar(value, style, anchor, tag) => {
                nodes += 1;
                (
                    Node::Scalar {
                        value: value.into_owned(),
                        plain: style == ScalarStyle::Plain,
                        tag: tag_name(&tag),
                        line,
                    },
                    anchor,
                )
            }
            Event::Alias(id) => {
                let (node, size) = anchors.get(&id).ok_or_else(|| ParseError {
                    line,
                    message: msg::yaml_syntax("unknown alias"),
                })?;
                nodes += size;
                if nodes > MAX_NODES {
                    return Err(ParseError {
                        line,
                        message: msg::too_many_aliases(MAX_NODES),
                    });
                }
                let mut node = node.clone();
                relocate(&mut node, line);
                (node, 0)
            }
            _ => continue,
        };
        if nodes > MAX_NODES {
            return Err(ParseError {
                line,
                message: msg::too_many_aliases(MAX_NODES),
            });
        }
        if anchor != 0 {
            let size = node_count(&done);
            anchors.insert(anchor, (done.clone(), size));
        }
        match stack.last_mut() {
            None => root = Some(done),
            Some((Node::Seq { items, .. }, _)) => items.push(done),
            Some((Node::Map { entries, .. }, _)) => {
                // Keys and values arrive one after another; a pending key is
                // stored with a placeholder value of line 0.
                match entries.last_mut() {
                    Some((_, v)) if v.line() == 0 => *v = done,
                    _ => entries.push((
                        done,
                        Node::Scalar {
                            value: String::new(),
                            plain: true,
                            tag: None,
                            line: 0,
                        },
                    )),
                }
            }
            Some((Node::Scalar { .. }, _)) => unreachable!("scalars are never on the stack"),
        }
    }
    root.ok_or(ParseError {
        line: 1,
        message: msg::EMPTY_FILE.into(),
    })
}

/// The most values a registry may hold once aliases are expanded. A real
/// registry has a few thousand.
pub const MAX_NODES: usize = 100_000;

fn node_count(node: &Node) -> usize {
    match node {
        Node::Scalar { .. } => 1,
        Node::Seq { items, .. } => 1 + items.iter().map(node_count).sum::<usize>(),
        Node::Map { entries, .. } => {
            1 + entries
                .iter()
                .map(|(k, v)| node_count(k) + node_count(v))
                .sum::<usize>()
        }
    }
}

/// An alias is reported at the line where it is used.
fn relocate(node: &mut Node, at: usize) {
    match node {
        Node::Scalar { line, .. } => *line = at,
        Node::Seq { line, items } => {
            *line = at;
            items.iter_mut().for_each(|n| relocate(n, at));
        }
        Node::Map { line, entries } => {
            *line = at;
            for (k, v) in entries {
                relocate(k, at);
                relocate(v, at);
            }
        }
    }
}

// ── 2. tree → JSON ───────────────────────────────────────────────────────────

#[derive(Default)]
struct Converter {
    lines: BTreeMap<String, usize>,
    /// Unquoted dates: errors of their own, reported next to schema errors.
    dates: Vec<ParseError>,
    /// Read plain scalars as v0.1 did (`yaml` 2.x, YAML 1.2 core) instead of
    /// as js-yaml 3: for v1 files only (`parse_v1_json`).
    v01: bool,
    /// With `v01`: what v0.1's `String(value)` gave for each plain scalar, by
    /// pointer. That is the text v0.1 ran for a `cmd` item or an `env` value.
    ran: BTreeMap<String, String>,
}

fn escape(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

impl Converter {
    fn convert(&mut self, node: &Node, pointer: &str) -> Result<Value, ParseError> {
        self.lines.insert(pointer.to_string(), node.line());
        Ok(match node {
            Node::Scalar {
                value,
                plain,
                tag,
                line,
            } => {
                let is_str_tag = matches!(tag.as_deref(), Some("tag:yaml.org,2002:str" | "!!str"));
                if self.v01 && *plain && !is_str_tag && !is_timestamp(value) {
                    let (json, ran) = resolve_v01(value);
                    self.ran.insert(pointer.to_string(), ran);
                    return Ok(json);
                }
                let resolved = resolve_scalar(value, *plain, tag.as_deref());
                if let Resolved::Date = resolved {
                    self.dates.push(ParseError {
                        line: *line,
                        message: msg::unquoted_date(value),
                    });
                }
                resolved.into_value(value)
            }
            Node::Seq { items, .. } => Value::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, n)| self.convert(n, &format!("{pointer}/{i}")))
                    .collect::<Result<_, _>>()?,
            ),
            Node::Map { entries, .. } => {
                let mut map = Map::new();
                for (k, v) in entries {
                    let (key, plain_key) = match k {
                        Node::Scalar { value, plain, .. } => (value.clone(), *plain),
                        _ => {
                            return Err(ParseError {
                                line: k.line(),
                                message: msg::NON_STRING_KEY.into(),
                            })
                        }
                    };
                    // Only a plain `<<` is a merge key; a quoted "<<" is just a key.
                    if plain_key && key == "<<" {
                        return Err(ParseError {
                            line: k.line(),
                            message: msg::MERGE_KEY.into(),
                        });
                    }
                    if map.contains_key(&key) {
                        return Err(ParseError {
                            line: k.line(),
                            message: msg::duplicate_key(&key),
                        });
                    }
                    let child = format!("{pointer}/{}", escape(&key));
                    let value = self.convert(v, &child)?;
                    map.insert(key, value);
                }
                Value::Object(map)
            }
        })
    }
}

enum Resolved {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Date,
    Str,
}

impl Resolved {
    fn into_value(self, text: &str) -> Value {
        match self {
            Resolved::Null => Value::Null,
            Resolved::Bool(b) => Value::Bool(b),
            Resolved::Int(i) => Value::Number(i.into()),
            Resolved::Float(f) => Number::from_f64(f).map_or(Value::Null, Value::Number),
            // Kept as text so the rest still validates; the date error is separate.
            Resolved::Date | Resolved::Str => Value::String(text.to_string()),
        }
    }
}

/// Whether `text`, written as a plain scalar, reads back as that text (not
/// as a number, boolean, null or date). Used by the writer to decide when a
/// new value needs quotes.
pub(crate) fn plain_reads_as_text(text: &str) -> bool {
    matches!(resolve_scalar(text, true, None), Resolved::Str)
}

/// Plain scalars as js-yaml 3's default schema reads them. Quoted scalars and
/// `!!str` are always strings.
fn resolve_scalar(text: &str, plain: bool, tag: Option<&str>) -> Resolved {
    if !plain || tag == Some("tag:yaml.org,2002:str") || tag == Some("!!str") {
        return Resolved::Str;
    }
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Resolved::Null,
        "true" | "True" | "TRUE" => return Resolved::Bool(true),
        "false" | "False" | "FALSE" => return Resolved::Bool(false),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => {
            return Resolved::Float(f64::INFINITY)
        }
        "-.inf" | "-.Inf" | "-.INF" => return Resolved::Float(f64::NEG_INFINITY),
        ".nan" | ".NaN" | ".NAN" => return Resolved::Float(f64::NAN),
        _ => {}
    }
    if let Some(i) = resolve_int(text) {
        return Resolved::Int(i);
    }
    if is_float(text) {
        if let Ok(f) = text.replace('_', "").parse::<f64>() {
            // JavaScript has one number type: 41000.0 is the integer 41000.
            if f.fract() == 0.0 && f.abs() < 9.0e15 {
                return Resolved::Int(f as i64);
            }
            return Resolved::Float(f);
        }
    }
    if is_timestamp(text) {
        return Resolved::Date;
    }
    Resolved::Str
}

/// A plain scalar as v0.1 read it (`yaml` 2.x, YAML 1.2 core schema) and the
/// text `String()` made of it. Numbers become JSON numbers where JSON can hold
/// them; `Infinity` and `NaN`, which it cannot, stay text, so a `cmd` item or
/// `env` value still validates (v0.1 accepted them) while a port does not.
fn resolve_v01(text: &str) -> (Value, String) {
    let number = |x: f64| -> (Value, String) {
        let ran = js_number_string(x);
        let json = if x.is_finite() && x.fract() == 0.0 && x.abs() < 9.007_199_254_740_992e15 {
            Value::Number((x as i64).into())
        } else {
            Number::from_f64(x).map_or_else(|| Value::String(ran.clone()), Value::Number)
        };
        (json, ran)
    };
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return (Value::Null, "null".into()),
        "true" | "True" | "TRUE" => return (Value::Bool(true), "true".into()),
        "false" | "False" | "FALSE" => return (Value::Bool(false), "false".into()),
        ".nan" | ".NaN" | ".NAN" => return number(f64::NAN),
        _ => {}
    }
    let (sign, body) = match text.as_bytes()[0] {
        b'-' => (-1.0, &text[1..]),
        b'+' => (1.0, &text[1..]),
        _ => (1.0, text),
    };
    if matches!(body, ".inf" | ".Inf" | ".INF") {
        return number(sign * f64::INFINITY);
    }
    let digits = |s: &str, radix: u32| !s.is_empty() && s.chars().all(|c| c.is_digit(radix));
    let radix_value = |s: &str, radix: u32| {
        s.chars().fold(0.0_f64, |acc, c| {
            acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
        })
    };
    if let Some(oct) = text.strip_prefix("0o").filter(|d| digits(d, 8)) {
        return number(radix_value(oct, 8));
    }
    if let Some(hex) = text.strip_prefix("0x").filter(|d| digits(d, 16)) {
        return number(radix_value(hex, 16));
    }
    if digits(body, 10) {
        if let Ok(x) = text.parse::<f64>() {
            return number(x);
        }
    }
    if is_core_float(body) {
        if let Ok(x) = format!("{}{}", if sign < 0.0 { "-" } else { "" }, body)
            .replace("e+", "e")
            .replace("E+", "e")
            .parse::<f64>()
        {
            return number(x);
        }
    }
    (Value::String(text.to_string()), text.to_string())
}

/// YAML 1.2 core floats without a sign: `.5`, `1.`, `1.5`, `1e3`, `1.0e-3`.
fn is_core_float(body: &str) -> bool {
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let mantissa_ok = match mantissa.split_once('.') {
        Some((int, frac)) => {
            (!int.is_empty() || !frac.is_empty())
                && int.chars().all(|c| c.is_ascii_digit())
                && frac.chars().all(|c| c.is_ascii_digit())
        }
        None => {
            exponent.is_some()
                && !mantissa.is_empty()
                && mantissa.chars().all(|c| c.is_ascii_digit())
        }
    };
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
    });
    mantissa_ok && exponent_ok
}

/// JavaScript's `String(number)` (ECMAScript Number::toString): the shortest
/// digits that read back as `x`, in fixed notation from 1e-6 up to below 1e21
/// and in exponent notation (`1e+21`, `2.5e-7`) outside it.
fn js_number_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if x < 0.0 {
        return format!("-{}", js_number_string(-x));
    }
    // `{:e}` is Rust's shortest round-trip form: `2.5e-7`, `1e21`.
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').expect("exponent form");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().expect("exponent") + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{sign}{}", e.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    }
}

/// js-yaml 3 integers: decimal with `_`, `0b`, `0x`, and a leading `0` for octal.
fn resolve_int(text: &str) -> Option<i64> {
    let (neg, body) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') {
        return None;
    }
    let digits = body.replace('_', "");
    let (radix, digits) = if let Some(d) = digits.strip_prefix("0b") {
        (2, d.to_string())
    } else if let Some(d) = digits.strip_prefix("0x") {
        (16, d.to_string())
    } else if digits.len() > 1 && digits.starts_with('0') {
        (8, digits[1..].to_string())
    } else {
        (10, digits)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let n = i64::from_str_radix(&digits, radix).ok()?;
    Some(if neg { -n } else { n })
}

/// `1.5`, `-.5`, `1e3`, `1.0e-3` (js-yaml 3 also needs digits before `e`).
fn is_float(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let mantissa_ok = match mantissa.split_once('.') {
        Some((int, frac)) => {
            (!int.is_empty() || !frac.is_empty())
                && int.chars().all(|c| c.is_ascii_digit() || c == '_')
                && frac.chars().all(|c| c.is_ascii_digit() || c == '_')
        }
        None => {
            exponent.is_some()
                && !mantissa.is_empty()
                && mantissa.chars().all(|c| c.is_ascii_digit())
        }
    };
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
    });
    mantissa_ok && exponent_ok && body.chars().any(|c| c.is_ascii_digit())
}

/// js-yaml 3's two timestamp patterns, exactly: a bare date, or a date with
/// a full time. Anything else that merely starts with a date is text.
fn is_timestamp(text: &str) -> bool {
    static PATTERNS: OnceLock<[Regex; 2]> = OnceLock::new();
    let [date, date_time] = PATTERNS.get_or_init(|| {
        [
            Regex::new(r"^[0-9]{4}-[0-9][0-9]-[0-9][0-9]$").expect("date pattern"),
            Regex::new(
                r"^[0-9]{4}-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?$",
            )
            .expect("timestamp pattern"),
        ]
    });
    date.is_match(text) || date_time.is_match(text)
}

// ── 3. schema → model ────────────────────────────────────────────────────────

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA_V2).expect("schema is JSON");
        jsonschema::draft7::new(&schema).expect("schema compiles")
    })
}

fn validator_v1() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA_V1).expect("schema is JSON");
        jsonschema::draft7::new(&schema).expect("schema compiles")
    })
}

/// The last segment of a pointer: the field name in messages.
fn field_of(pointer: &str) -> &str {
    pointer.rsplit('/').next().unwrap_or("")
}

fn list(value: &Value) -> String {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), String::from))
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

fn type_name(kind: &TypeKind) -> String {
    match kind {
        TypeKind::Single(t) => match t.as_str() {
            "array" => "a list".into(),
            "object" => "a mapping".into(),
            "integer" => "a whole number".into(),
            "string" => "text".into(),
            other => format!("a {other}"),
        },
        TypeKind::Multiple(set) => set
            .iter()
            .map(|t| t.as_str().to_string())
            .collect::<Vec<_>>()
            .join(" or "),
    }
}

fn validate(schema: &jsonschema::Validator, value: &Value, index: &LineIndex) -> Vec<ParseError> {
    let mut out: Vec<ParseError> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for error in schema.iter_errors(value) {
        let pointer = error.instance_path().to_string();
        let messages: Vec<String> = match error.kind() {
            ValidationErrorKind::Required { property } => {
                vec![msg::missing_field(property.as_str().unwrap_or_default())]
            }
            ValidationErrorKind::AdditionalProperties { unexpected } => {
                unexpected.iter().map(|f| msg::unknown_field(f)).collect()
            }
            ValidationErrorKind::Enum { options } => {
                vec![msg::allowed_values(field_of(&pointer), &list(options))]
            }
            ValidationErrorKind::Constant { expected_value } => {
                vec![msg::must_equal(
                    field_of(&pointer),
                    &expected_value.to_string(),
                )]
            }
            ValidationErrorKind::Pattern { pattern } => {
                vec![msg::pattern(field_of(&pointer), pattern)]
            }
            ValidationErrorKind::OneOfNotValid { .. }
            | ValidationErrorKind::OneOfMultipleValid { .. } => vec![msg::DOCKER_TARGET.into()],
            ValidationErrorKind::Not { .. } => vec![msg::KIND_FIELDS.into()],
            ValidationErrorKind::AnyOf { .. } => vec![msg::SCALAR.into()],
            ValidationErrorKind::Type { kind } => {
                vec![msg::wrong_type(field_of(&pointer), &type_name(kind))]
            }
            ValidationErrorKind::Minimum { limit } => vec![msg::at_least(&limit.to_string())],
            ValidationErrorKind::Maximum { limit } => vec![msg::at_most(&limit.to_string())],
            ValidationErrorKind::MinItems { limit } => vec![msg::min_items(*limit)],
            ValidationErrorKind::MinLength { .. } => vec![msg::EMPTY_TEXT.into()],
            ValidationErrorKind::UniqueItems => vec![msg::UNIQUE_ITEMS.into()],
            _ => vec![error.to_string()],
        };
        for message in messages {
            if seen.insert((pointer.clone(), message.clone())) {
                out.push(ParseError {
                    line: index.line(&pointer),
                    message,
                });
            }
        }
    }
    out
}

// The schema has accepted `value`, so a lookup below cannot miss. If one does
// all the same, it is an internal error naming the pointer, never a default:
// a silent 0 or "" would turn a parser bug into a wrong booking.

type Conv<T> = Result<T, ParseError>;

fn internal(pointer: &str) -> ParseError {
    ParseError {
        line: 1,
        message: msg::internal(pointer),
    }
}

fn get<'a>(v: &'a Value, at: &str, key: &str) -> Conv<&'a Value> {
    v.get(key).ok_or_else(|| internal(&format!("{at}/{key}")))
}

fn text(v: &Value, at: &str, key: &str) -> Conv<String> {
    get(v, at, key)?
        .as_str()
        .map(String::from)
        .ok_or_else(|| internal(&format!("{at}/{key}")))
}

fn opt_text(v: &Value, at: &str, key: &str) -> Conv<Option<String>> {
    match v.get(key) {
        None => Ok(None),
        Some(_) => text(v, at, key).map(Some),
    }
}

fn number<T: TryFrom<u64>>(v: &Value, at: &str) -> Conv<T> {
    v.as_u64()
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| internal(at))
}

/// The items of an optional list, each with its pointer.
fn items<'a>(v: &'a Value, at: &str, key: &str) -> Conv<Vec<(String, &'a Value)>> {
    match v.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list
            .iter()
            .enumerate()
            .map(|(i, item)| (format!("{at}/{key}/{i}"), item))
            .collect()),
        Some(_) => Err(internal(&format!("{at}/{key}"))),
    }
}

fn each<T>(v: &Value, at: &str, key: &str, f: impl Fn(&Value, &str) -> Conv<T>) -> Conv<Vec<T>> {
    items(v, at, key)?
        .into_iter()
        .map(|(ptr, item)| f(item, &ptr))
        .collect()
}

/// A scalar as text: `2` stays `2`, `true` stays `true`.
fn scalar_text(v: &Value, at: &str) -> Conv<String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(v.to_string()),
        _ => Err(internal(at)),
    }
}

fn to_registry(v: &Value) -> Conv<Registry> {
    let allocation = get(v, "", "allocation")?;
    let (release, system_paths) = match v.get("settings") {
        None => (ReleasePolicy::default(), Vec::new()),
        Some(s) => (
            match s.get("release") {
                None => ReleasePolicy::default(),
                Some(r) => r
                    .as_str()
                    .and_then(ReleasePolicy::from_name)
                    .ok_or_else(|| internal("/settings/release"))?,
            },
            each(s, "/settings", "system_paths", scalar_text)?,
        ),
    };
    Ok(Registry {
        version: number(get(v, "", "version")?, "/version")?,
        settings: Settings {
            release,
            system_paths,
        },
        allocation: Allocation {
            block_size: number(
                get(allocation, "/allocation", "block_size")?,
                "/allocation/block_size",
            )?,
            first_block: number(
                get(allocation, "/allocation", "first_block")?,
                "/allocation/first_block",
            )?,
        },
        avoid: each(v, "", "avoid", |a, at| {
            Ok(Avoid {
                ports: each(a, at, "ports", number)?,
                reason: text(a, at, "reason")?,
                checked: opt_text(a, at, "checked")?,
            })
        })?,
        projects: each(v, "", "projects", to_project)?,
    })
}

fn to_project(p: &Value, at: &str) -> Conv<Project> {
    Ok(Project {
        id: text(p, at, "id")?,
        title: text(p, at, "title")?,
        path: opt_text(p, at, "path")?,
        blocks: each(p, at, "blocks", number)?,
        services: each(p, at, "services", to_service)?,
        activities: each(p, at, "activities", to_activity)?,
        archive: each(p, at, "archive", to_activity)?,
        notes: each(p, at, "notes", |n, at| {
            Ok(Note {
                date: text(n, at, "date")?,
                note: text(n, at, "note")?,
            })
        })?,
    })
}

fn to_activity(a: &Value, at: &str) -> Conv<Activity> {
    Ok(Activity {
        id: text(a, at, "id")?,
        title: text(a, at, "title")?,
        opened: text(a, at, "opened")?,
        released: opt_text(a, at, "released")?,
        services: each(a, at, "services", to_service)?,
    })
}

fn to_service(s: &Value, at: &str) -> Conv<Service> {
    let kind = match text(s, at, "kind")?.as_str() {
        "process" => ServiceKind::Process {
            cmd: each(s, at, "cmd", scalar_text)?,
            cwd: opt_text(s, at, "cwd")?,
        },
        "docker" => match s.get("compose") {
            Some(c) => {
                let at = format!("{at}/compose");
                ServiceKind::Docker(DockerTarget::Compose {
                    file: text(c, &at, "file")?,
                    service: text(c, &at, "service")?,
                })
            }
            None => ServiceKind::Docker(DockerTarget::Container(text(s, at, "container")?)),
        },
        "reserved" => ServiceKind::Reserved,
        _ => return Err(internal(&format!("{at}/kind"))),
    };
    let env = match s.get("env") {
        None => Default::default(),
        Some(Value::Object(m)) => m
            .iter()
            .map(|(k, v)| {
                Ok((
                    k.clone(),
                    scalar_text(v, &format!("{at}/env/{}", escape(k)))?,
                ))
            })
            .collect::<Conv<_>>()?,
        Some(_) => return Err(internal(&format!("{at}/env"))),
    };
    Ok(Service {
        port: number(get(s, at, "port")?, &format!("{at}/port"))?,
        id: text(s, at, "id")?,
        title: opt_text(s, at, "title")?,
        kind,
        env,
        health: match s.get("health") {
            None => None,
            Some(h) => Some(Health {
                http: text(h, &format!("{at}/health"), "http")?,
            }),
        },
        outside_block: opt_text(s, at, "outside_block")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> &'static str {
        match resolve_scalar(text, true, None) {
            Resolved::Null => "null",
            Resolved::Bool(_) => "bool",
            Resolved::Int(_) => "int",
            Resolved::Float(_) => "float",
            Resolved::Date => "date",
            Resolved::Str => "str",
        }
    }

    #[test]
    fn plain_scalars_resolve_like_js_yaml_3() {
        for (text, expected) in [
            ("~", "null"),
            ("null", "null"),
            ("true", "bool"),
            ("FALSE", "bool"),
            ("yes", "str"),
            ("41000", "int"),
            ("41_000", "int"),
            ("0x10", "int"),
            ("0755", "int"),
            ("-3", "int"),
            ("1.5", "float"),
            ("1e3", "int"),
            ("1.5e3", "int"),
            ("1.5e-3", "float"),
            (".inf", "float"),
            ("2026-11-26", "date"),
            ("2026-11-26T10:00:00Z", "date"),
            ("2026-1-2", "str"),
            ("npm", "str"),
            ("--port", "str"),
            ("1.2.3", "str"),
            ("serve", "str"),
        ] {
            assert_eq!(kind(text), expected, "{text}");
        }
        assert!(matches!(resolve_int("0755"), Some(493)));
    }

    #[test]
    fn timestamps_match_js_yaml_3_exactly() {
        for t in [
            "2026-11-26",
            "2026-11-26T10:00:00",
            "2026-11-26t10:00:00Z",
            "2026-1-2T3:04:05",
            "2026-11-26 10:00:00.5 +03:00",
            "2026-11-26\t10:00:00 -3",
        ] {
            assert!(is_timestamp(t), "{t}");
        }
        for t in [
            "2026-11-26 demo",
            "2026-11-26T10:00",
            "2026-1-2",
            "2026-11-26T10:00:00 demo",
            "2026-11-26T10:00:00+0300",
            "202-11-26",
        ] {
            assert!(!is_timestamp(t), "{t}");
        }
    }

    #[test]
    fn integral_float_is_an_integer() {
        assert!(matches!(
            resolve_scalar("41000.0", true, None),
            Resolved::Int(41000)
        ));
        assert!(matches!(
            resolve_scalar("1.5", true, None),
            Resolved::Float(_)
        ));
    }

    #[test]
    fn converter_never_defaults_a_missing_value() {
        // Values the schema guarantees: a lookup that misses is an internal
        // error, never a silent 0 or "".
        let e = to_registry(&serde_json::json!({ "version": 2, "projects": [] })).unwrap_err();
        assert!(e.message.contains("/allocation"), "{}", e.message);
        let bad_port = serde_json::json!({
            "version": 2,
            "allocation": { "block_size": 10, "first_block": 41000 },
            "projects": [{ "id": "a", "title": "A", "blocks": [41000.5], "services": [] }]
        });
        assert!(to_registry(&bad_port)
            .unwrap_err()
            .message
            .contains("/projects/0/blocks/0"));
    }

    #[test]
    fn quoted_scalars_are_strings() {
        assert!(matches!(
            resolve_scalar("2026-11-26", false, None),
            Resolved::Str
        ));
        assert!(matches!(
            resolve_scalar("41000", false, None),
            Resolved::Str
        ));
    }
}
