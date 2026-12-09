use crate::diag::Report;
use crate::edit::Value;
use crate::model::{Notifications, Step, POLICY_NAMES};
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
    pub reads: Vec<String>,
    pub evaluated: Option<Evaluated>,
    pub referenced_by: Vec<String>,
    pub feedback_for: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub file: String,
    pub line: usize,
    pub config: Vec<(String, Value)>,
    pub tags: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Manifest {
    pub tags: BTreeMap<String, TagEntry>,
    pub commands: BTreeMap<String, Declared>,
    pub connections: BTreeMap<String, Connection>,
    pub notifications: Option<Notifications>,
}

pub const NOTIFICATIONS_FILE: &str = "config/notifications.yaml";
pub const NOTIFY_TAG_PREFIX: &str = "_iron.server.notify";
pub const NOTIFY_CHANNEL_TAGS: [&str; 4] = ["failing", "queued", "dropped", "undeliverable"];
pub const DELIVERY_ALARM: &str = "delivery";
pub const PING_URL_VARIABLE: &str = "IRON_PING_URL";

#[must_use]
pub fn channel_variable(channel: &str) -> Option<&'static str> {
    (channel == "telegram").then_some(crate::validate::TELEGRAM_TOKEN_VARIABLE)
}

#[must_use]
pub fn delivery_alarm_tag(channel: &str) -> String {
    format!("{NOTIFY_TAG_PREFIX}.{channel}.failing")
}

#[must_use]
pub fn notify_health_tags(n: &Notifications) -> Vec<String> {
    let channels: BTreeSet<&str> = n.recipients.values().map(|r| r.channel.as_str()).collect();
    let mut tags: Vec<String> =
        channels.iter().flat_map(|c| NOTIFY_CHANNEL_TAGS.iter().map(move |t| format!("{NOTIFY_TAG_PREFIX}.{c}.{t}"))).collect();
    tags.push(format!("{NOTIFY_TAG_PREFIX}.ping.failing"));
    tags
}

#[must_use]
pub fn policy_name(priority: u8) -> Option<&'static str> {
    POLICY_NAMES.get(usize::from(priority).checked_sub(1)?).copied()
}

#[must_use]
pub fn steps_json(steps: &[Step]) -> Json {
    Json::Array(steps.iter().map(|s| json!({ "after_ms": s.after_ms, "notify": s.notify })).collect())
}

#[must_use]
pub fn notify_environment(n: &Notifications) -> Map<String, Json> {
    let mut environment: Map<String, Json> =
        n.recipients.values().filter_map(|r| channel_variable(&r.channel)).map(|v| (v.to_string(), json!("required"))).collect();
    environment.insert(PING_URL_VARIABLE.to_string(), json!("optional"));
    environment
}

#[must_use]
pub fn notifications_json(n: &Notifications) -> Json {
    let channels: BTreeSet<&str> = n.recipients.values().map(|r| r.channel.as_str()).collect();
    let policies: Map<String, Json> =
        n.policies.iter().filter_map(|(priority, steps)| Some((policy_name(*priority)?.to_string(), steps_json(steps)))).collect();
    json!({
        "file": NOTIFICATIONS_FILE,
        "recipients": n.recipients.iter().map(|(name, r)| (name.clone(), json!({ "channel": r.channel }))).collect::<Map<_, _>>(),
        "policies": policies,
        "liveness": { "every_ms": n.liveness.every_ms, "notify": n.liveness.notify, "ping_every_ms": n.liveness.ping_every_ms },
        "link": n.link,
        "environment": notify_environment(n),
        "health": {
            "tags": notify_health_tags(n),
            "alarms": channels.iter().map(|c| format!("{}.alarms.{DELIVERY_ALARM}", delivery_alarm_tag(c))).collect::<Vec<_>>(),
        },
    })
}

