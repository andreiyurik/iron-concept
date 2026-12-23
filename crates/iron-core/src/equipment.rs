use crate::drawing;
use crate::edit::{inline, Value};
use crate::manifest::source_host;
use crate::package::{self, REQUIRES_CONFIRM};
use crate::plc::{is_part_of_a_program, is_shared, PLC_DIR};
use crate::screen::written;
use iron_config::dashboard::{Dashboard, Show, Widget};
use iron_config::diag::plural;
use iron_config::model::{Declaration, Project};
use iron_config::schema::EVIDENCE;
use iron_config::visible::one_line;
use iron_config::yaml::Member;
use iron_config::{check, file_hash, Files};
use iron_domain::expr::Expr;
use iron_domain::rule::Trigger;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const TAG_FIELDS_WITHOUT_EFFECT: [&str; 5] = ["description", "unit", "alarms", "simulate", EVIDENCE.name];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Command,
    Tag,
    Connection,
    Button,
    Program,
    Dashboard,
    Package,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub kind: Kind,
    pub name: String,
    pub change: How,
    pub file: String,
    pub line: usize,
    pub fields: Vec<FieldChange>,
    pub commands: BTreeSet<String>,
}

type Reach = BTreeMap<(Kind, String), BTreeSet<String>>;

struct Entry {
    file: String,
    line: usize,
    fields: BTreeMap<String, String>,
}

#[must_use]
pub fn changes(before: &Files, after: &Files) -> Vec<Change> {
    let programs = programs(before, after);
    let packages = packages(before, after);
    let (before, after) = (check(before).project, check(after).project);
    let mut reached = reach(&before);
    for (key, commands) in reach(&after) {
        reached.entry(key).or_default().extend(commands);
    }
    let programs = programs.into_iter().map(|program| Change { commands: commands_on(&program.name, [&before, &after]), ..program });
    reached
        .into_iter()
        .filter_map(|((kind, name), commands)| compare(kind, name, commands, &before, &after))
        .chain(programs)
        .chain(packages)
        .collect()
}

fn programs(before: &Files, after: &Files) -> Vec<Change> {
    let sources: BTreeSet<&String> = before.keys().chain(after.keys()).filter(|file| is_part_of_a_program(file)).collect();
    let differing = sources.into_iter().filter(|file| before.get(*file) != after.get(*file));
    differing
        .map(|file| {
            let (old, new) = (before.get(file), after.get(file));
            let hash = |text: Option<&String>| text.map(|text| file_hash(text));
            Change {
                kind: Kind::Program,
                name: file.clone(),
                change: match (old, new) {
                    (None, _) => How::Added,
                    (_, None) => How::Removed,
                    _ => How::Changed,
                },
                file: file.clone(),
                line: 1,
                fields: vec![FieldChange { field: "program".to_string(), before: hash(old), after: hash(new) }],
                commands: BTreeSet::new(),
            }
        })
        .collect()
}

fn packages(before: &Files, after: &Files) -> Vec<Change> {
    let names: BTreeSet<&str> = package::names(before).union(&package::names(after)).copied().collect();
    let changed = names.into_iter().filter_map(|name| {
        let (old, new) = (package::that_move_equipment(before, name), package::that_move_equipment(after, name));
        let fields: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        let fields = fields.into_iter().filter(|field| old.get(*field) != new.get(*field));
        let fields: Vec<FieldChange> = fields
            .map(|field| FieldChange { field: field.clone(), before: old.get(field).cloned(), after: new.get(field).cloned() })
            .collect();
        (!fields.is_empty()).then(|| Change {
            kind: Kind::Package,
            name: name.to_string(),
            change: match (old.is_empty(), new.is_empty()) {
                (true, _) => How::Added,
                (_, true) => How::Removed,
                _ => How::Changed,
            },
            file: format!("{}{}", package::directory(name), package::MANIFEST),
            line: 1,
            fields,
            commands: BTreeSet::new(),
        })
    });
    changed.collect()
}

fn commands_on(program: &str, versions: [&Project; 2]) -> BTreeSet<String> {
    let connection = (!is_shared(program)).then(|| program.trim_start_matches(PLC_DIR).split('/').next().unwrap_or_default());
    let commands = versions.into_iter().flat_map(|project| &project.commands);
    commands
        .filter(|(_, command)| source_host(&command.target).is_some_and(|host| connection.is_none_or(|connection| host == connection)))
        .map(|(path, _)| path.to_string())
        .collect()
}

