use crate::diag::Report;
use crate::edit::Value;
use crate::validate::{check, Files};
use crate::yaml::{self, Kind, Node};
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

pub const FORMAT: u32 = 1;
pub const OWNER: &str = "single-process";
pub const NOT_IMPLEMENTED: [&str; 8] =
    ["device_types", "dashboards", "mimics", "plugins", "historian", "adjustments", "edge_targets", "command_journal"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evaluated {
    Edge,
    Server,
}

impl Evaluated {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Evaluated::Edge => "edge",
            Evaluated::Server => "server",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Declared {
    pub area: String,
    pub owner: &'static str,
    pub file: String,
    pub line: usize,
    pub config: Vec<(String, Value)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TagEntry {
    pub at: Declared,
    pub defaults: Vec<String>,
    pub inputs: Vec<String>,
    pub evaluated: Option<Evaluated>,
    pub referenced_by: Vec<String>,
    pub feedback_for: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub file: String,
    pub line: usize,
    pub config: Vec<(String, Value)>,
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Manifest {
    pub tags: BTreeMap<String, TagEntry>,
    pub commands: BTreeMap<String, Declared>,
    pub connections: BTreeMap<String, Connection>,
}

pub fn build(files: &Files) -> Result<Manifest, Report> {
    let checked = check(files);
    if !checked.report.is_valid() {
        return Err(checked.report);
    }
    let mut m = Manifest::default();
    let mut expressions: Vec<(String, Vec<String>)> = Vec::new();
    for (file, src) in files {
        let Some(root) = yaml::parse(src).0 else { continue };
        let line = |n: usize| yaml::line_col(src, n).0;
        let areas = || root.entries().unwrap_or_default().iter().filter_map(|a| Some((a, a.value.entries()?)));
        if file.starts_with("config/tags/") {
            for (area, tags) in areas() {
                for tag in tags {
                    let path = format!("{}.{}", area.key, tag.key);
                    let (config, defaults) = effective_tag(&tag.value);
                    expressions.extend(references(&path, &tag.value));
                    let at = Declared { area: area.key.clone(), owner: OWNER, file: file.clone(), line: line(tag.key_span.start), config };
                    let entry =
                        TagEntry { at, defaults, inputs: Vec::new(), evaluated: None, referenced_by: Vec::new(), feedback_for: Vec::new() };
                    m.tags.insert(path, entry);
                }
            }
        } else if file.starts_with("config/commands/") {
            for (area, commands) in areas() {
                for cmd in commands {
                    let config = cmd.value.entries().unwrap_or_default().iter().map(|e| (e.key.clone(), value(&e.value))).collect();
                    let at = Declared { area: area.key.clone(), owner: OWNER, file: file.clone(), line: line(cmd.key_span.start), config };
                    m.commands.insert(format!("{}.{}", area.key, cmd.key), at);
                }
            }
        } else if file == "config/connections.yaml" {
            for c in root.entries().unwrap_or_default() {
                let config = c.value.entries().unwrap_or_default().iter().map(|e| (e.key.clone(), value(&e.value))).collect();
                let connection = Connection { file: file.clone(), line: line(c.key_span.start), config, used_by: Vec::new() };
                m.connections.insert(c.key.clone(), connection);
            }
        }
    }
    m.link(&expressions);
    Ok(m)
}

impl Manifest {
    fn link(&mut self, expressions: &[(String, Vec<String>)]) {
        for (at, refs) in expressions {
            for r in refs {
                if let Some(t) = self.tags.get_mut(r) {
                    t.referenced_by.push(at.clone());
                }
            }
            if let Some(tag) = at.strip_suffix(".derived") {
                let owner = |path: &String| self.tags.get(path).map(|t| t.at.owner);
                let mine = owner(&tag.to_string());
                let evaluated = if refs.iter().all(|r| owner(r) == mine) { Evaluated::Edge } else { Evaluated::Server };
                if let Some(t) = self.tags.get_mut(tag) {
                    t.inputs.clone_from(refs);
                    t.evaluated = Some(evaluated);
                }
            }
        }
        let commands: Vec<(String, Option<String>, Option<String>)> = self
            .commands
            .iter()
            .map(|(path, c)| (path.clone(), text(&c.config, "feedback_tag"), text(&c.config, "target").and_then(|t| host(&t))))
            .collect();
        for (path, feedback, target) in commands {
            if let Some(t) = feedback.and_then(|f| self.tags.get_mut(&f)) {
                t.feedback_for.push(path.clone());
            }
            if let Some(c) = target.and_then(|h| self.connections.get_mut(&h)) {
                c.used_by.push(path);
            }
        }
        let sources: Vec<(String, String)> =
            self.tags.iter().filter_map(|(path, t)| Some((path.clone(), host(&text(&t.at.config, "source")?)?))).collect();
        for (path, h) in sources {
            if let Some(c) = self.connections.get_mut(&h) {
                c.used_by.push(path);
            }
        }
        self.connections.values_mut().for_each(|c| c.used_by.sort());
    }

    #[must_use]
    pub fn areas(&self) -> BTreeSet<&str> {
        self.tags.values().map(|t| t.at.area.as_str()).chain(self.commands.values().map(|c| c.area.as_str())).collect()
    }

    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut areas = Map::new();
        for area in self.areas() {
            let tags: Vec<&String> = self.tags.iter().filter(|(_, t)| t.at.area == area).map(|(p, _)| p).collect();
            let commands: Vec<&String> = self.commands.iter().filter(|(_, c)| c.area == area).map(|(p, _)| p).collect();
            areas.insert(area.into(), json!({ "owner": OWNER, "tags": tags, "commands": commands }));
        }
        json!({
            "manifest": FORMAT,
            "areas": areas,
            "tags": self.tags.iter().map(|(p, t)| (p.clone(), t.to_json())).collect::<Map<_, _>>(),
            "commands": self.commands.iter().map(|(p, c)| (p.clone(), c.to_json())).collect::<Map<_, _>>(),
            "connections": self.connections.iter().map(|(n, c)| (n.clone(), c.to_json())).collect::<Map<_, _>>(),
            "not_implemented": NOT_IMPLEMENTED,
        })
    }
}

impl Declared {
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({ "area": self.area, "owner": self.owner, "file": self.file, "line": self.line, "config": map_json(&self.config) })
    }
}

impl TagEntry {
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut doc = self.at.to_json();
        doc["defaults"] = json!(self.defaults);
        if let Some(e) = self.evaluated {
            doc["inputs"] = json!(self.inputs);
            doc["evaluated_on"] = json!(e.name());
        }
        doc["referenced_by"] = json!(self.referenced_by);
        doc["feedback_for"] = json!(self.feedback_for);
        doc
    }
}

impl Connection {
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({ "file": self.file, "line": self.line, "config": map_json(&self.config), "used_by": self.used_by })
    }
}

