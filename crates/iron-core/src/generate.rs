use crate::edit::{self, Edit, Member, Value};
use iron_config::diag::Report;
use iron_config::schema::{self, FieldSpec, Location, Shape, ALARM_FIELDS, COMMANDS, CONNECTIONS, RULE_FIELDS, TAGS};
use iron_config::yaml::{self, Node};
use iron_config::{validate, Files};
use iron_domain::path::{is_path_segment, PathError};
use iron_domain::source::{from_datasheet, parse_modbus, Table};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Area(Location),
    Under { location: Location, field: &'static str },
    TopLevel(Location),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Primitive {
    pub name: &'static str,
    pub form: &'static str,
    pub fields: &'static [FieldSpec],
    pub place: Place,
}

pub const PRIMITIVES: [Primitive; 5] = [
    Primitive { name: "tag", form: "AREA.TAG", fields: TAGS.fields, place: Place::Area(TAGS.location) },
    Primitive {
        name: "alarm",
        form: "AREA.TAG.ALARM",
        fields: &ALARM_FIELDS,
        place: Place::Under { location: TAGS.location, field: "alarms" },
    },
    Primitive { name: "command", form: "AREA.COMMAND", fields: COMMANDS.fields, place: Place::Area(COMMANDS.location) },
    Primitive {
        name: "rule",
        form: "AREA.COMMAND.RULE",
        fields: &RULE_FIELDS,
        place: Place::Under { location: COMMANDS.location, field: "rules" },
    },
    Primitive { name: "connection", form: "NAME", fields: CONNECTIONS.fields, place: Place::TopLevel(CONNECTIONS.location) },
];

const HOST_ARGUMENT: &str = "connection";
const DIFF_CONTEXT: usize = 3;

impl Primitive {
    #[must_use]
    pub fn find(name: &str) -> Option<&'static Primitive> {
        PRIMITIVES.iter().find(|p| p.name == name)
    }

    pub fn arguments(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.fields.iter().filter(|f| matches!(f.shape, Shape::Text | Shape::Number | Shape::Bool | Shape::Literal)).map(|f| f.name)
    }

    fn takes_host(&self) -> bool {
        self.place == Place::Area(TAGS.location)
    }
}

