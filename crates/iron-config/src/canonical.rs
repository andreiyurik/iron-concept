use crate::model::{Declaration, Notifications, Project, Step};
use crate::schema::EVIDENCE;
use crate::yaml::{Member, Value};
use iron_domain::fnv::fnv1a_64;
use iron_domain::history::Retention;
use iron_domain::time::Millis;
use std::collections::BTreeMap;

#[must_use]
pub fn config_hash(project: &Project) -> String {
    format!("{:016x}", fnv1a_64(canonical(project).as_bytes()))
}

#[must_use]
pub fn file_hash(text: &str) -> String {
    format!("{:016x}", fnv1a_64(text.as_bytes()))
}

fn canonical(project: &Project) -> String {
    let declared = &project.declared;
    let mut document = vec![
        Member::new("tags", entries(&declared.tags)),
        Member::new("commands", entries(&declared.commands)),
        Member::new("connections", entries(&declared.connections)),
        Member::new("historian", retention(&project.historian)),
    ];
    document.extend(project.notifications.as_ref().map(|n| Member::new("notifications", notifications(n))));
    if !project.mimics.is_empty() {
        document.push(Member::new("mimics", map(project.mimics.iter().map(|(name, m)| (name.clone(), Value::Text(m.svg.clone()))))));
    }
    if !project.dashboards.is_empty() {
        document
            .push(Member::new("dashboards", map(project.dashboards.iter().map(|(name, d)| (name.clone(), Value::Text(d.canonical()))))));
    }
    let mut out = String::new();
    encode(&Value::Map(document), &mut out);
    out
}

fn entries<K: ToString>(declarations: &BTreeMap<K, Declaration>) -> Value {
    map(declarations.iter().map(|(name, d)| (name.to_string(), running(d.effective()))))
}

fn running(fields: &[Member]) -> Value {
    Value::Map(fields.iter().filter(|m| m.key != EVIDENCE.name).map(running_member).collect())
}

fn running_member(member: &Member) -> Member {
    match &member.value {
        Value::Map(alarms) if member.key == "alarms" => {
            Member::new("alarms", map(alarms.iter().map(|a| (a.key.clone(), running_alarm(&a.value)))))
        }
        _ => member.clone(),
    }
}

fn running_alarm(alarm: &Value) -> Value {
    match alarm {
        Value::Map(fields) => running(fields),
        other => other.clone(),
    }
}

fn retention(retention: &Retention) -> Value {
    map(retention.entries().map(|(key, keep)| (key.to_string(), raw(keep.text()))))
}

fn notifications(n: &Notifications) -> Value {
    let recipients =
        n.recipients.iter().map(|(name, r)| (name.clone(), map([pair("channel", raw(&r.channel)), pair("address", raw(&r.address))])));
    let policies = n.policies.iter().map(|(priority, steps)| (priority.to_string(), Value::Seq(steps.iter().map(step).collect())));
    let liveness = map([
        pair("every", duration(n.liveness.every)),
        pair("notify", names(&n.liveness.notify)),
        pair("ping_every", duration(n.liveness.ping_every)),
    ]);
    let mut members = vec![pair("recipients", map(recipients)), pair("policies", map(policies)), pair("liveness", liveness)];
    members.extend(n.link.as_ref().map(|link| pair("link", raw(link))));
    map(members)
}

fn step(step: &Step) -> Value {
    map([pair("after", duration(step.after)), pair("notify", names(&step.notify))])
}

fn names(names: &[String]) -> Value {
    Value::Seq(names.iter().map(raw).collect())
}

fn duration(span: Millis) -> Value {
    raw(span.text())
}

fn raw(text: impl Into<String>) -> Value {
    Value::Raw(text.into())
}

fn pair(key: &str, value: Value) -> (String, Value) {
    (key.to_string(), value)
}

fn map(members: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Map(members.into_iter().map(|(key, value)| Member::new(key, value)).collect())
}

fn encode(value: &Value, out: &mut String) {
    match value {
        Value::Raw(text) => counted('r', text, out),
        Value::Text(text) => counted('t', text, out),
        Value::Seq(items) => {
            out.push('[');
            items.iter().for_each(|item| encode(item, out));
            out.push(']');
        }
        Value::Map(members) => {
            let mut sorted: Vec<&Member> = members.iter().collect();
            sorted.sort_by(|a, b| a.key.cmp(&b.key));
            out.push('{');
            for member in sorted {
                counted('k', &member.key, out);
                encode(&member.value, out);
            }
            out.push('}');
        }
    }
}

fn counted(kind: char, text: &str, out: &mut String) {
    out.push(kind);
    out.push_str(&text.len().to_string());
    out.push(':');
    out.push_str(text);
}
