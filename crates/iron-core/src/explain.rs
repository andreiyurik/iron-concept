use crate::edit::{inline, render, Value};
use crate::manifest::{self, Declared, Manifest, Screen, TagEntry, NOT_IMPLEMENTED, OWNER};
use crate::plc::{Flow, Logic};
use iron_config::diag::Report;
use iron_config::model::{self, DeviceType, Instance, ParamKind};
use iron_config::schema::{
    in_package, FieldSpec, COMMAND_FIELDS, EVIDENCE, EVIDENCE_AT, EVIDENCE_DOCUMENT, EVIDENCE_QUOTE, NOTIFICATIONS, TAG_FIELDS,
};
use iron_config::system_alarms::rule_alarm;
use iron_config::visible::one_line;
use iron_config::yaml::{member, Member};
use iron_config::Files;
use iron_domain::time::Millis;
use serde_json::{json, Map, Value as Json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    Overview,
    Manifest,
    Ref(String),
    Area(String),
    Mimic(String),
    Effective(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub found: bool,
    pub json: Json,
    pub text: String,
}

pub fn explain(files: &Files, query: &Query) -> Result<Answer, Report> {
    let checked = crate::plc::check(files);
    if !checked.report.is_valid() {
        return Err(checked.report);
    }
    let m = manifest::derive(&checked.project);
    Ok(match query {
        Query::Overview => overview(&m),
        Query::Mimic(name) => mimic(&m, name),
        Query::Manifest => {
            let mut doc = m.to_json();
            doc["status"] = json!("ok");
            Answer { found: true, text: format!("{doc:#}\n"), json: doc }
        }
        Query::Ref(name) => in_program(reference(&m, name), &checked.logic, name),
        Query::Area(area) => pack(&m, area),
        Query::Effective(scope) => effective(&m, scope.as_deref()),
    })
}

#[derive(Clone, Copy)]
enum Wanted {
    Entry,
    Area,
    Mimic,
    Scope,
}

fn not_found(m: &Manifest, name: &str, wanted: Wanted) -> Answer {
    let known = |n: &str| m.tags.contains_key(n) || m.commands.contains_key(n);
    const ENTRY: &str = "a tag, a command, a device type, an instance, or a dashboard";
    let (what, hint) = match wanted {
        Wanted::Entry if m.areas().contains(name) => (ENTRY, format!("'{name}' is an area; use --area {name}")),
        Wanted::Entry => (
            ENTRY,
            "Name a tag or a command by its full path, for example zone_1.air_temperature, or a type, an instance, or a dashboard by its name.".into(),
        ),
        Wanted::Area if known(name) => ("an area", format!("'{name}' is a tag or a command; use iron explain {name}")),
        Wanted::Area => ("an area", format!("Areas in this project: {}.", m.areas().into_iter().collect::<Vec<_>>().join(", "))),
        Wanted::Mimic => ("a mimic", format!("Mimics in this project: {}.", listed_or_none(m.mimics.keys()))),
        Wanted::Scope => ("an area, a tag, or a command", "Name an area, or a tag or a command by its full path.".into()),
    };
    let json = json!({ "status": "not_found", "ref": name, "hint": hint });
    Answer { found: false, text: format!("'{}' is not {what} in this project\nhint: {}\n", one_line(name), one_line(&hint)), json }
}

fn listed_or_none<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

fn overview(m: &Manifest) -> Answer {
    let mut areas = Map::new();
    let mut text = String::new();
    for area in m.areas() {
        let tags = m.tags.values().filter(|t| t.at.area == area).count();
        let commands = m.commands.values().filter(|c| c.area == area).count();
        areas.insert(area.into(), json!({ "tags": tags, "commands": commands }));
        line(&mut text, "area", &format!("{area}  {} · {}", count(tags, "tag"), count(commands, "command")));
    }
    line(&mut text, "connections", &listed_or_none(m.connections.keys()));
    line(&mut text, "mimics", &listed_or_none(m.mimics.keys()));
    line(&mut text, "dashboards", &listed_or_none(m.dashboards.keys()));
    let next = "iron explain --area AREA for one area, iron explain REF for one tag or command, iron explain --mimic NAME for one drawing";
    line(&mut text, "next", next);
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "areas": areas,
        "connections": m.connections.keys().collect::<Vec<_>>(),
        "mimics": m.mimics.keys().collect::<Vec<_>>(),
        "dashboards": m.dashboards.keys().collect::<Vec<_>>(),
        "next": next,
    });
    Answer { found: true, json, text }
}

