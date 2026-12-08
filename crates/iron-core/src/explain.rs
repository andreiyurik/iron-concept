use crate::diag::Report;
use crate::edit::{inline, render, Value};
use crate::manifest::{self, Declared, Manifest, TagEntry, NOT_IMPLEMENTED, OWNER};
use crate::validate::Files;
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    Manifest,
    Ref(String),
    Area(String),
    Effective(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub found: bool,
    pub json: Json,
    pub text: String,
}

pub fn explain(files: &Files, query: &Query) -> Result<Answer, Report> {
    let m = manifest::build(files)?;
    Ok(match query {
        Query::Manifest => {
            let mut doc = m.to_json();
            doc["status"] = json!("ok");
            Answer { found: true, text: format!("{doc:#}\n"), json: doc }
        }
        Query::Ref(name) => reference(&m, name),
        Query::Area(area) => pack(&m, area),
        Query::Effective(scope) => effective(&m, scope.as_deref()),
    })
}

fn not_found(m: &Manifest, name: &str) -> Answer {
    let hint = if m.areas().contains(name) {
        format!("'{name}' is an area; use --area {name}")
    } else {
        "Name a tag or a command by its full path, for example zone_1.air_temperature.".into()
    };
    let json = json!({ "status": "not_found", "ref": name, "hint": hint });
    Answer { found: false, text: format!("'{name}' is not a tag or a command in this project\nhint: {hint}\n"), json }
}

fn reference(m: &Manifest, name: &str) -> Answer {
    let tag = m.tags.get(name);
    let command = m.commands.get(name);
    if tag.is_none() && command.is_none() {
        return not_found(m, name);
    }
    let one = |entry: Option<Json>| entry.map(|e| Map::from_iter([(name.to_string(), e)])).unwrap_or_default();
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "tags": one(tag.map(TagEntry::to_json)),
        "commands": one(command.map(Declared::to_json)),
        "not_implemented": NOT_IMPLEMENTED,
    });
    let mut text = String::new();
    if let Some(t) = tag {
        text.push_str(&tag_text(name, t));
    }
    if let Some(c) = command {
        text.push_str(&command_text(name, c));
    }
    Answer { found: true, json, text }
}

fn pack(m: &Manifest, area: &str) -> Answer {
    if !m.areas().contains(area) {
        return not_found(m, area);
    }
    let inside = |path: &str| path.split('.').next() == Some(area);
    let tags: Vec<(&String, &TagEntry)> = m.tags.iter().filter(|(_, t)| t.at.area == area).collect();
    let commands: Vec<(&String, &Declared)> = m.commands.iter().filter(|(_, c)| c.area == area).collect();
    let mut outside = BTreeSet::new();
    for (_, t) in &tags {
        outside.extend(t.inputs.iter().chain(&t.referenced_by).chain(&t.feedback_for).filter(|p| !inside(p)).cloned());
    }
    for (_, c) in &commands {
        outside.extend(field(&c.config, "feedback_tag").filter(|p| !inside(p)));
    }
    let mine: BTreeSet<&str> = tags.iter().map(|(p, _)| p.as_str()).chain(commands.iter().map(|(p, _)| p.as_str())).collect();
    let connections: Vec<(&String, Json)> = m
        .connections
        .iter()
        .filter(|(_, c)| c.used_by.iter().any(|u| mine.contains(u.as_str())))
        .map(|(n, c)| {
            let mut doc = c.to_json();
            doc["used_by"] = json!(c.used_by.iter().filter(|u| mine.contains(u.as_str())).collect::<Vec<_>>());
            (n, doc)
        })
        .collect();
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "area": area,
        "owner": OWNER,
        "tags": tags.iter().map(|(p, t)| ((*p).clone(), t.to_json())).collect::<Map<_, _>>(),
        "commands": commands.iter().map(|(p, c)| ((*p).clone(), c.to_json())).collect::<Map<_, _>>(),
        "connections": connections.iter().map(|(n, c)| ((*n).clone(), c.clone())).collect::<Map<_, _>>(),
        "outside": outside,
        "not_implemented": NOT_IMPLEMENTED,
    });

    let mut md = format!("# Area `{area}`\n\nOwner: {OWNER}. {} · {}.\n", count(tags.len(), "tag"), count(commands.len(), "command"));
    let tree = |entries: Vec<(String, Value)>| format!("```yaml\n{}```\n", render(&[(area.to_string(), Value::Map(entries))]));
    md.push_str("\n## Tags — READ path\n\n");
    md.push_str(&tree(tags.iter().map(|(p, t)| (leaf(p), Value::Map(t.at.config.clone()))).collect()));
    md.push_str("\n## Commands — WRITE path\n\n");
    if commands.is_empty() {
        md.push_str("None.\n");
    } else {
        md.push_str(&tree(commands.iter().map(|(p, c)| (leaf(p), Value::Map(c.config.clone()))).collect()));
    }
    let mut facts = String::new();
    for (p, t) in &tags {
        if let Some(e) = t.evaluated {
            let _ = writeln!(facts, "- `{p}` is derived from {}; evaluated on the {}.", names(&t.inputs), e.name());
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
        for (n, _) in &connections {
            md.push_str(&render(&[((*n).clone(), Value::Map(m.connections[*n].config.clone()))]));
        }
        md.push_str("```\n");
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
        return not_found(m, s);
    }
    let tags = group(m.tags.iter().filter(|(p, t)| wanted(p, &t.at.area)).map(|(p, t)| (p, &t.at)));
    let commands = group(m.commands.iter().filter(|(p, c)| wanted(p, &c.area)));
    let json = json!({
        "status": "ok",
        "manifest": manifest::FORMAT,
        "tags": manifest::to_json(&Value::Map(tags.clone())),
        "commands": manifest::to_json(&Value::Map(commands.clone())),
        "not_implemented": NOT_IMPLEMENTED,
    });
    let text = format!("# config/tags\n{}\n# config/commands\n{}", render(&tags), render(&commands));
    Answer { found: true, json, text }
}