fn compare(kind: Kind, name: String, commands: BTreeSet<String>, before: &Project, after: &Project) -> Option<Change> {
    let (old, new) = (entry(before, kind, &name), entry(after, kind, &name));
    let change = match (&old, &new) {
        (None, None) => return None,
        (None, Some(_)) => How::Added,
        (Some(_), None) => How::Removed,
        (Some(old), Some(new)) if old.fields == new.fields => return None,
        (Some(_), Some(_)) => How::Changed,
    };
    let value = |entry: &Option<Entry>, field: &str| entry.as_ref().and_then(|e| e.fields.get(field).cloned());
    let named: BTreeSet<&String> = old.iter().chain(&new).flat_map(|e| e.fields.keys()).collect();
    let fields = named
        .into_iter()
        .map(|field| FieldChange { field: field.clone(), before: value(&old, field), after: value(&new, field) })
        .filter(|f| f.before != f.after)
        .collect();
    let (file, line) = new.or(old).map(|e| (e.file, e.line))?;
    Some(Change { kind, name, change, file, line, fields, commands })
}

fn reach(project: &Project) -> Reach {
    let mut reach = Reach::new();
    for (path, command) in &project.commands {
        let mut from = Trace { project, command: path.as_str(), reach: &mut reach };
        from.note(Kind::Command, path.as_str());
        if let Some(host) = source_host(&command.target) {
            from.note(Kind::Connection, &host);
        }
        if let Some(tag) = &command.def.feedback_tag {
            from.tag(tag.as_str());
        }
        for rule in &command.rules {
            if let Trigger::Condition { when, until } = &rule.def.trigger {
                from.expression(&when.expr);
                until.iter().for_each(|until| from.expression(&until.expr));
            }
        }
    }
    for name in project.declared.commands.keys() {
        reach.entry((Kind::Command, name.to_string())).or_default().insert(name.to_string());
    }
    for (name, mimic) in &project.mimics {
        for button in drawing::buttons(&mimic.svg) {
            reach.entry((Kind::Button, name.clone())).or_default().insert(button.command);
        }
    }
    for (name, dashboard) in &project.dashboards {
        for command in dashboard.commands(project) {
            reach.entry((Kind::Dashboard, name.clone())).or_default().insert(command.to_string());
        }
    }
    reach
}

struct Trace<'a> {
    project: &'a Project,
    command: &'a str,
    reach: &'a mut Reach,
}

impl Trace<'_> {
    fn note(&mut self, kind: Kind, name: &str) -> bool {
        self.reach.entry((kind, name.to_string())).or_default().insert(self.command.to_string())
    }

    fn expression(&mut self, expr: &Expr) {
        expr.refs().into_iter().for_each(|tag| self.tag(tag));
    }

    fn tag(&mut self, name: &str) {
        if !self.note(Kind::Tag, name) {
            return;
        }
        let project = self.project;
        let Some(tag) = project.tags.get(name) else { return };
        if let Some(host) = tag.source.as_ref().and_then(source_host) {
            self.note(Kind::Connection, &host);
        }
        tag.derived.iter().for_each(|derived| self.expression(derived));
    }
}

fn entry(project: &Project, kind: Kind, name: &str) -> Option<Entry> {
    match kind {
        Kind::Program | Kind::Package => None,
        Kind::Command => project.declared.commands.get(name).map(|d| declared(d, &[])),
        Kind::Tag => project.declared.tags.get(name).map(|d| declared(d, &TAG_FIELDS_WITHOUT_EFFECT)),
        Kind::Connection => project.declared.connections.get(name).map(|d| declared(d, &[EVIDENCE.name])),
        Kind::Button => project.mimics.get(name).map(|mimic| {
            let shown: Vec<String> =
                drawing::buttons(&mimic.svg).iter().map(|b| format!("{:?} sends {} = {}", b.label, b.command, b.value)).collect();
            Entry {
                file: drawing::file(name),
                line: 1,
                fields: [("buttons".to_string(), shown.join(", ")), ("drawing".to_string(), file_hash(&mimic.svg))].into(),
            }
        }),
        Kind::Dashboard => project.dashboards.get(name).map(|dashboard| Entry {
            file: dashboard.at.file.clone(),
            line: dashboard.at.line,
            fields: screen(project, dashboard),
        }),
    }
}

