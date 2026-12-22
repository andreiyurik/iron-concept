use super::inherited::{set_with_parents, Inherited};
use super::{inline, path, wire, Edit, Value};
use iron_config::mimic::is_mimic_file;
use iron_config::schema::{self, in_package, FileKind, Kind, Location, Shape, INSTANCES, INSTANCE_FIELDS};
use iron_config::yaml::{self, Node};
use iron_config::{file_hash, Files};
use serde_json::{Map, Value as Json};

const KEYS: [&str; 4] = ["op", "ref", "value", "file"];
const NO_SUCH_OP: &str = "edit: 'op' is set, add, or remove";

pub fn parse(files: &Files, edit: &Json) -> Result<Edit, String> {
    let object = edit.as_object().ok_or("an edit is an object such as {\"op\": \"set\", \"ref\": \"AREA.TAG.FIELD\", \"value\": \"…\"}")?;
    let text = |key: &str| object.get(key).and_then(Json::as_str);
    if text("file").is_some_and(is_mimic_file) {
        return wire::parse(edit).map_err(|(_, message)| message);
    }
    if let Some(unknown) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("edit: unknown key '{unknown}'; an edit has {}", KEYS.join(", ")));
    }
    let target = text("ref").ok_or("edit: missing 'ref', the dotted path to change, such as zone_1.air_temperature.alarms.high.limit")?;
    let full = path(&target.replace('[', ".").replace(']', ""));
    let (key, parent) = full.split_last().ok_or("edit: 'ref' is empty")?;
    let given = text("file");
    let value = |file: &str, at: &[String]| -> Result<Value, String> {
        let raw = object.get("value").ok_or("edit: missing 'value'; use op remove to delete an entry")?;
        value_of(raw, shape_at(file, at), key).map_err(|e| format!("{target}: {e}"))
    };
    if object.contains_key("value") && text("op") == Some("remove") {
        return Err("edit: remove takes no 'value'".into());
    }
    if let Some(inherited) = given.map_or_else(|| Inherited::find(files, &full), |_| None) {
        return match text("op") {
            Some("add") if inherited.exists(files) => Err(format!(
                "'{target}' already exists: it comes from device type '{}'; use set to change it on this instance",
                inherited.of
            )),
            Some("set" | "add") => value(&inherited.file, &inherited.path).map(|value| inherited.set(files, value)),
            Some("remove") => Ok(inherited.remove(files)),
            _ => Err(NO_SUCH_OP.into()),
        };
    }
    let of_instance = full.len() > 2 && full[0] == INSTANCES;
    match text("op") {
        Some("set") if of_instance => {
            let file = given.map_or_else(|| locate(files, &full).or_else(|_| locate(files, &full[..2])), |f| Ok(f.to_string()))?;
            let value = value(&file, &full)?;
            Ok(set_with_parents(files, file, full, value))
        }
        Some("set") => {
            let file = given.map_or_else(|| locate(files, &full).or_else(|_| locate(files, parent)), |f| Ok(f.to_string()))?;
            Ok(Edit::Set { value: value(&file, &full)?, file, path: full })
        }
        Some("add") => {
            let file = given.map_or_else(|| locate(files, parent), |f| Ok(f.to_string()))?;
            Ok(Edit::Add { value: value(&file, &full)?, file, path: parent.to_vec(), key: key.clone() })
        }
        Some("remove") => Ok(Edit::Remove { file: given.map_or_else(|| locate(files, &full), |f| Ok(f.to_string()))?, path: full }),
        _ => Err(NO_SUCH_OP.into()),
    }
}

