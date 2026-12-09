use iron_config::diag::Report;
use iron_config::model::{
    channel_variable, delivery_alarm_tag, notify_health_tags, policy_name, Declaration, Field, Notifications, Project, Source, Step,
    DELIVERY_ALARM, NOTIFICATIONS_FILE, PING_URL_VARIABLE,
};
use iron_config::yaml::{self, Member, Value};
use iron_config::{check, Files};
use iron_domain::path::TagPath;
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
    pub config: Vec<Member>,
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
    pub config: Vec<Member>,
    pub defaults: Vec<String>,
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

#[must_use]
pub fn steps_json(steps: &[Step]) -> Json {
    Json::Array(steps.iter().map(|s| json!({ "after_ms": s.after.as_ms(), "notify": s.notify })).collect())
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
        "liveness": { "every_ms": n.liveness.every.as_ms(), "notify": n.liveness.notify, "ping_every_ms": n.liveness.ping_every.as_ms() },
        "link": n.link,
        "environment": notify_environment(n),
        "health": {
            "tags": notify_health_tags(n).iter().map(TagPath::as_str).collect::<Vec<_>>(),
            "alarms": channels.iter().filter_map(|c| delivery_alarm_tag(c)).map(|t| format!("{t}.alarms.{DELIVERY_ALARM}")).collect::<Vec<_>>(),
        },
    })
}

pub fn build(files: &Files) -> Result<Manifest, Report> {
    let checked = check(files);
    if !checked.report.is_valid() {
        return Err(checked.report);
    }
    Ok(derive(&checked.project))
}

#[must_use]
pub fn derive(project: &Project) -> Manifest {
    let evaluated_on_edge = project.derived_evaluated_by(&project.areas());
    let mut m = Manifest { notifications: project.notifications.clone(), ..Manifest::default() };
    for (path, tag) in &project.tags {
        let Some(declaration) = project.declared.tags.get(path) else { continue };
        let inputs: Vec<String> = tag.derived.iter().flat_map(|e| e.refs()).map(str::to_string).collect();
        let mut reads = inputs.clone();
        for (_, expr) in suppressions(tag) {
            for r in expr.refs() {
                if !reads.iter().any(|known| known == r) {
                    reads.push(r.to_string());
                }
            }
        }
        let evaluated = tag.derived.as_ref().map(|_| if evaluated_on_edge.contains(path) { Evaluated::Edge } else { Evaluated::Server });
        let entry = TagEntry {
            at: declared(&path.area().into_string(), declaration),
            defaults: defaulted(declaration),
            inputs,
            reads,
            evaluated,
            referenced_by: Vec::new(),
            feedback_for: Vec::new(),
        };
        m.tags.insert(path.to_string(), entry);
    }
    for (path, declaration) in &project.declared.commands {
        m.commands.insert(path.to_string(), declared(&path.area().into_string(), declaration));
    }
    for (name, declaration) in &project.declared.connections {
        let connection = Connection {
            file: declaration.at().file.clone(),
            line: declaration.at().line,
            config: declaration.effective().clone(),
            defaults: defaulted(declaration),
            tags: Vec::new(),
            commands: Vec::new(),
        };
        m.connections.insert(name.to_string(), connection);
    }
    m.link(project);
    m
}

fn declared(area: &str, declaration: &Declaration) -> Declared {
    Declared {
        area: area.to_string(),
        owner: OWNER,
        file: declaration.at().file.clone(),
        line: declaration.at().line,
        config: declaration.effective().clone(),
    }
}

fn defaulted(declaration: &Declaration) -> Vec<String> {
    let mut defaults: Vec<String> = declaration.defaulted().iter().map(Field::dotted).collect();
    defaults.sort();
    defaults
}

fn suppressions(tag: &iron_config::model::Tag) -> impl Iterator<Item = (&String, &iron_domain::expr::Expr)> {
    tag.alarms.iter().filter_map(|a| Some((&a.name, tag.alarm_info.get(&a.name)?.suppressed_when.as_ref()?)))
}

fn source_host(source: &Source) -> Option<String> {
    match source {
        Source::Modbus(m) => Some(m.host.clone()),
        Source::Unsupported(uri) => host(uri),
        Source::Sim(_) => None,
    }
}

impl Manifest {
    fn link(&mut self, project: &Project) {
        for (path, tag) in &project.tags {
            let derived = tag.derived.iter().map(|e| (format!("{path}.derived"), e));
            let suppressed = suppressions(tag).map(|(name, e)| (format!("{path}.alarms.{name}.suppressed_when"), e));
            for (at, expr) in derived.chain(suppressed) {
                for r in expr.refs() {
                    if let Some(t) = self.tags.get_mut(r) {
                        t.referenced_by.push(at.clone());
                    }
                }
            }
            if let Some(c) = tag.source.as_ref().and_then(source_host).and_then(|h| self.connections.get_mut(&h)) {
                c.tags.push(path.to_string());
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
        for t in self.tags.values_mut() {
            t.referenced_by.sort();
            t.feedback_for.sort();
        }
        for c in self.connections.values_mut() {
            c.tags.sort();
            c.commands.sort();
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
        let config = typed_map(&self.config, CONNECTION_TYPED);
        json!({ "file": self.file, "line": self.line, "config": config, "defaults": self.defaults, "used_by": used_by })
    }
}

pub const TAG_TYPED: &[&str] = &["deadband", "range", "scaling", "raw", "engineering", "limit", "state", "priority", "adjustable"];
pub const COMMAND_TYPED: &[&str] = &["limits", "max_step", "requires_confirm"];
pub const CONNECTION_TYPED: &[&str] = &["port", "unit", "retries", "max_block", "max_gap", "concurrency"];

#[must_use]
pub fn typed_map(entries: &[Member], typed: &[&str]) -> Json {
    Json::Object(entries.iter().map(|m| (m.key.clone(), typed_json(&m.value, typed.contains(&m.key.as_str()), typed))).collect())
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

fn text(config: &[Member], key: &str) -> Option<String> {
    config.iter().find(|m| m.key == key).and_then(|m| match &m.value {
        Value::Raw(t) | Value::Text(t) => Some(t.clone()),
        _ => None,
    })
}

fn host(uri: &str) -> Option<String> {
    let (_, rest) = uri.split_once("://")?;
    Some(rest.split(['/', '?']).next()?.to_string())
}