fn screen(project: &Project, dashboard: &Dashboard) -> BTreeMap<String, String> {
    let mut fields: BTreeMap<String, String> = dashboard.title.iter().map(|title| ("title".to_string(), title.clone())).collect();
    for (at, widget) in dashboard.widgets.iter().enumerate() {
        let shown = |widget| inline(&Value::Map(written(widget)));
        fields.insert(format!("widgets.{at}"), shown(widget));
        for area in areas_it_names(widget) {
            let title = project.dashboards.get(area).and_then(|shown_there| shown_there.title.clone());
            fields.extend(title.map(|title| (format!("widgets.{at}.{area}.title"), title)));
        }
        if let Show::Faceplate { area, widgets } = &widget.show {
            if project.dashboards.contains_key(area) {
                fields.insert(format!("widgets.{at}.{area}"), widgets.iter().map(shown).collect::<Vec<_>>().join(", "));
            }
        }
    }
    fields
}

fn areas_it_names(widget: &Widget) -> Vec<&str> {
    let (own, inner) = match &widget.show {
        Show::Faceplate { area, widgets } => (vec![area.as_str()], widgets.as_slice()),
        Show::AlarmPanel { areas } => (areas.iter().map(String::as_str).collect(), [].as_slice()),
        _ => return Vec::new(),
    };
    let own = own.into_iter().filter(|_| widget.title.is_none());
    own.chain(inner.iter().flat_map(areas_it_names)).collect()
}

fn declared(declaration: &Declaration, without: &[&str]) -> Entry {
    let mut fields = BTreeMap::new();
    for member in declaration.effective().iter().filter(|m| !without.contains(&m.key.as_str())) {
        flatten(member, String::new(), &mut fields);
    }
    Entry { file: declaration.at().file.clone(), line: declaration.at().line, fields }
}

pub(crate) fn flatten(member: &Member, prefix: String, out: &mut BTreeMap<String, String>) {
    let path = format!("{prefix}{}", member.key);
    match &member.value {
        Value::Map(inner) if !inner.is_empty() => inner.iter().for_each(|m| flatten(m, format!("{path}."), out)),
        value => drop(out.insert(path, inline(value))),
    }
}

const TOGETHER: [&[&str]; 6] = [
    &["target", "source", "host", "port", "unit", "type", "derived"],
    &["limits", "max_step", "cooldown", "requires_confirm", "requires_role"],
    &["feedback_tag", "feedback_timeout", "feedback_tolerance"],
    &["protection"],
    &[
        "order",
        "cpu",
        "rack",
        "slot",
        "path",
        "serial",
        "baud",
        "parity",
        "stop_bits",
        "framing",
        "security",
        "server_certificate",
        "user",
        "client_id",
    ],
    &["scan_rate", "deadband", "range", "signal", "scaling", "max_age", "timeout", "retries"],
];

const BETWEEN_FIELDS: &str = " · ";
const ONLY_PACING_READS: [&str; 3] = ["max_block", "max_gap", "concurrency"];
const WIDGETS_THAT_ONLY_SHOW_VALUES: [&str; 3] = ["{ type: numeric,", "{ type: trend,", "{ type: alarm_panel"];

fn cannot_matter(kind: Kind, field: &FieldChange) -> bool {
    let name = field.field.as_str();
    match kind {
        Kind::Command => name == "description" || name.split('.').next() == Some(EVIDENCE.name),
        Kind::Tag => false,
        Kind::Connection => ONLY_PACING_READS.contains(&name),
        Kind::Button => name == "drawing",
        Kind::Dashboard => {
            let only_shows = |text: &str| WIDGETS_THAT_ONLY_SHOW_VALUES.iter().any(|widget| text.starts_with(widget));
            name.split('.').count() == 2 && field.after.as_deref().is_some_and(only_shows)
        }
        Kind::Program => true,
        Kind::Package => false,
    }
}

fn line_of(field: &str) -> (usize, usize, &str) {
    let mut parts = field.split('.');
    let first = parts.next().unwrap_or_default();
    let place = |line: &&[&str]| line.iter().position(|name| *name == first);
    let found = TOGETHER.iter().enumerate().find_map(|(at, line)| place(line).map(|within| (at, within, "")));
    let entry = field.match_indices('.').nth(1).map_or(field, |(end, _)| &field[..end]);
    found.unwrap_or((TOGETHER.len(), 0, entry))
}

