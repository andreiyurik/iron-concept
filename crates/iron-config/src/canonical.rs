use crate::model::{Declaration, Project};
use crate::yaml::{Member, Value};
use iron_domain::fnv::fnv1a_64;
use std::collections::BTreeMap;

#[must_use]
pub fn config_hash(project: &Project) -> String {
    format!("{:016x}", fnv1a_64(canonical(project).as_bytes()))
}

fn canonical(project: &Project) -> String {
    let declared = &project.declared;
    let sections = [
        ("tags", Some(entries(&declared.tags))),
        ("commands", Some(entries(&declared.commands))),
        ("connections", Some(entries(&declared.connections))),
        ("historian", declared.historian.as_ref().map(effective)),
        ("notifications", declared.notifications.as_ref().map(effective)),
    ];
    let document = sections.into_iter().filter_map(|(name, value)| Some(Member::new(name, value?))).collect();
    let mut out = String::new();
    encode(&Value::Map(document), &mut out);
    out
}

fn entries<K: ToString>(declarations: &BTreeMap<K, Declaration>) -> Value {
    Value::Map(declarations.iter().map(|(name, d)| Member::new(name.to_string(), effective(d))).collect())
}

fn effective(declaration: &Declaration) -> Value {
    Value::Map(declaration.effective().clone())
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