fn mimic(m: &Manifest, name: &str) -> Answer {
    let Some(drawing) = m.mimics.get(name) else { return not_found(m, name, Wanted::Mimic) };
    let mut json = drawing.to_json();
    json["status"] = json!("ok");
    let mut text =
        format!("{name}  {}  ({})\n", one_line(drawing.title.as_deref().unwrap_or("untitled")), count(drawing.elements, "element"));
    for b in &drawing.bindings {
        let attributes: Vec<String> = b.attributes.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let label = if b.label.is_empty() { String::new() } else { format!("  \"{}\"", b.label) };
        line(&mut text, &b.shape, &format!("{}{label}  {}", b.element, attributes.join("  ")));
    }
    line(&mut text, "labels", &listed_or_none(drawing.labels.iter()));
    line(&mut text, "unbound", &format!("{}  (tags of the same areas)", listed_or_none(drawing.unbound_tags.iter())));
    line(&mut text, "declared", &drawing.file);
    Answer { found: true, json, text }
}

fn reference(m: &Manifest, name: &str) -> Answer {
    let tag = m.tags.get(name);
    let command = m.commands.get(name);
    let device_type = m.types.get(name);
    let instance = m.instances.get(name);
    let dashboard = m.dashboards.get(name);
    if tag.is_none() && command.is_none() && device_type.is_none() && instance.is_none() && dashboard.is_none() {
        return not_found(m, name, Wanted::Entry);
    }
    let one = |entry: Option<Json>| entry.map(|e| Map::from_iter([(name.to_string(), e)])).unwrap_or_default();
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "tags": one(tag.map(TagEntry::to_json)),
        "commands": one(command.map(Declared::to_json)),
        "types": one(device_type.map(|t| m.type_json(name, t))),
        "instances": one(instance.map(|i| manifest::instance_json(name, i))),
        "dashboards": one(dashboard.map(Screen::to_json)),
        "not_implemented": NOT_IMPLEMENTED,
    });
    let mut text = String::new();
    if let Some(t) = tag {
        text.push_str(&tag_text(name, t));
    }
    if let Some(c) = command {
        text.push_str(&command_text(name, c));
    }
    if let Some(t) = device_type {
        text.push_str(&type_text(m, name, t));
    }
    if let Some(i) = instance {
        text.push_str(&instance_text(name, i));
    }
    if let Some(d) = dashboard {
        text.push_str(&dashboard_text(name, d));
    }
    Answer { found: true, json, text }
}

fn in_program(mut answer: Answer, logic: &[Logic], name: &str) -> Answer {
    let tag = |l: &Logic| l.tags.iter().find(|t| t.path.as_str() == name).map(|t| (l.directory(), t.variable.clone(), t.flow));
    let command =
        |l: &Logic| l.commands.iter().find(|c| c.path.as_str() == name).map(|c| (l.directory(), c.variable.clone(), Flow::FieldToPlc));
    let Some((program, variable, flow)) = logic.iter().find_map(|l| tag(l).or_else(|| command(l))) else { return answer };
    let (name, ty, flow) = (variable.name(), variable.type_name(), flow.describe());
    answer.json["plc"] = json!({ "program": program, "variable": name, "type": ty, "flow": flow });
    let _ = writeln!(answer.text, "PLC: {program} variable {name} : {ty}, {flow}");
    answer
}