fn locate(files: &Files, wanted: &[String]) -> Result<String, String> {
    if wanted.is_empty() {
        return Err("a new top-level entry needs 'file', such as config/connections.yaml".into());
    }
    let editable =
        files.iter().filter(|(f, _)| in_package(f).is_none() && schema::is_yaml(f) && FileKind::of(f).is_some_and(|kind| kind.editable));
    let mut holders = Vec::new();
    let mut nearest: Option<(usize, &String, Vec<String>)> = None;
    for (file, src) in editable {
        let Some(root) = yaml::parse(src).0 else { continue };
        let (depth, node) = deepest(&root, wanted);
        if depth == wanted.len() {
            holders.push(file.as_str());
        } else if depth > nearest.as_ref().map_or(0, |(d, _, _)| *d) {
            let keys = match node.items() {
                Some(items) => vec![format!("{} items, counted from 0", items.len())],
                None => node.entries().unwrap_or_default().iter().map(|e| e.key.clone()).collect(),
            };
            nearest = Some((depth, file, keys));
        }
    }
    let name = wanted.join(".");
    match (holders.as_slice(), nearest) {
        ([one], _) => Ok((*one).to_string()),
        ([], Some((depth, file, keys))) => {
            Err(format!("nothing named '{name}'; '{}' in {file} holds: {}", wanted[..depth].join("."), keys.join(", ")))
        }
        ([], None) => Err(format!("nothing named '{name}'; `explain` without arguments lists the areas")),
        (several, _) => Err(format!("'{name}' is in {}; give the one you mean as 'file'", several.join(" and "))),
    }
}

fn deepest<'n>(root: &'n Node, wanted: &[String]) -> (usize, &'n Node) {
    let mut node = root;
    for (depth, key) in wanted.iter().enumerate() {
        match node.child(key) {
            Some(next) => node = next,
            None => return (depth, node),
        }
    }
    (wanted.len(), node)
}

fn shape_at(file: &str, path: &[String]) -> Option<Shape> {
    let kind = FileKind::of(file)?;
    let (entry_depth, fields) = match kind.location {
        _ if matches!(kind.kind, Kind::Types | Kind::Dashboards) => (0, kind.fields),
        _ if path.first().is_some_and(|first| first == INSTANCES) => (2, INSTANCE_FIELDS.as_slice()),
        Location::Directory(_) => (2, kind.fields),
        Location::File(_) => (1, kind.fields),
    };
    path.get(entry_depth..)?.iter().try_fold(Shape::Mapping(fields), |shape, key| match shape {
        Shape::Mapping(fields) => schema::find(fields, key).map(|f| f.shape),
        Shape::Named(fields) => Some(Shape::Mapping(fields)),
        Shape::Texts(_) => Some(Shape::Text),
        Shape::Steps(fields) => key.parse::<usize>().ok().map(|_| Shape::Mapping(fields)),
        _ => None,
    })
}

#[must_use]
pub fn priority_number<'t>(field: &str, text: &'t str) -> &'t str {
    match text.strip_prefix(['P', 'p']) {
        Some(number @ ("1" | "2" | "3" | "4")) if field == "priority" => number,
        _ => text,
    }
}

fn value_of(raw: &Json, shape: Option<Shape>, field: &str) -> Result<Value, String> {
    let text = match raw {
        Json::String(text) => priority_number(field, text).to_string(),
        other => flow(other)?,
    };
    if shape == Some(Shape::Text) {
        return Ok(Value::Text(text));
    }
    let (root, problems) = yaml::parse(&format!("k: {text}\n"));
    match root.as_ref().and_then(|r| r.get("k")).filter(|_| problems.is_empty()) {
        Some(node) => Ok(node.to_value()),
        None => Err(format!("'{text}' is not one value; write 34, true, [0, 100], or {{ limit: 8, priority: 2, message: \"High\" }}")),
    }
}

fn flow(value: &Json) -> Result<String, String> {
    Ok(match value {
        Json::Null => return Err("null is no value; use op remove to delete an entry".into()),
        Json::Bool(_) | Json::Number(_) => value.to_string(),
        Json::String(text) => inline(&Value::Text(text.clone())),
        Json::Array(items) => format!("[{}]", items.iter().map(flow).collect::<Result<Vec<_>, _>>()?.join(", ")),
        Json::Object(entries) => format!("{{ {} }}", members(entries)?.join(", ")),
    })
}

fn members(entries: &Map<String, Json>) -> Result<Vec<String>, String> {
    entries.iter().map(|(k, v)| Ok(format!("{k}: {}", flow(v)?))).collect()
}

#[must_use]
pub fn base<'a>(files: &Files, touched: impl Iterator<Item = &'a String>) -> String {
    file_hash(&touched.map(|f| format!("{f}\n{}\n", files.get(f).map_or("", String::as_str))).collect::<String>())
}