#[must_use]
pub fn value(n: &Node) -> Value {
    match &n.kind {
        Kind::Scalar { text, quoted: true } => Value::Text(text.clone()),
        Kind::Scalar { text, quoted: false } => Value::Raw(text.clone()),
        Kind::Seq(items) => Value::Seq(items.iter().map(value).collect()),
        Kind::Map(entries) => Value::Map(entries.iter().map(|e| (e.key.clone(), value(&e.value))).collect()),
    }
}

#[must_use]
pub fn to_json(v: &Value) -> Json {
    match v {
        Value::Text(t) => json!(t),
        Value::Raw(t) => match t.as_str() {
            "true" => json!(true),
            "false" => json!(false),
            _ => t
                .parse::<i64>()
                .map(Json::from)
                .ok()
                .or_else(|| t.strip_prefix("0x").and_then(|h| u64::from_str_radix(h, 16).ok()).map(Json::from))
                .or_else(|| t.parse::<f64>().ok().filter(|f| f.is_finite()).map(Json::from))
                .unwrap_or_else(|| json!(t)),
        },
        Value::Seq(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Map(entries) => map_json(entries),
    }
}

fn map_json(entries: &[(String, Value)]) -> Json {
    Json::Object(entries.iter().map(|(k, v)| (k.clone(), to_json(v))).collect())
}

fn effective_tag(node: &Node) -> (Vec<(String, Value)>, Vec<String>) {
    let mut config: Vec<(String, Value)> = Vec::new();
    let mut defaults = Vec::new();
    for e in node.entries().unwrap_or_default() {
        let v = match (e.key.as_str(), &e.value.kind) {
            ("alarms", Kind::Map(alarms)) => Value::Map(
                alarms
                    .iter()
                    .map(|a| {
                        let mut fields = match value(&a.value) {
                            Value::Map(fields) => fields,
                            _ => Vec::new(),
                        };
                        if !fields.iter().any(|(k, _)| k == "adjustable") {
                            fields.push(("adjustable".into(), Value::Raw("true".into())));
                            defaults.push(format!("alarms.{}.adjustable", a.key));
                        }
                        (a.key.clone(), Value::Map(fields))
                    })
                    .collect(),
            ),
            _ => value(&e.value),
        };
        config.push((e.key.clone(), v));
    }
    let has = |config: &[(String, Value)], k: &str| config.iter().any(|(key, _)| key == k);
    let mut fill = |key: &str, v: &str| {
        if !has(&config, key) {
            config.push((key.into(), Value::Raw(v.into())));
            defaults.push(key.into());
        }
    };
    if node.get("source").is_some() {
        fill("scan_rate", "1s");
    }
    fill("deadband", "0");
    defaults.sort();
    (config, defaults)
}

fn references(path: &str, tag: &Node) -> Vec<(String, Vec<String>)> {
    let refs = |n: &Node| {
        n.as_str()
            .and_then(|t| iron_domain::expr::parse(t).ok())
            .map(|e| e.refs().into_iter().map(str::to_string).collect())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    if let Some(d) = tag.get("derived") {
        out.push((format!("{path}.derived"), refs(d)));
    }
    for a in tag.get("alarms").and_then(Node::entries).unwrap_or_default() {
        if let Some(s) = a.value.get("suppressed_when") {
            out.push((format!("{path}.alarms.{}.suppressed_when", a.key), refs(s)));
        }
    }
    out
}

fn text(config: &[(String, Value)], key: &str) -> Option<String> {
    config.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
        Value::Raw(t) | Value::Text(t) => Some(t.clone()),
        _ => None,
    })
}

fn host(uri: &str) -> Option<String> {
    let (_, rest) = uri.split_once("://")?;
    Some(rest.split(['/', '?']).next()?.to_string())
}