fn pack(m: &Manifest, area: &str) -> Answer {
    if !m.areas().contains(area) {
        return not_found(m, area, Wanted::Area);
    }
    let inside = |path: &str| path.split('.').next() == Some(area);
    let named = |paths: &[String]| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in paths {
            let name = if inside(p) { p.clone() } else { p.split('.').take(2).collect::<Vec<_>>().join(".") };
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    };
    let mut omitted = 0;
    let mut tags: Vec<(&String, TagEntry)> = Vec::new();
    for (p, t) in m.tags.iter().filter(|(_, t)| t.at.area == area) {
        let at = Declared { config: without_evidence(&t.at.config, &mut omitted), ..t.at.clone() };
        tags.push((p, TagEntry { at, referenced_by: named(&t.referenced_by), ..t.clone() }));
    }
    let mut commands: Vec<(&String, Declared)> = Vec::new();
    for (p, c) in m.commands.iter().filter(|(_, c)| c.area == area) {
        commands.push((p, Declared { config: without_evidence(&c.config, &mut omitted), ..c.clone() }));
    }
    let mut outside = BTreeSet::new();
    for (_, t) in &tags {
        outside.extend(t.reads.iter().chain(&t.referenced_by).chain(&t.feedback_for).filter(|p| !inside(p)).cloned());
    }
    for (_, c) in &commands {
        outside.extend(field(&c.config, "feedback_tag").filter(|p| !inside(p)));
    }
    let mut connections: Vec<(&String, Vec<Member>, Json)> = Vec::new();
    for (n, c) in m.connections.iter().filter(|(_, c)| c.tags.iter().chain(&c.commands).any(|u| inside(u))) {
        let shown = manifest::Connection { config: without_evidence(&c.config, &mut omitted), ..c.clone() };
        let mut doc = shown.to_json();
        let mine = |list: &[String]| list.iter().filter(|u| inside(u)).cloned().collect::<Vec<_>>();
        doc["used_by"] = json!({ "tags": mine(&c.tags), "commands": mine(&c.commands) });
        connections.push((n, shown.config, doc));
    }
    let shown = tags.iter().flat_map(|(_, t)| &t.at.shown_on).chain(commands.iter().flat_map(|(_, c)| &c.shown_on));
    let mimics: BTreeSet<&String> = shown.collect();
    let routes = routes(m, tags.iter().map(|(p, t)| (p.as_str(), t.at.config.as_slice())));
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "area": area,
        "owner": OWNER,
        "instance": m.instances.get(area).map(|i| manifest::instance_json(area, i)),
        "tags": tags.iter().map(|(p, t)| ((*p).clone(), t.to_json())).collect::<Map<_, _>>(),
        "commands": commands.iter().map(|(p, c)| ((*p).clone(), c.to_json())).collect::<Map<_, _>>(),
        "connections": connections.iter().map(|(n, _, c)| ((*n).clone(), c.clone())).collect::<Map<_, _>>(),
        "outside": outside,
        "evidence_omitted": omitted,
        "mimics": mimics,
        "dashboard": m.dashboards.get(area).map(Screen::to_json),
        "notifications": routes.iter().map(|r| (r.alarm.clone(), json!({ "priority": r.priority, "steps": r.steps }))).collect::<Map<_, _>>(),
        "not_implemented": NOT_IMPLEMENTED,
    });

    let mut md = format!("# Area `{area}`\n\nOwner: {OWNER}. {} · {}.\n", count(tags.len(), "tag"), count(commands.len(), "command"));
    if let Some(i) = m.instances.get(area) {
        let _ = writeln!(
            md,
            "\nInstance of device type `{}` ({}:{}): {}. Change the type to change every instance; override here what differs.",
            i.of,
            i.at.file,
            i.at.line,
            arguments_text(i)
        );
    }
    let tree = |entries: Vec<Member>| format!("```yaml\n{}```\n", render(&[Member::new(area, Value::Map(entries))]));
    md.push_str("\n## Tags — READ path\n\n");
    if tags.is_empty() {
        md.push_str("None.\n");
    } else {
        md.push_str(&tree(tags.iter().map(|(p, t)| Member::new(leaf(p), Value::Map(t.at.config.clone()))).collect()));
    }
    md.push_str("\n## Commands — WRITE path\n\n");
    if commands.is_empty() {
        md.push_str("None.\n");
    } else {
        md.push_str(&tree(commands.iter().map(|(p, c)| Member::new(leaf(p), Value::Map(c.config.clone()))).collect()));
    }
    let mut facts = String::new();
    for (p, t) in &tags {
        if let Some(e) = t.evaluated {
            let _ = writeln!(facts, "- `{p}` is derived from {}; evaluated on the {}.", names(&t.inputs), e.name());
        }
        let alarms_read: Vec<String> = t.reads.iter().filter(|r| !t.inputs.contains(r)).cloned().collect();
        if !alarms_read.is_empty() {
            let _ = writeln!(facts, "- `{p}`'s alarm suppression reads {}.", names(&alarms_read));
        }
        if !t.referenced_by.is_empty() {
            let _ = writeln!(facts, "- `{p}` is read by {}.", names(&t.referenced_by));
        }
        if !t.feedback_for.is_empty() {
            let _ = writeln!(facts, "- `{p}` is the feedback of {}.", names(&t.feedback_for));
        }
    }
    if !facts.is_empty() {
        md.push_str("\n## Relationships\n\n");
        md.push_str(&facts);
    }
    if !connections.is_empty() {
        md.push_str("\n## Connections\n\n```yaml\n");
        for (n, config, _) in &connections {
            md.push_str(&render(&[Member::new((*n).clone(), Value::Map(config.clone()))]));
        }
        md.push_str("```\n");
    }
    if !mimics.is_empty() {
        let shown: Vec<String> = mimics.iter().map(|n| (*n).clone()).collect();
        let _ = write!(md, "\n## Mimics\n\nShown on {}; `iron explain --mimic NAME` lists a drawing's bindings.\n", names(&shown));
    }
    let _ = match m.dashboards.get(area) {
        Some(d) => write!(
            md,
            "\n## Screen\n\nFrom {}:{}; it replaces the cards of every tag.\n\n```yaml\n{}```\n",
            d.shown.at.file,
            d.shown.at.line,
            d.yaml()
        ),
        None => write!(
            md,
            "\n## Screen\n\nThe default: a card for every tag, no commands. `iron generate dashboard {area}` writes one to edit.\n"
        ),
    };
    if !routes.is_empty() {
        md.push_str("\n## Notifications\n\n");
        if m.notifications.is_none() {
            let _ = writeln!(md, "No `{}`: these alarms are shown in the UI and sent to no one.", NOTIFICATIONS.location.path());
        }
        for r in &routes {
            let _ = writeln!(md, "- `{}` (priority {}): {}.", r.alarm, r.priority, r.summary);
        }
        if let Some(n) = &m.notifications {
            let needs: Vec<String> = manifest::notify_environment(n)
                .into_iter()
                .map(|(name, need)| format!("`{name}` ({})", need.as_str().unwrap_or_default()))
                .collect();
            let _ = writeln!(
                md,
                "\nThe server reads {} from its environment, never from config. Delivery health is in the system tags `{}.*`; a channel failing for 10 minutes raises the system alarm `delivery`.",
                needs.join(", "),
                model::NOTIFY_TAG_PREFIX
            );
        }
    }
    if omitted > 0 {
        let _ =
            write!(md, "\n## Evidence\n\nEntries citing a source document: {omitted}. Not shown here; `iron explain <ref>` shows each.\n");
    }
    if !outside.is_empty() {
        let _ = write!(md, "\n## Outside this area\n\nNames only: {}.\n", names(&outside.iter().cloned().collect::<Vec<_>>()));
    }
    let _ = write!(md, "\n## Not built yet\n\n{} — nothing about them is in this pack.\n", NOT_IMPLEMENTED.join(", ").replace('_', " "));
    Answer { found: true, json, text: md }
}

