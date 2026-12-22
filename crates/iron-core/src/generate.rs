use crate::edit::{self, priority_number, Edit, Inherited, Member, Value};
use crate::{first_scenario, screen, starters};
use iron_config::dashboard::starting_point;
use iron_config::diag::Report;
use iron_config::protocol::{mqtt, s7};
use iron_config::schema::{
    self, in_package, FieldSpec, Location, Shape, ALARM_FIELDS, COMMANDS, CONNECTIONS, DASHBOARDS, INSTANCES, INSTANCE_FIELDS, RULE_FIELDS,
    SCENARIOS_DIR, TAGS, TYPES,
};
use iron_config::yaml::{self, Node, Span};
use iron_config::{check, validate, Files};
use iron_domain::path::{is_path_segment, PathError};
use iron_domain::source::{from_datasheet, parse_modbus, Table};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Area(Location),
    Under { location: Location, field: &'static str },
    TopLevel(Location),
    OwnFile(Location),
    Screen(Location),
    Instance,
    Scenario,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Primitive {
    pub name: &'static str,
    pub form: &'static str,
    pub fields: &'static [FieldSpec],
    pub place: Place,
}

pub const PRIMITIVES: [Primitive; 9] = [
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
    Primitive { name: "type", form: "NAME", fields: TYPES.fields, place: Place::OwnFile(TYPES.location) },
    Primitive { name: "instance", form: "NAME", fields: &INSTANCE_FIELDS, place: Place::Instance },
    Primitive { name: "dashboard", form: "NAME", fields: DASHBOARDS.fields, place: Place::Screen(DASHBOARDS.location) },
    Primitive { name: "scenario", form: "NAME", fields: &[], place: Place::Scenario },
];

const HOST_ARGUMENT: &str = "connection";
const STARTER_ARGUMENT: &str = "starter";
const PARAMS_ARGUMENT: &str = "params";
const DIFF_CONTEXT: usize = 3;
const DIFF_CELLS: usize = 4_000_000;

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
    starter: Option<&'static str>,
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
        if primitive.takes_host() && path[0] == INSTANCES {
            return Err(format!("tag: '{INSTANCES}' is reserved for instances of device types; hint: iron generate instance NAME"));
        }
        let mut given = given.clone();
        let host = given.remove(HOST_ARGUMENT);
        let starter = given.remove(STARTER_ARGUMENT);
        let params = given.remove(PARAMS_ARGUMENT);
        if let Some(unknown) = given.keys().find(|k| !primitive.arguments().any(|a| a == k.as_str())) {
            let known: Vec<String> = primitive.arguments().map(flag).collect();
            let known = if known.is_empty() { vec!["none".to_string()] } else { known };
            return Err(format!("{}: {} is not a {} field; fields: {}", primitive.name, flag(unknown), primitive.name, known.join(" ")));
        }
        let mut notes = Vec::new();
        if primitive.takes_host() {
            convert_datasheet_source(&mut given, host, &mut notes)?;
            assume_type(&mut given, &mut notes);
        } else if host.is_some() {
            return Err(format!("{}: --{HOST_ARGUMENT} is only for a tag's datasheet --source", primitive.name));
        }
        if starter.is_some() && !matches!(primitive.place, Place::OwnFile(_)) {
            return Err(format!("{}: --{STARTER_ARGUMENT} copies a starter device type; it is only for type", primitive.name));
        }
        if params.is_some() && primitive.place != Place::Instance {
            return Err(format!("{}: --{PARAMS_ARGUMENT} fills in a device type's parameters; it is only for instance", primitive.name));
        }
        let starter = match (primitive.place, starter, given.contains_key("extends")) {
            (Place::OwnFile(_), Some(name), _) => Some(starters::find(&name).ok_or_else(|| unknown_starter(&name))?),
            (Place::OwnFile(_), None, false) => Some(starters::BLANK),
            _ => None,
        };
        let mut fields: Vec<Member> = primitive
            .fields
            .iter()
            .filter_map(|f| given.get(f.name).map(|text| value(f, text).map(|v| Member::new(f.name, v))))
            .collect::<Result<_, _>>()?;
        if let Some(params) = params {
            fields.extend(parameters(&params)?);
        }
        Ok(Request { primitive, path, fields, notes, starter })
    }
}

fn unknown_starter(name: &str) -> String {
    format!("type: no starter type '{name}'; starters: {}", starters::NAMES.join(", "))
}

