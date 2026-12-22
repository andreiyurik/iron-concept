use crate::drawing::{drawings, Drawing};
use crate::screen;
use iron_config::dashboard::Dashboard;
use iron_config::diag::Report;
use iron_config::model::{
    channel_variable, delivery_alarm_tag, notify_health_tags, policy_name, Declaration, DeviceType, Field, Instance, Notifications,
    Project, Source, Step, DELIVERY_ALARM, PING_URL_VARIABLE,
};
use iron_config::schema::{self, FieldSpec, Shape, COMMAND_FIELDS, CONNECTION_FIELDS, NOTIFICATIONS, TAG_FIELDS, TYPES};
use iron_config::yaml::{self, Member, Value};
use iron_config::{check, Files};
use iron_domain::path::TagPath;
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

pub const FORMAT: u32 = 1;
pub const OWNER: &str = "single-process";
pub const NOT_IMPLEMENTED: [&str; 5] = ["plugins", "historian", "adjustments", "edge_targets", "command_journal"];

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
    pub instance: Option<String>,
    pub owner: &'static str,
    pub file: String,
    pub line: usize,
    pub config: Vec<Member>,
    pub shown_on: Vec<String>,
    pub dashboards: Vec<String>,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub shown: Dashboard,
    pub commands: Vec<String>,
    pub is_area: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Manifest {
    pub tags: BTreeMap<String, TagEntry>,
    pub commands: BTreeMap<String, Declared>,
    pub connections: BTreeMap<String, Connection>,
    pub notifications: Option<Notifications>,
    pub types: BTreeMap<String, DeviceType>,
    pub instances: BTreeMap<String, Instance>,
    pub mimics: BTreeMap<String, Drawing>,
    pub dashboards: BTreeMap<String, Screen>,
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
        "file": NOTIFICATIONS.location.path(),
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
    let mut m = Manifest {
        notifications: project.notifications.clone(),
        types: project.types.clone(),
        instances: project.instances.clone(),
        mimics: drawings(project),
        ..Manifest::default()
    };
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
    for (name, shown) in &project.dashboards {
        let commands = shown.commands(project).into_iter().map(str::to_string).collect();
        m.dashboards.insert(
            name.clone(),
            Screen { shown: shown.clone(), commands, is_area: project.areas().iter().any(|area| area.as_str() == name) },
        );
    }
    m.link(project);
    m
}