fn effective(m: &Manifest, scope: Option<&str>) -> Answer {
    let wanted = |path: &str, area: &str| scope.is_none_or(|s| s == path || s == area);
    if let Some(s) = scope.filter(|s| !m.tags.contains_key(*s) && !m.commands.contains_key(*s) && !m.areas().contains(*s)) {
        return not_found(m, s, Wanted::Scope);
    }
    let tags = group(m.tags.iter().filter(|(p, t)| wanted(p, &t.at.area)).map(|(p, t)| (p, &t.at)));
    let commands = group(m.commands.iter().filter(|(p, c)| wanted(p, &c.area)));
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "tags": manifest::typed_entries(&tags, &TAG_FIELDS),
        "commands": manifest::typed_entries(&commands, &COMMAND_FIELDS),
        "not_implemented": NOT_IMPLEMENTED,
    });
    let text = format!("# config/tags\n{}\n# config/commands\n{}", render(&tags), render(&commands));
    Answer { found: true, json, text }
}

fn group<'a>(entries: impl Iterator<Item = (&'a String, &'a Declared)>) -> Vec<Member> {
    let mut areas: Vec<Member> = Vec::new();
    for (path, d) in entries {
        let item = Member::new(leaf(path), Value::Map(d.config.clone()));
        match areas.iter_mut().find(|a| a.key == d.area).map(|a| &mut a.value) {
            Some(Value::Map(items)) => items.push(item),
            _ => areas.push(Member::new(d.area.clone(), Value::Map(vec![item]))),
        }
    }
    areas
}