fn parameters(text: &str) -> Result<Vec<Member>, String> {
    let wrong = || format!("--{PARAMS_ARGUMENT} '{text}' is not a list of NAME: VALUE; hint: write \"plc: plc_01, base: 0x0100\"");
    let (root, problems) = yaml::parse(&format!("k: {{ {text} }}\n"));
    let entries = root.as_ref().and_then(|r| r.get("k")).and_then(Node::entries).filter(|_| problems.is_empty()).ok_or_else(wrong)?;
    if entries.iter().any(|e| e.value.span.start == e.value.span.end || INSTANCE_FIELDS.iter().any(|f| f.name == e.key)) {
        return Err(wrong());
    }
    Ok(entries.iter().map(|e| Member::new(e.key.clone(), e.value.to_value())).collect())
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
    if let Ok(address) = s7::parse(source) {
        return address.item.size.types().first().map(|ty| ty.name());
    }
    if let Ok(address) = mqtt::parse(source) {
        return address.words.map(|_| "bool");
    }
    let table = parse_modbus(source).ok()?.table;
    Some(if matches!(table, Table::Coil | Table::Discrete) { "bool" } else { "float32" })
}

fn value(field: &FieldSpec, text: &str) -> Result<Value, String> {
    let text = priority_number(field.name, text);
    let (root, problems) = yaml::parse(&format!("k: {text}\n"));
    let node = root.as_ref().and_then(|r| r.get("k")).filter(|_| problems.is_empty());
    let (fits, expected) = match field.shape {
        Shape::Number => {
            let (kind, fits, hint) = number(field.name);
            (node.is_some_and(fits), format!("is not {kind}; hint: write {hint}"))
        }
        Shape::Bool => (node.and_then(Node::as_bool).is_some(), "is not true or false; hint: write true or false".to_string()),
        Shape::Literal => {
            let fits = node.is_some_and(|n| n.as_bool().is_some() || n.as_f64().is_some());
            (fits, "is not a number, true, or false; hint: write 50 or true".to_string())
        }
        _ => return Ok(Value::Text(text.into())),
    };
    match node {
        Some(node) if fits => Ok(node.to_value()),
        _ => Err(format!("{} '{text}' {expected}", flag(field.name))),
    }
}

fn number(field: &str) -> (&'static str, fn(&Node) -> bool, &'static str) {
    let one: fn(&Node) -> bool = |node| node.as_f64().is_some();
    match field {
        "range" | "limits" => {
            ("a list of two numbers", |node| node.items().is_some_and(is_two_numbers), "\"[0, 100]\", the lowest and the highest")
        }
        "priority" => ("a priority", one, "1 (critical), 2 (high), 3 (medium), or 4 (low); P1 to P4 work too"),
        _ => ("a number", one, "a number such as 8, without its unit"),
    }
}

fn is_two_numbers(items: &[Node]) -> bool {
    items.len() == 2 && items.iter().all(|item| item.as_f64().is_some())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub file: String,
    pub changed: Files,
    pub report: Report,
    pub checks: Option<String>,
}

pub fn generate(files: &Files, request: &Request) -> Result<Generated, Report> {
    let entry = Value::Map(request.fields.clone());
    let (area, key) = (&request.path[0], request.path[request.path.len() - 1].clone());
    let edit = match request.primitive.place {
        Place::Area(location) => add_to_area(&mut homes(files, location), location, area, &key, entry),
        Place::Under { location, field } => {
            let entry_path = [&request.path[..2], &[field.to_string(), key]].concat();
            match Inherited::find(files, &entry_path) {
                Some(inherited) => add_to_instance(files, inherited, field, &request.path, entry)?,
                None => add_under(files, location, field, &request.path, entry)?,
            }
        }
        Place::Scenario => return new_scenario(files, request),
        Place::OwnFile(location) => return new_type(files, request, format!("{}{key}.yaml", location.path())),
        Place::Screen(location) => return new_dashboard(files, request, location),
        Place::Instance => add_instance(files, key, entry),
        Place::TopLevel(location) => Edit::Add { file: location.path().into(), path: vec![], key, value: entry },
    };
    let changed = edit::apply(files, std::slice::from_ref(&edit))?;
    let mut after = files.clone();
    after.extend(changed.clone());
    Ok(Generated { file: edit.file().to_string(), changed, report: validate(&after), checks: None })
}