const WITHOUT_THE_GUARD: &str = " (the server accepts it unconfirmed, and a rule may send it if requires_role is operator)";
const GUARD_REMOVED: &str =
    " ⚠️  a guard is removed: the server no longer refuses an unconfirmed request, and a rule may now send it if requires_role is operator";

const LEFT_TO_THE_INSTANCE: &str =
    " (each instance decides; where it is false, the server accepts it unconfirmed, and a rule may send it if requires_role is operator)";
const GUARD_WEAKENED: &str =
    " ⚠️  a guard is weakened: where it is false, the server no longer refuses an unconfirmed request, and a rule may now send it if requires_role is operator";

fn about_the_guard(kind: Kind, field: &FieldChange) -> &'static str {
    let is_the_guard = match kind {
        Kind::Command => field.field == REQUIRES_CONFIRM,
        Kind::Package => package::is_confirmation_of_a_command(&field.field),
        _ => false,
    };
    match (field.before.as_deref(), field.after.as_deref()) {
        (_, None | Some("true")) => "",
        _ if !is_the_guard => "",
        (Some("true"), Some(after)) if after != "false" || field.field.ends_with(".default") => GUARD_WEAKENED,
        (None, Some("false")) => WITHOUT_THE_GUARD,
        (Some(_), Some("false")) => GUARD_REMOVED,
        (_, Some(_)) => LEFT_TO_THE_INSTANCE,
    }
}

fn told(value: &str) -> String {
    let value = one_line(value);
    let looks_like_iron = value.contains(['·', '→', '⚠', '(']);
    let is_quoted = serde_json::from_str::<String>(&value).is_ok();
    if looks_like_iron && !is_quoted {
        serde_json::Value::from(value).to_string()
    } else {
        value
    }
}

fn what_a_new_one_does(change: &Change) -> String {
    let (rest, shown): (Vec<_>, Vec<_>) = change.fields.iter().partition(|f| cannot_matter(change.kind, f));
    let mut lines: BTreeMap<_, BTreeMap<_, String>> = BTreeMap::new();
    for f in shown {
        let (line, within, entry) = line_of(&f.field);
        let value = told(f.after.as_deref().unwrap_or_default());
        let meaning = about_the_guard(change.kind, f);
        let said = format!("{}: {value}{meaning}", one_line(&f.field));
        lines.entry((line, entry)).or_default().insert((within, f.field.as_str()), said);
    }
    let mut out = String::new();
    for line in lines.into_values() {
        let _ = writeln!(out, "    {}", line.into_values().collect::<Vec<_>>().join(BETWEEN_FIELDS));
    }
    if !rest.is_empty() && change.kind != Kind::Program {
        let names = one_line(&rest.iter().map(|f| f.field.as_str()).collect::<Vec<_>>().join(", "));
        let _ = writeln!(out, "    also sets {names} (--json shows the values)");
    }
    out
}

#[must_use]
pub fn text(changes: &[Change]) -> String {
    let mut out = String::new();
    if changes.is_empty() {
        return out;
    }
    let _ = writeln!(out, "⚠️  {} can move equipment:", plural(changes.len(), "change"));
    for c in changes {
        let (kind, how) = match (c.kind, c.change) {
            (Kind::Command, how) => ("command", how),
            (Kind::Tag, how) => ("tag", how),
            (Kind::Connection, how) => ("connection", how),
            (Kind::Program, how) => ("PLC program", how),
            (Kind::Package, how) => ("package", how),
            (Kind::Button, how) => ("mimic with buttons,", how),
            (Kind::Dashboard, how) => ("dashboard with buttons,", how),
        };
        let how = match how {
            How::Added => "added",
            How::Removed => "removed",
            How::Changed => "changed",
        };
        let commands = c.commands.iter().map(String::as_str).collect::<Vec<_>>().join(", ");
        let why = if c.kind == Kind::Command || c.commands.is_empty() { String::new() } else { format!(" — reaches {commands}") };
        let _ = writeln!(out, "  {kind} {} {how}  {}:{}{}", one_line(&c.name), one_line(&c.file), c.line, one_line(&why));
        if c.change == How::Added {
            out.push_str(&what_a_new_one_does(c));
            continue;
        }
        for f in &c.fields {
            let side = |v: &Option<String>| v.as_deref().map_or_else(|| "(none)".to_string(), told);
            let meaning = about_the_guard(c.kind, f);
            let _ = writeln!(out, "    {}: {} → {}{meaning}", one_line(&f.field), side(&f.before), side(&f.after));
        }
    }
    out
}