struct Reader<'a> {
    config: &'a [Member],
    read: RefCell<BTreeSet<String>>,
}

impl<'a> Reader<'a> {
    fn new(config: &'a [Member]) -> Reader<'a> {
        Reader { config, read: RefCell::new(BTreeSet::new()) }
    }

    fn value(&self, key: &str) -> Option<&'a Value> {
        self.read.borrow_mut().insert(key.to_string());
        member(self.config, key)
    }

    fn get(&self, key: &str) -> Option<String> {
        self.value(key).map(shown)
    }

    fn unread(&self, fields: &[FieldSpec]) -> Vec<(&'static str, String)> {
        let read = self.read.borrow();
        fields.iter().filter(|f| !read.contains(f.name)).filter_map(|f| Some((f.name, member(self.config, f.name).map(shown)?))).collect()
    }
}

fn tag_text(name: &str, t: &TagEntry) -> String {
    let r = Reader::new(&t.at.config);
    let marked =
        |k: &str| r.get(k).map(|v| if t.defaults.iter().any(|d| d == k) { format!("{v} (default)") } else { v }).unwrap_or_default();
    let mut out = format!("{name}  {}{}\n", r.get("type").unwrap_or_default(), r.get("unit").map(|u| format!(" {u}")).unwrap_or_default());
    if let Some(d) = r.get("description") {
        line(&mut out, "description", &d);
    }
    match (r.get("source"), t.evaluated) {
        (Some(s), _) => line(&mut out, "source", &format!("{s}  scan {}  deadband {}", marked("scan_rate"), marked("deadband"))),
        (None, Some(e)) => {
            line(&mut out, "derived", &format!("{}  deadband {}", r.get("derived").unwrap_or_default(), marked("deadband")));
            line(&mut out, "inputs", &format!("{} — evaluated on the {}", t.inputs.join(", "), e.name()));
        }
        (None, None) => {}
    }
    if let Some(g) = r.get("simulate") {
        line(&mut out, "simulate", &format!("{g}  (replaces the source under iron dev and --sim)"));
    }
    let alarms = r.value("alarms").and_then(alarm_summary);
    let evidence = evidence_lines(&r);
    for (k, v) in r.unread(&TAG_FIELDS) {
        line(&mut out, k, &v);
    }
    line(&mut out, "owned by", &format!("{} (area {})", t.at.owner, t.at.area));
    if let Some(alarms) = alarms {
        line(&mut out, "alarms", &alarms);
    }
    for (whose, evidence) in evidence {
        line(&mut out, EVIDENCE.name, &format!("{whose}{evidence}"));
    }
    if !t.referenced_by.is_empty() {
        line(&mut out, "read by", &t.referenced_by.join(", "));
    }
    if !t.feedback_for.is_empty() {
        line(&mut out, "feedback of", &t.feedback_for.join(", "));
    }
    if !t.at.shown_on.is_empty() {
        line(&mut out, "shown on", &t.at.shown_on.join(", "));
    }
    if !t.at.dashboards.is_empty() {
        line(&mut out, "dashboards", &t.at.dashboards.join(", "));
    }
    line(&mut out, "declared", &declared_text(&t.at));
    line(&mut out, "not built", &not_built());
    out
}