fn declared(area: &str, declaration: &Declaration) -> Declared {
    Declared {
        area: area.to_string(),
        instance: TYPES.location.holds(&declaration.at().file).then(|| area.to_string()),
        owner: OWNER,
        file: declaration.at().file.clone(),
        line: declaration.at().line,
        config: declaration.effective().clone(),
        shown_on: Vec::new(),
        dashboards: Vec::new(),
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

pub(crate) fn source_host(source: &Source) -> Option<String> {
    match source {
        Source::Device(address) => Some(address.host().to_string()),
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
        for (path, command) in &project.commands {
            if let Some(t) = command.def.feedback_tag.as_ref().and_then(|f| self.tags.get_mut(f.as_str())) {
                t.feedback_for.push(path.to_string());
            }
            if let Some(c) = source_host(&command.target).and_then(|h| self.connections.get_mut(&h)) {
                c.commands.push(path.to_string());
            }
        }
        for (name, drawing) in &self.mimics {
            for tag in drawing.tags() {
                if let Some(t) = self.tags.get_mut(tag) {
                    t.at.shown_on.push(name.clone());
                }
            }
            for command in drawing.commands() {
                if let Some(c) = self.commands.get_mut(command) {
                    c.shown_on.push(name.clone());
                }
            }
        }
        for (name, dashboard) in &project.dashboards {
            for tag in dashboard.tags() {
                self.tags.entry(tag.to_string()).and_modify(|t| t.at.dashboards.push(name.clone()));
            }
            for command in dashboard.commands(project) {
                self.commands.entry(command.to_string()).and_modify(|c| c.dashboards.push(name.clone()));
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
    pub fn instances_of(&self, name: &str) -> Vec<&str> {
        self.instances.iter().filter(|(_, i)| i.of == name).map(|(n, _)| n.as_str()).collect()
    }

    #[must_use]
    pub fn type_json(&self, name: &str, t: &DeviceType) -> Json {
        let params = t.params.iter().map(|(name, p)| {
            let mut doc = json!({ "required": p.default.is_none() });
            if let Some(kind) = p.kind {
                doc["type"] = json!(kind.name());
            }
            if let Some(default) = &p.default {
                doc["default"] = argument_json(default);
            }
            if let Some(description) = &p.description {
                doc["description"] = json!(description);
            }
            (name.clone(), doc)
        });
        let mut doc = json!({
            "file": t.at.file,
            "extends": t.extends,
            "description": t.description,
            "params": params.collect::<Map<_, _>>(),
            "tags": t.tags,
            "commands": t.commands,
            "dashboard": t.dashboard,
            "instances": self.instances_of(name),
        });
        if let Some((package, _)) = schema::in_package(&t.at.file) {
            doc["package"] = json!(package);
        }
        doc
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
            "mimics": self.mimics.iter().map(|(n, d)| (n.clone(), d.to_json())).collect::<Map<_, _>>(),
            "notifications": self.notifications.as_ref().map(notifications_json),
            "types": self.types.iter().map(|(n, t)| (n.clone(), self.type_json(n, t))).collect::<Map<_, _>>(),
            "instances": self.instances.iter().map(|(n, i)| (n.clone(), instance_json(n, i))).collect::<Map<_, _>>(),
            "dashboards": self.dashboards.iter().map(|(n, s)| (n.clone(), s.to_json())).collect::<Map<_, _>>(),
            "not_implemented": NOT_IMPLEMENTED,
        })
    }
}

#[must_use]
pub fn instance_json(name: &str, instance: &Instance) -> Json {
    let arguments = instance.given.iter().chain(&instance.defaulted);
    let paths = |names: &[String]| names.iter().map(|n| format!("{name}.{n}")).collect::<Vec<_>>();
    json!({
        "type": instance.of,
        "file": instance.at.file,
        "line": instance.at.line,
        "params": arguments.map(|(n, v)| (n.clone(), argument_json(v))).collect::<Map<_, _>>(),
        "defaults": instance.defaulted.keys().collect::<Vec<_>>(),
        "overrides": instance.overrides,
        "tags": paths(&instance.tags),
        "commands": paths(&instance.commands),
    })
}

fn argument_json(value: &Value) -> Json {
    typed_json(value, Some(Shape::Literal))
}

impl Declared {
    #[must_use]
    pub fn to_json(&self) -> Json {
        self.json_with(&COMMAND_FIELDS)
    }

    fn json_with(&self, fields: &'static [FieldSpec]) -> Json {
        let config = typed_map(&self.config, fields);
        let mut doc = json!({ "area": self.area, "owner": self.owner, "file": self.file, "line": self.line, "config": config, "shown_on": self.shown_on, "dashboards": self.dashboards });
        if let Some(instance) = &self.instance {
            doc["instance"] = json!(instance);
        }
        doc
    }
}

impl TagEntry {
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut doc = self.at.json_with(&TAG_FIELDS);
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

impl Screen {
    #[must_use]
    pub fn yaml(&self) -> String {
        screen::yaml(self.shown.title.clone().map(Value::Text).as_ref(), &self.shown.widgets)
    }

    #[must_use]
    pub fn to_json(&self) -> Json {
        let widgets: Vec<Json> = self.shown.widgets.iter().map(|w| typed_map(&screen::written(w), w.show.spec().fields)).collect();
        json!({
            "area": self.is_area,
            "file": self.shown.at.file,
            "line": self.shown.at.line,
            "title": self.shown.title,
            "widgets": widgets,
            "tags": self.shown.tags(),
            "commands": self.commands,
        })
    }
}

impl Connection {
    #[must_use]
    pub fn to_json(&self) -> Json {
        let used_by = json!({ "tags": self.tags, "commands": self.commands });
        let config = typed_map(&self.config, CONNECTION_FIELDS);
        json!({ "file": self.file, "line": self.line, "config": config, "defaults": self.defaults, "used_by": used_by })
    }
}

#[must_use]
pub fn typed_map(entries: &[Member], fields: &'static [FieldSpec]) -> Json {
    Json::Object(entries.iter().map(|m| (m.key.clone(), typed_json(&m.value, schema::find(fields, &m.key).map(|f| f.shape)))).collect())
}

#[must_use]
pub fn typed_entries(areas: &[Member], fields: &'static [FieldSpec]) -> Json {
    let entry = Shape::Named(fields);
    Json::Object(areas.iter().map(|area| (area.key.clone(), typed_json(&area.value, Some(entry)))).collect())
}

fn typed_json(v: &Value, shape: Option<Shape>) -> Json {
    match (v, shape) {
        (Value::Raw(t), Some(Shape::Number | Shape::Bool | Shape::Literal)) => match t.as_str() {
            "true" => json!(true),
            "false" => json!(false),
            _ => yaml::number(t).map_or_else(|| json!(t), yaml::number_json),
        },
        (Value::Text(t) | Value::Raw(t), _) => json!(t),
        (Value::Seq(items), _) => Json::Array(items.iter().map(|i| typed_json(i, shape)).collect()),
        (Value::Map(entries), Some(Shape::Mapping(fields) | Shape::Steps(fields))) => typed_map(entries, fields),
        (Value::Map(entries), Some(Shape::Named(fields))) => {
            Json::Object(entries.iter().map(|e| (e.key.clone(), typed_json(&e.value, Some(Shape::Mapping(fields))))).collect())
        }
        (Value::Map(entries), _) => typed_map(entries, &[]),
    }
}

fn host(uri: &str) -> Option<String> {
    let (_, rest) = uri.split_once("://")?;
    Some(rest.split(['/', '?']).next()?.to_string())
}