fn new_type(files: &Files, request: &Request, file: String) -> Result<Generated, Report> {
    let name = &request.path[0];
    if let Some((file, src)) = files.iter().find(|(file, _)| schema::type_name(file) == Some(name)) {
        return Err(edit::refused(file, src, Span::default(), name, &format!("type '{name}' already exists")));
    }
    let set = |m: &Member| Edit::Set { file: file.clone(), path: vec![m.key.clone()], value: m.value.clone() };
    let edits: Vec<Edit> = request.fields.iter().map(set).collect();
    let mut after = files.clone();
    after.insert(file.clone(), request.starter.unwrap_or_default().to_string());
    after.extend(edit::apply(&after, &edits)?);
    let changed = Files::from([(file.clone(), after[&file].clone())]);
    Ok(Generated { file, changed, report: validate(&after), checks: None })
}

fn new_dashboard(files: &Files, request: &Request, location: Location) -> Result<Generated, Report> {
    let name = &request.path[0];
    let file = format!("{}{name}.yaml", location.path());
    let taken = [file.clone(), format!("{}{name}.yml", location.path())];
    if let Some((file, src)) = taken.iter().find_map(|file| files.get_key_value(file)) {
        return Err(edit::refused(file, src, Span::default(), name, &format!("dashboard '{name}' already exists")));
    }
    let project = check(files).project;
    let title = match (yaml::member(&request.fields, "title"), project.dashboards.get(name)) {
        (Some(title), _) => Some(title.clone()),
        (None, shown) => shown.and_then(|d| d.title.clone()).map(Value::Text),
    };
    let text = screen::yaml(title.as_ref(), &starting_point(&project, name));
    let changed = Files::from([(file.clone(), text)]);
    let mut after = files.clone();
    after.extend(changed.clone());
    let report = validate(&after);
    if report.is_valid() {
        Ok(Generated { file, changed, report, checks: None })
    } else {
        Err(report)
    }
}

fn new_scenario(files: &Files, request: &Request) -> Result<Generated, Report> {
    let name = &request.path[0];
    let file = format!("{SCENARIOS_DIR}{name}.yaml");
    if let Some(src) = files.get(&file) {
        return Err(edit::refused(&file, src, Span::default(), name, &format!("scenario '{name}' already exists")));
    }
    let report = validate(files);
    if !report.is_valid() {
        return Err(report);
    }
    let scenario = first_scenario::passing(files, &file, name).ok_or_else(|| {
        let hint = "Give the project one tag with a source, then run it again.";
        edit::refused_with(&file, "", Span::default(), name, "no tag here can be set by a scenario", hint)
    })?;
    Ok(Generated { file: file.clone(), changed: Files::from([(file, scenario.text)]), report, checks: Some(scenario.checks) })
}

fn add_instance(files: &Files, name: String, entry: Value) -> Edit {
    let project = check(files).project;
    let of = match &entry {
        Value::Map(fields) => yaml::member(fields, "type").cloned(),
        _ => None,
    };
    let own_file = |name: &str| format!("{}{name}.yaml", TAGS.location.path());
    let same_type: Vec<_> = project.instances.iter().filter(|(_, i)| Some(Value::Text(i.of.clone())) == of).collect();
    let a_file_each = !same_type.is_empty() && same_type.iter().all(|(name, i)| i.at.file == own_file(name));
    let shared = same_type.first().map(|(_, i)| i.at.file.clone()).or_else(|| homes(files, TAGS.location).remove(INSTANCES));
    match shared.filter(|_| !a_file_each) {
        Some(file) => Edit::Add { file, path: vec![INSTANCES.into()], key: name, value: entry },
        None => {
            let file = own_file(if a_file_each { &name } else { INSTANCES });
            Edit::Add { file, path: vec![], key: INSTANCES.into(), value: Value::Map(vec![Member::new(name, entry)]) }
        }
    }
}

fn add_to_instance(files: &Files, inherited: Inherited, field: &str, path: &[String], entry: Value) -> Result<Edit, Report> {
    if !inherited.exists(files) {
        return Ok(inherited.set(files, entry));
    }
    let owner = path[..2].join(".");
    let message = format!("{owner} already has '{}' from device type '{}'", path[2], inherited.of);
    let for_all = match in_package(&inherited.type_file) {
        Some((package, _)) => format!("The type is in package '{package}', which is not edited here."),
        None => format!("For every instance: change it in {}.", inherited.type_file),
    };
    let hint = format!("For this instance: iron edit set {owner}.{field}.{}.FIELD VALUE. {for_all}", path[2]);
    let src = files.get(&inherited.type_file).map_or("", String::as_str);
    Err(edit::refused_with(&inherited.type_file, src, Span::default(), &path.join("."), &message, &hint))
}