fn alarm_summary(alarms: &Value) -> Option<String> {
    let Value::Map(alarms) = alarms else { return None };
    let shown: Vec<String> = alarms
        .iter()
        .map(|a| {
            let f = |k: &str| match &a.value {
                Value::Map(fields) => member(fields, k).map(shown),
                _ => None,
            };
            let at = f("limit").or_else(|| f("state")).unwrap_or_default();
            format!("{} {at} (p{})", a.key, f("priority").unwrap_or_default())
        })
        .collect();
    Some(shown.join(" · "))
}

pub const SCHEDULE_TIME: &str =
    "in the local time of the box that runs iron server, its OS time zone; held while its clock is untrusted (command-path.md#schedules)";

pub const COMMANDS_SERVED: &str =
    "to a logged-in user whose role permits it; under iron dev and iron server --sim on loopback, to the simulator as `local` (security.md)";

fn command_text(name: &str, d: &Declared) -> String {
    let r = Reader::new(&d.config);
    let get = |k: &str| r.get(k);
    let or = |k: &str, none: &str| get(k).unwrap_or_else(|| none.to_string());
    let mut out =
        format!("{name}  {}{}  (command — WRITE path)\n", or("type", ""), get("unit").map(|u| format!(" {u}")).unwrap_or_default());
    line(&mut out, "target", &or("target", ""));
    let issued = format!(
        "role {} · confirm {} · cooldown {}",
        or("requires_role", "not set"),
        or("requires_confirm", "not set"),
        or("cooldown", "not set")
    );
    line(&mut out, "issued by", &issued);
    line(&mut out, "limits", &format!("{} · max step {}", or("limits", "not set"), or("max_step", "not set")));
    if let Some(f) = get("feedback_tag") {
        let within = get("feedback_timeout").map_or_else(|| "(no timeout set)".to_string(), |t| format!("within {t}"));
        let tolerance = get("feedback_tolerance").map(|t| format!(", ±{t}")).unwrap_or_default();
        line(&mut out, "feedback", &format!("{f} {within}{tolerance}"));
    }
    let evidence = evidence_lines(&r);
    for (k, v) in r.unread(&COMMAND_FIELDS) {
        line(&mut out, k, &v);
    }
    for (_, evidence) in evidence {
        line(&mut out, EVIDENCE.name, &evidence);
    }
    for alarm in rule_alarms(name, &d.config) {
        line(&mut out, "on failure", &format!("priority-1 alarm {alarm}"));
    }
    if has_schedule(&d.config) {
        line(&mut out, "schedules", SCHEDULE_TIME);
    }
    line(&mut out, "served", COMMANDS_SERVED);
    line(&mut out, "owned by", &format!("{} (area {})", d.owner, d.area));
    if !d.shown_on.is_empty() {
        line(&mut out, "shown on", &d.shown_on.join(", "));
    }
    if !d.dashboards.is_empty() {
        line(&mut out, "dashboards", &d.dashboards.join(", "));
    }
    line(&mut out, "declared", &declared_text(d));
    line(&mut out, "not built", &not_built());
    out
}

fn rule_alarms(command: &str, config: &[Member]) -> Vec<String> {
    let Some(Value::Map(rules)) = member(config, "rules") else { return Vec::new() };
    let alarms = rules.iter().filter_map(|rule| rule_alarm(&format!("{command}.{}", rule.key)));
    alarms.map(|key| format!("{}.alarms.{}", key.tag, key.alarm)).collect()
}

fn declared_text(d: &Declared) -> String {
    let instance = d.instance.as_ref().map(|i| format!(", expanded for instance {i}")).unwrap_or_default();
    format!("{}:{}{instance}", d.file, d.line)
}