pub fn build(files: &Files) -> Result<Manifest, Report> {
    let checked = check(files);
    if !checked.report.is_valid() {
        return Err(checked.report);
    }
    let mut m = Manifest { notifications: checked.project.notifications.clone(), ..Manifest::default() };
    let mut expressions: Vec<(String, Vec<String>)> = Vec::new();
    for (file, src) in files.iter().filter(|(f, _)| f.ends_with(".yaml") || f.ends_with(".yml")) {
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
                    let entry = TagEntry {
                        at,
                        defaults,
                        inputs: Vec::new(),
                        reads: Vec::new(),
                        evaluated: None,
                        referenced_by: Vec::new(),
                        feedback_for: Vec::new(),
                    };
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
                let connection =
                    Connection { file: file.clone(), line: line(c.key_span.start), config, tags: Vec::new(), commands: Vec::new() };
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
            let tag = at.split('.').take(2).collect::<Vec<_>>().join(".");
            for r in refs {
                if let Some(t) = self.tags.get_mut(r) {
                    t.referenced_by.push(at.clone());
                }
            }
            if let Some(t) = self.tags.get_mut(&tag) {
                for r in refs {
                    if !t.reads.contains(r) {
                        t.reads.push(r.clone());
                    }
                }
                if at.ends_with(".derived") {
                    t.inputs.clone_from(refs);
                }
            }
        }
        let derived: Vec<String> =
            self.tags.iter().filter(|(_, t)| t.at.config.iter().any(|(k, _)| k == "derived")).map(|(p, _)| p.clone()).collect();
        for path in derived {
            let mut owners = BTreeSet::new();
            self.measured_owners(&path, &mut BTreeSet::new(), &mut owners);
            let evaluated = if owners.len() <= 1 { Evaluated::Edge } else { Evaluated::Server };
            if let Some(t) = self.tags.get_mut(&path) {
                t.evaluated = Some(evaluated);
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
                c.commands.push(path);
            }
        }
        let sources: Vec<(String, String)> =
            self.tags.iter().filter_map(|(path, t)| Some((path.clone(), host(&text(&t.at.config, "source")?)?))).collect();
        for (path, h) in sources {
            if let Some(c) = self.connections.get_mut(&h) {
                c.tags.push(path);
            }
        }
        for t in self.tags.values_mut() {
            t.referenced_by.sort();
            t.feedback_for.sort();
        }
        for c in self.connections.values_mut() {
            c.tags.sort();
            c.commands.sort();
        }
    }

    fn measured_owners(&self, path: &str, seen: &mut BTreeSet<String>, owners: &mut BTreeSet<&'static str>) {
        if !seen.insert(path.to_string()) {
            return;
        }
        let Some(t) = self.tags.get(path) else { return };
        if t.at.config.iter().any(|(k, _)| k == "derived") {
            for input in &t.inputs {
                self.measured_owners(input, seen, owners);
            }
        } else {
            owners.insert(t.at.owner);
        }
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
            "notifications": self.notifications.as_ref().map(notifications_json),
            "not_implemented": NOT_IMPLEMENTED,
        })
    }
}

impl Declared {
    #[must_use]
    pub fn to_json(&self) -> Json {
        self.json_with(COMMAND_TYPED)
    }

    fn json_with(&self, typed: &[&str]) -> Json {
        json!({ "area": self.area, "owner": self.owner, "file": self.file, "line": self.line, "config": typed_map(&self.config, typed) })
    }
}

impl TagEntry {
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut doc = self.at.json_with(TAG_TYPED);
        doc["defaults"] = json!(self.defaults);
        if let Some(e) = self.evaluated {
            doc["inputs"] = json!(self.inputs);
            doc["evaluated_on"] = json!(e.name());
        }
        doc["reads"] = json!(self.reads);
        doc["referenced_by"] = json!(self.referenced_by);
        doc["feedback_for"] = json!(self.feedback_for);
        doc
    }
}

impl Connection {
    #[must_use]
    pub fn to_json(&self) -> Json {
        let used_by = json!({ "tags": self.tags, "commands": self.commands });
        json!({ "file": self.file, "line": self.line, "config": typed_map(&self.config, CONNECTION_TYPED), "used_by": used_by })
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

pub const TAG_TYPED: &[&str] = &["deadband", "range", "scaling", "raw", "engineering", "limit", "state", "priority", "adjustable"];
pub const COMMAND_TYPED: &[&str] = &["limits", "max_step", "requires_confirm"];
pub const CONNECTION_TYPED: &[&str] = &["port", "unit", "retries", "max_block", "max_gap", "concurrency"];

#[must_use]
pub fn typed_map(entries: &[(String, Value)], typed: &[&str]) -> Json {
    Json::Object(entries.iter().map(|(k, v)| (k.clone(), typed_json(v, typed.contains(&k.as_str()), typed))).collect())
}

fn typed_json(v: &Value, typed: bool, keys: &[&str]) -> Json {
    match v {
        Value::Text(t) => json!(t),
        Value::Raw(t) if !typed => json!(t),
        Value::Raw(t) => match t.as_str() {
            "true" => json!(true),
            "false" => json!(false),
            _ => yaml::number(t).map_or_else(|| json!(t), number_json),
        },
        Value::Seq(items) => Json::Array(items.iter().map(|i| typed_json(i, typed, keys)).collect()),
        Value::Map(entries) => typed_map(entries, keys),
    }
}

fn number_json(n: f64) -> Json {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Json::from(n as i64)
    } else {
        Json::from(n)
    }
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