fn add_under(files: &Files, location: Location, field: &str, path: &[String], entry: Value) -> Result<Edit, Report> {
    let (owner, key) = (&path[..2], path[2].clone());
    let under: Vec<String> = owner.iter().cloned().chain([field.into()]).collect();
    match holder(files, location, owner) {
        Some((file, node)) if node.get(field).is_none() => {
            Ok(Edit::Add { file, path: owner.to_vec(), key: field.into(), value: Value::Map(vec![Member::new(key, entry)]) })
        }
        Some((file, _)) => Ok(Edit::Add { file, path: under, key, value: entry }),
        None => Err(no_owner(files, location, owner)),
    }
}

fn no_owner(files: &Files, location: Location, owner: &[String]) -> Report {
    let project = check(files).project;
    let (what, in_area): (&str, Vec<String>) = if location == COMMANDS.location {
        ("command", project.commands.keys().filter(|path| path.area().as_str() == owner[0]).map(ToString::to_string).collect())
    } else {
        ("tag", project.tags.keys().filter(|path| path.area().as_str() == owner[0]).map(ToString::to_string).collect())
    };
    let known = if in_area.is_empty() { "none".to_string() } else { in_area.join(", ") };
    let file = homes(files, location).remove(&owner[0]).unwrap_or_else(|| format!("{}{}.yaml", location.path(), owner[0]));
    let src = files.get(&file).map_or("", String::as_str);
    let name = owner.join(".");
    let hint = format!("The {what}s of {}: {known}. A new one: iron generate {what} {name}, its fields in iron help generate.", owner[0]);
    edit::refused_with(&file, src, Span::default(), &name, &format!("there is no {what} '{name}'"), &hint)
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
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let rows = rows(&old, &new);
    let mut out = format!("--- a/{file}\n+++ b/{file}\n");
    let (mut at, mut old_line, mut new_line) = (0, 0, 0);
    while let Some(first) = rows[at..].iter().position(|(mark, _)| *mark != ' ').map(|offset| at + offset) {
        let start = first.saturating_sub(DIFF_CONTEXT).max(at);
        let mut end = first;
        while let Some(next) = rows[end..].iter().take(2 * DIFF_CONTEXT + 1).position(|(mark, _)| *mark != ' ') {
            end += next + 1;
        }
        let end = (end + DIFF_CONTEXT).min(rows.len());
        let count = |rows: &[(char, &str)], other: char| rows.iter().filter(|(mark, _)| *mark != other).count();
        old_line += count(&rows[at..start], '+');
        new_line += count(&rows[at..start], '-');
        let hunk = &rows[start..end];
        let (old_count, new_count) = (count(hunk, '+'), count(hunk, '-'));
        let shown = |line: usize, count: usize| if count == 0 { line } else { line + 1 };
        out.push_str(&format!("@@ -{},{old_count} +{},{new_count} @@\n", shown(old_line, old_count), shown(new_line, new_count)));
        hunk.iter().for_each(|(mark, line)| out.push_str(&format!("{mark}{line}\n")));
        old_line += old_count;
        new_line += new_count;
        at = end;
    }
    out
}

fn rows<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (gone, added) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut rows: Vec<(char, &str)> = old[..head].iter().map(|line| (' ', *line)).collect();
    let (mut i, mut j) = (0, 0);
    if gone.len() * added.len() <= DIFF_CELLS {
        let width = added.len() + 1;
        let mut common = vec![0_u32; (gone.len() + 1) * width];
        for i in (0..gone.len()).rev() {
            for j in (0..added.len()).rev() {
                common[i * width + j] = if gone[i] == added[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
        while i < gone.len() && j < added.len() {
            if gone[i] == added[j] {
                rows.push((' ', gone[i]));
                (i, j) = (i + 1, j + 1);
            } else if common[(i + 1) * width + j] >= common[i * width + j + 1] {
                rows.push(('-', gone[i]));
                i += 1;
            } else {
                rows.push(('+', added[j]));
                j += 1;
            }
        }
    }
    rows.extend(gone[i..].iter().map(|line| ('-', *line)));
    rows.extend(added[j..].iter().map(|line| ('+', *line)));
    rows.extend(old[old.len() - tail..].iter().map(|line| (' ', *line)));
    rows
}