fn group<'a>(entries: impl Iterator<Item = (&'a String, &'a Declared)>) -> Vec<(String, Value)> {
    let mut areas: Vec<(String, Value)> = Vec::new();
    for (path, d) in entries {
        let item = (leaf(path), Value::Map(d.config.clone()));
        match areas.iter_mut().find(|(a, _)| *a == d.area) {
            Some((_, Value::Map(items))) => items.push(item),
            _ => areas.push((d.area.clone(), Value::Map(vec![item]))),
        }
    }
    areas
}

fn tag_text(name: &str, t: &TagEntry) -> String {
    let c = &t.at.config;
    let get = |k: &str| c.iter().find(|(key, _)| key == k).map(|(_, v)| shown(v));
    let marked = |k: &str| get(k).map(|v| if t.defaults.iter().any(|d| d == k) { format!("{v} (default)") } else { v }).unwrap_or_default();
    let mut out = format!("{name}  {}{}\n", get("type").unwrap_or_default(), get("unit").map(|u| format!(" {u}")).unwrap_or_default());
    if let Some(d) = get("description") {
        line(&mut out, "description", &d);
    }
    match (get("source"), t.evaluated) {
        (Some(s), _) => line(&mut out, "source", &format!("{s}  scan {}  deadband {}", marked("scan_rate"), marked("deadband"))),
        (None, Some(e)) => {
            line(&mut out, "derived", &format!("{}  deadband {}", get("derived").unwrap_or_default(), marked("deadband")));
            line(&mut out, "inputs", &format!("{} — evaluated on the {}", t.inputs.join(", "), e.name()));
        }
        (None, None) => {}
    }
    for k in ["range", "scaling", "signal"] {
        if let Some(v) = get(k) {
            line(&mut out, k, &v);
        }
    }
    line(&mut out, "owned by", &format!("{} (area {})", t.at.owner, t.at.area));
    if let Some((_, Value::Map(alarms))) = c.iter().find(|(k, _)| k == "alarms") {
        let shown: Vec<String> = alarms
            .iter()
            .map(|(name, a)| {
                let f = |k: &str| match a {
                    Value::Map(fields) => fields.iter().find(|(key, _)| key == k).map(|(_, v)| shown(v)),
                    _ => None,
                };
                let at = f("limit").or_else(|| f("state")).unwrap_or_default();
                format!("{name} {at} (p{})", f("priority").unwrap_or_default())
            })
            .collect();
        line(&mut out, "alarms", &shown.join(" · "));
    }
    if !t.referenced_by.is_empty() {
        line(&mut out, "read by", &t.referenced_by.join(", "));
    }
    if !t.feedback_for.is_empty() {
        line(&mut out, "feedback of", &t.feedback_for.join(", "));
    }
    line(&mut out, "declared", &format!("{}:{}", t.at.file, t.at.line));
    line(&mut out, "not built", &not_built());
    out
}

fn command_text(name: &str, d: &Declared) -> String {
    let get = |k: &str| d.config.iter().find(|(key, _)| key == k).map(|(_, v)| shown(v));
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
        line(&mut out, "feedback", &format!("{f} within {}", or("feedback_timeout", "no timeout set")));
    }
    line(&mut out, "owned by", &format!("{} (area {})", d.owner, d.area));
    line(&mut out, "declared", &format!("{}:{}", d.file, d.line));
    line(&mut out, "not built", &not_built());
    out
}

fn shown(v: &Value) -> String {
    match v {
        Value::Raw(t) | Value::Text(t) => t.clone(),
        other => inline(other),
    }
}

fn line(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(out, "{label:<12}{value}");
}

fn not_built() -> String {
    format!("{} — not shown", NOT_IMPLEMENTED.join(", ").replace('_', " "))
}

fn field(config: &[(String, Value)], key: &str) -> Option<String> {
    config.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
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