fn arguments_text(i: &Instance) -> String {
    let given = i.given.iter().map(|(name, value)| format!("{name} = {}", shown(value)));
    let defaulted = i.defaulted.iter().map(|(name, value)| format!("{name} = {} (default)", shown(value)));
    given.chain(defaulted).collect::<Vec<_>>().join(", ")
}

fn instance_text(name: &str, i: &Instance) -> String {
    let mut out = format!("{name}  instance of {}\n", i.of);
    line(&mut out, "params", &arguments_text(i));
    if !i.overrides.is_empty() {
        line(&mut out, "overrides", &i.overrides.join(", "));
    }
    line(&mut out, "tags", &i.tags.join(", "));
    if !i.commands.is_empty() {
        line(&mut out, "commands", &i.commands.join(", "));
    }
    line(&mut out, "declared", &format!("{}:{}", i.at.file, i.at.line));
    line(&mut out, "in full", &format!("iron explain --effective {name}"));
    out
}

fn type_text(m: &Manifest, name: &str, t: &DeviceType) -> String {
    let mut out = format!("{name}  device type\n");
    if let Some(d) = &t.description {
        line(&mut out, "description", d);
    }
    if let Some(parent) = &t.extends {
        line(&mut out, "extends", parent);
    }
    for (param, p) in &t.params {
        let kind = p.kind.map_or("any", ParamKind::name);
        let need = p.default.as_ref().map_or_else(|| "required".to_string(), |d| format!("default {}", shown(d)));
        let about = p.description.as_ref().map(|d| format!(" — {d}")).unwrap_or_default();
        line(&mut out, "param", &format!("{param}: {kind}, {need}{about}"));
    }
    line(&mut out, "tags", &t.tags.join(", "));
    if !t.commands.is_empty() {
        line(&mut out, "commands", &t.commands.join(", "));
    }
    line(&mut out, "dashboard", if t.dashboard { "one screen per instance" } else { "none: a card for every tag" });
    let instances = m.instances_of(name);
    line(&mut out, "instances", &format!("{}: {}", instances.len(), instances.join(", ")));
    line(&mut out, "declared", &t.at.file);
    if let Some((package, _)) = in_package(&t.at.file) {
        line(
            &mut out,
            "package",
            &format!("{package}; the texts above are its author's words; override on an instance, or extend the type"),
        );
    }
    out
}

fn dashboard_text(name: &str, d: &Screen) -> String {
    let mut out = format!("{name}  dashboard, at #/{}/{name}\n", if d.is_area { "area" } else { "dashboard" });
    line(&mut out, "tags", &d.shown.tags().into_iter().collect::<Vec<_>>().join(", "));
    if !d.commands.is_empty() {
        line(&mut out, "commands", &d.commands.join(", "));
    }
    line(&mut out, "declared", &format!("{}:{}", d.shown.at.file, d.shown.at.line));
    out.push_str(&d.yaml());
    out
}

fn has_schedule(config: &[Member]) -> bool {
    let Some(Value::Map(rules)) = member(config, "rules") else { return false };
    rules.iter().any(|rule| matches!(&rule.value, Value::Map(fields) if member(fields, "at").or_else(|| member(fields, "from")).is_some()))
}

fn without_evidence(config: &[Member], omitted: &mut usize) -> Vec<Member> {
    let mut kept = Vec::with_capacity(config.len());
    for m in config {
        match (m.key.as_str(), &m.value) {
            (key, _) if key == EVIDENCE.name => *omitted += 1,
            ("alarms", Value::Map(alarms)) => {
                let mut inner = Vec::with_capacity(alarms.len());
                for a in alarms {
                    inner.push(match &a.value {
                        Value::Map(fields) => Member::new(a.key.clone(), Value::Map(without_evidence(fields, omitted))),
                        _ => a.clone(),
                    });
                }
                kept.push(Member::new("alarms", Value::Map(inner)));
            }
            _ => kept.push(m.clone()),
        }
    }
    kept
}