#[must_use]
pub fn flag(field: &str) -> String {
    format!("--{}", field.replace('_', "-"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub primitive: &'static Primitive,
    pub path: Vec<String>,
    pub fields: Vec<Member>,
    pub notes: Vec<String>,
}

impl Request {
    pub fn new(primitive: &'static Primitive, name: &str, given: &BTreeMap<String, String>) -> Result<Request, String> {
        let path: Vec<String> = name.split('.').map(str::to_string).collect();
        if path.len() != primitive.form.split('.').count() {
            return Err(format!("{}: '{name}' is not {}", primitive.name, primitive.form));
        }
        if !path.iter().all(|segment| is_path_segment(segment)) {
            return Err(format!("{}: '{name}' is not {}; hint: {}", primitive.name, primitive.form, PathError::NotASegment));
        }
        let mut given = given.clone();
        let host = given.remove(HOST_ARGUMENT);
        if let Some(unknown) = given.keys().find(|k| !primitive.arguments().any(|a| a == k.as_str())) {
            let known: Vec<String> = primitive.arguments().map(flag).collect();
            return Err(format!("{}: {} is not a {} field; fields: {}", primitive.name, flag(unknown), primitive.name, known.join(" ")));
        }
        let mut notes = Vec::new();
        if primitive.takes_host() {
            convert_datasheet_source(&mut given, host, &mut notes)?;
            assume_type(&mut given, &mut notes);
        } else if host.is_some() {
            return Err(format!("{}: --{HOST_ARGUMENT} is only for a tag's datasheet --source", primitive.name));
        }
        let fields = primitive
            .fields
            .iter()
            .filter_map(|f| given.get(f.name).map(|text| value(f, text).map(|v| Member::new(f.name, v))))
            .collect::<Result<_, _>>()?;
        Ok(Request { primitive, path, fields, notes })
    }
}

fn convert_datasheet_source(given: &mut BTreeMap<String, String>, host: Option<String>, notes: &mut Vec<String>) -> Result<(), String> {
    let datasheet = given.get("source").and_then(|s| from_datasheet(s).map(|at| (s.clone(), at)));
    match (datasheet, host) {
        (Some((address, (table, at))), Some(host)) => {
            let uri = format!("modbus://{host}/{}/{at}", table.name());
            notes.push(format!("converted datasheet address {address} to {uri} (zero-based)"));
            given.insert("source".into(), uri);
            Ok(())
        }
        (Some((address, _)), None) => {
            Err(format!("tag: --source {address} is a datasheet address; add --{HOST_ARGUMENT} HOST to convert it, or give a source URI"))
        }
        (None, Some(_)) => Err(format!("tag: --{HOST_ARGUMENT} only converts a datasheet --source such as 40012")),
        (None, None) => Ok(()),
    }
}

fn assume_type(given: &mut BTreeMap<String, String>, notes: &mut Vec<String>) {
    if given.contains_key("type") {
        return;
    }
    if let Some(ty) = given.get("source").and_then(|s| default_type(s)) {
        notes.push(format!("assumed type {ty} (no --type given); check it"));
        given.insert("type".into(), ty.into());
    }
}

#[must_use]
pub fn default_type(source: &str) -> Option<&'static str> {
    let table = parse_modbus(source).ok()?.table;
    Some(if matches!(table, Table::Coil | Table::Discrete) { "bool" } else { "float32" })
}

fn value(field: &FieldSpec, text: &str) -> Result<Value, String> {
    let (root, problems) = yaml::parse(&format!("k: {text}\n"));
    let node = root.as_ref().and_then(|r| r.get("k")).filter(|_| problems.is_empty());
    let (fits, expected) = match field.shape {
        Shape::Number => (node.is_some_and(is_number_or_numbers), "is not a number or a list of numbers; hint: write 8 or \"[0, 100]\""),
        Shape::Bool => (node.and_then(Node::as_bool).is_some(), "is not true or false; hint: write true or false"),
        Shape::Literal => {
            (node.is_some_and(|n| n.as_bool().is_some() || n.as_f64().is_some()), "is not a number, true, or false; hint: write 50 or true")
        }
        _ => return Ok(Value::Text(text.into())),
    };
    match node {
        Some(node) if fits => Ok(node.to_value()),
        _ => Err(format!("{} '{text}' {expected}", flag(field.name))),
    }
}

fn is_number_or_numbers(node: &Node) -> bool {
    match node.items() {
        Some(items) => items.iter().all(|item| item.as_f64().is_some()),
        None => node.as_f64().is_some(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub file: String,
    pub changed: Files,
    pub report: Report,
}

pub fn generate(files: &Files, request: &Request) -> Result<Generated, Report> {
    let entry = Value::Map(request.fields.clone());
    let (area, key) = (&request.path[0], request.path[request.path.len() - 1].clone());
    let edit = match request.primitive.place {
        Place::Area(location) => add_to_area(&mut homes(files, location), location, area, &key, entry),
        Place::Under { location, field } => add_under(files, location, field, &request.path, entry),
        Place::TopLevel(location) => Edit::Add { file: location.path().into(), path: vec![], key, value: entry },
    };
    let changed = edit::apply(files, std::slice::from_ref(&edit))?;
    let mut after = files.clone();
    after.extend(changed.clone());
    Ok(Generated { file: edit.file().to_string(), changed, report: validate(&after) })
}

fn add_under(files: &Files, location: Location, field: &str, path: &[String], entry: Value) -> Edit {
    let (owner, key) = (&path[..2], path[2].clone());
    let under: Vec<String> = owner.iter().cloned().chain([field.into()]).collect();
    match holder(files, location, owner) {
        Some((file, node)) if node.get(field).is_none() => {
            Edit::Add { file, path: owner.to_vec(), key: field.into(), value: Value::Map(vec![Member::new(key, entry)]) }
        }
        Some((file, _)) => Edit::Add { file, path: under, key, value: entry },
        None => {
            let file = homes(files, location).remove(&owner[0]).unwrap_or_else(|| format!("{}{}.yaml", location.path(), owner[0]));
            Edit::Add { file, path: under, key, value: entry }
        }
    }
}

fn holder(files: &Files, location: Location, path: &[String]) -> Option<(String, Node)> {
    files.iter().filter(|(f, _)| location.holds(f) && schema::is_yaml(f)).find_map(|(file, src)| {
        let root = yaml::parse(src).0?;
        let node = path.iter().try_fold(&root, |n, k| n.get(k))?;
        Some((file.clone(), node.clone()))
    })
}

#[must_use]
pub fn homes(files: &Files, location: Location) -> BTreeMap<String, String> {
    let mut homes = BTreeMap::new();
    for (file, src) in files.iter().filter(|(f, _)| location.holds(f) && schema::is_yaml(f)) {
        if let (Some(root), _) = yaml::parse(src) {
            for e in root.entries().unwrap_or_default() {
                homes.entry(e.key.clone()).or_insert_with(|| file.clone());
            }
        }
    }
    homes
}

pub fn add_to_area(homes: &mut BTreeMap<String, String>, location: Location, area: &str, key: &str, value: Value) -> Edit {
    match homes.get(area) {
        Some(file) => Edit::Add { file: file.clone(), path: vec![area.into()], key: key.into(), value },
        None => {
            let file = format!("{}{area}.yaml", location.path());
            homes.insert(area.into(), file.clone());
            Edit::Add { file, path: vec![], key: area.into(), value: Value::Map(vec![Member::new(key, value)]) }
        }
    }
}

#[must_use]
pub fn diff(file: &str, before: &str, after: &str) -> String {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (gone, added) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let (before, after) = (&old[head.saturating_sub(DIFF_CONTEXT)..head], &old[old.len() - tail..][..tail.min(DIFF_CONTEXT)]);
    let (old_count, new_count) = (before.len() + gone.len() + after.len(), before.len() + added.len() + after.len());
    let start = |count: usize| if count == 0 { head - before.len() } else { head - before.len() + 1 };
    let mut out = format!("--- a/{file}\n+++ b/{file}\n@@ -{},{old_count} +{},{new_count} @@\n", start(old_count), start(new_count));
    let lines = before.iter().map(|l| (' ', l)).chain(gone.iter().map(|l| ('-', l))).chain(added.iter().map(|l| ('+', l)));
    lines.chain(after.iter().map(|l| (' ', l))).for_each(|(mark, l)| out.push_str(&format!("{mark}{l}\n")));
    out
}