fn evidence_lines(r: &Reader) -> Vec<(String, String)> {
    let one = |fields: &[Member]| {
        let Some(Value::Map(e)) = member(fields, EVIDENCE.name) else { return None };
        let part = |k: &str| member(e, k).map(shown);
        let parts = [part(EVIDENCE_DOCUMENT), part(EVIDENCE_AT), part(EVIDENCE_QUOTE).map(|q| format!("\"{q}\""))];
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
    };
    r.value(EVIDENCE.name);
    let mut lines: Vec<(String, String)> = one(r.config).map(|e| (String::new(), e)).into_iter().collect();
    if let Some(Value::Map(alarms)) = r.value("alarms") {
        for a in alarms {
            if let Value::Map(fields) = &a.value {
                lines.extend(one(fields).map(|e| (format!("alarm {}: ", a.key), e)));
            }
        }
    }
    lines
}

fn shown(v: &Value) -> String {
    match v {
        Value::Raw(t) | Value::Text(t) => one_line(t),
        other => inline(other),
    }
}

fn line(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(out, "{:<12}{}", one_line(label), one_line(value));
}

fn not_built() -> String {
    format!("{} — not shown", NOT_IMPLEMENTED.join(", ").replace('_', " "))
}

fn field(config: &[Member], key: &str) -> Option<String> {
    member(config, key).and_then(|v| match v {
        Value::Raw(t) | Value::Text(t) => Some(t.clone()),
        _ => None,
    })
}

fn leaf(path: &str) -> String {
    path.split_once('.').map_or(path, |(_, rest)| rest).to_string()
}

fn names(items: &[String]) -> String {
    items.iter().map(|i| format!("`{i}`")).collect::<Vec<_>>().join(", ")
}

fn count(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

struct Route {
    alarm: String,
    priority: u8,
    steps: Json,
    summary: String,
}

fn routes<'a>(m: &Manifest, tags: impl Iterator<Item = (&'a str, &'a [Member])>) -> Vec<Route> {
    let mut out = Vec::new();
    for (path, config) in tags {
        let Some(Value::Map(alarms)) = member(config, "alarms") else { continue };
        for alarm in alarms {
            let (name, Value::Map(fields)) = (&alarm.key, &alarm.value) else { continue };
            let priority = member(fields, "priority").and_then(|v| match v {
                Value::Raw(t) | Value::Text(t) => t.parse::<u8>().ok(),
                _ => None,
            });
            let Some(priority) = priority else { continue };
            let steps = m.notifications.as_ref().and_then(|n| n.policies.get(&priority));
            let summary = match (m.notifications.as_ref(), steps) {
                (None, _) => "sent to no one".to_string(),
                (Some(_), None) => format!("no `{}` policy; shown in the UI only", model::policy_name(priority).unwrap_or("?")),
                (Some(_), Some(steps)) => steps
                    .iter()
                    .map(|s| {
                        let when = if s.after == Millis::ZERO {
                            "at once".to_string()
                        } else {
                            format!("after {} ms unacknowledged", s.after.as_ms())
                        };
                        format!("{} {when}", s.notify.join(", "))
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
            };
            let steps = steps.map_or_else(|| Json::Array(Vec::new()), |s| manifest::steps_json(s));
            out.push(Route { alarm: format!("{path}.alarms.{name}"), priority, steps, summary });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Member, Reader, Value};
    use iron_config::schema::{FieldSpec, Shape};

    #[test]
    fn req_agt_006_007_a_field_added_to_the_schema_is_shown_without_a_line_of_layout() {
        let schema = [FieldSpec { name: "type", shape: Shape::Text }, FieldSpec { name: "commissioned", shape: Shape::Text }];
        let config = [Member::new("type", Value::Raw("bool".into())), Member::new("commissioned", Value::Text("2026-03".into()))];
        let r = Reader::new(&config);
        assert_eq!(r.get("type").as_deref(), Some("bool"));
        assert_eq!(r.unread(&schema), [("commissioned", "2026-03".to_string())]);
    }
}
