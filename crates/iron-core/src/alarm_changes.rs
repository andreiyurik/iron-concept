use crate::equipment::{flatten, FieldChange, How};
use iron_config::diag::plural;
use iron_config::model::{Instance, Notifications, Project, Tag};
use iron_config::schema::NOTIFICATIONS;
use iron_config::visible::one_line;
use iron_config::{check, Files};
use iron_domain::alarm::{Condition, NamedAlarm};
use iron_domain::time::Millis;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const SHOWN: usize = 3;
const WATCHED: [&str; 6] = ["source", "derived", "type", "unit", "range", "scaling"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AlarmChange {
    pub change: How,
    pub weaker: bool,
    pub causes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub because: Option<&'static str>,
    pub fields: Vec<AlarmField>,
    pub alarms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AlarmField {
    #[serde(flatten)]
    pub field: FieldChange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weaker: Option<&'static str>,
}

#[derive(PartialEq)]
enum Watch {
    Unjudged,
    Level(f64),
    Told(BTreeMap<String, Millis>),
}

struct Fact {
    value: Option<String>,
    watch: Watch,
    weaker: &'static str,
}

type Facts = BTreeMap<String, Fact>;

struct Side<'a> {
    files: &'a Files,
    project: &'a Project,
    instances: BTreeMap<String, (&'a str, &'a Instance)>,
}

impl<'a> Side<'a> {
    fn new(files: &'a Files, project: &'a Project) -> Side<'a> {
        let owned = |(name, instance): (&'a String, &'a Instance)| {
            instance.tags.iter().map(move |tag| (format!("{name}.{tag}"), (name.as_str(), instance))).collect::<Vec<_>>()
        };
        Side { files, project, instances: project.instances.iter().flat_map(owned).collect() }
    }

    fn alarms(&self) -> BTreeMap<(&'a str, &'a str), (&'a Tag, &'a NamedAlarm)> {
        let of_tag = |(path, tag): (&'a iron_domain::path::TagPath, &'a Tag)| {
            tag.alarms.iter().map(move |alarm| ((path.as_str(), alarm.name.as_str()), (tag, alarm))).collect::<Vec<_>>()
        };
        self.project.tags.iter().flat_map(of_tag).collect()
    }

    fn defined_in(&self, tag: &str) -> BTreeSet<&'a str> {
        let Some((_, instance)) = self.instances.get(tag) else {
            return self.project.declared.tags.get(tag).map(|d| d.at().file.as_str()).into_iter().collect();
        };
        let mut files = BTreeSet::from([instance.at.file.as_str()]);
        let mut next = self.project.types.get(&instance.of);
        while let Some(of) = next.filter(|of| files.insert(of.at.file.as_str())) {
            next = of.extends.as_ref().and_then(|parent| self.project.types.get(parent));
        }
        files
    }

    fn facts(&self, path: &str, tag: &Tag, alarm: &NamedAlarm) -> Facts {
        let mut facts = Facts::new();
        let mut say = |field: &str, value: Option<String>, watch: Watch, weaker: &'static str| {
            facts.insert(field.to_string(), Fact { value: value.map(|v| self.without_instance(path, &v)), watch, weaker });
        };
        let later = |delay: Millis| (Some(delay.text()), Watch::Level(-as_number(delay)));
        match alarm.def.condition {
            Condition::High(limit) => say("limit", Some(limit.to_string()), Watch::Level(-limit), "raised further from normal"),
            Condition::Low(limit) => say("limit", Some(limit.to_string()), Watch::Level(limit), "raised further from normal"),
            Condition::State(state) => say("state", Some(state.to_string()), Watch::Unjudged, ""),
        }
        let (value, watch) = later(alarm.def.on_delay);
        say("on_delay", value, watch, "raised later");
        say("off_delay", Some(alarm.def.off_delay.text()), Watch::Unjudged, "");
        say("deadband", Some(alarm.def.deadband.to_string()), Watch::Unjudged, "");
        if let Some(info) = tag.alarm_info.get(&alarm.name) {
            say("priority", Some(info.priority.to_string()), Watch::Level(-f64::from(info.priority)), "less urgent");
            say("message", Some(info.message.clone()), Watch::Unjudged, "");
            say("cause", info.cause.clone(), Watch::Unjudged, "");
            say("consequence", info.consequence.clone(), Watch::Unjudged, "");
            say("operator_action", info.operator_action.clone(), Watch::Unjudged, "");
            say("adjustable", Some(info.adjustable.to_string()), Watch::Unjudged, "");
            if let Some(notifications) = &self.project.notifications {
                let told = told(notifications, info.priority);
                say("notified", Some(told_text(&told)), Watch::Told(told), "somebody is told later or not at all");
            }
        }
        let mut written = BTreeMap::new();
        let declared = self.project.declared.tags.get(path);
        declared.into_iter().flat_map(|d| d.effective()).for_each(|member| flatten(member, String::new(), &mut written));
        let suppressed = written.get(&format!("alarms.{}.suppressed_when", alarm.name));
        let watch = Watch::Level(if suppressed.is_some() { 0.0 } else { 1.0 });
        say("suppressed_when", suppressed.cloned(), watch, "silent while this is true");
        for (field, value) in written.iter().filter(|(field, _)| field.split('.').next().is_some_and(|first| WATCHED.contains(&first))) {
            say(&format!("tag.{field}"), Some(value.clone()), Watch::Unjudged, "");
        }
        say("tag.deadband", Some(tag.deadband.to_string()), Watch::Level(-tag.deadband), "only larger changes of the value are seen");
        let (value, watch) = tag.scan_rate.map_or((None, Watch::Unjudged), later);
        say("tag.scan_rate", value, watch, "read less often");
        facts
    }

    fn without_instance(&self, tag: &str, text: &str) -> String {
        let Some((name, _)) = self.instances.get(tag) else { return text.to_string() };
        let part_of_a_name = |c: char| c.is_alphanumeric() || c == '_';
        let (mut out, mut rest) = (String::new(), text);
        while let Some(at) = rest.find(name) {
            let (before, after) = (&rest[..at], &rest[at + name.len()..]);
            let whole = !before.ends_with(part_of_a_name) && !after.starts_with(part_of_a_name);
            let whole = whole && !(before.is_empty() && out.ends_with(part_of_a_name));
            out.push_str(before);
            out.push_str(if whole { "{instance}" } else { name });
            rest = after;
        }
        out + rest
    }
}

fn as_number(duration: Millis) -> f64 {
    duration.to_duration().as_secs_f64()
}

fn told(notifications: &Notifications, priority: u8) -> BTreeMap<String, Millis> {
    let mut told = BTreeMap::new();
    for step in notifications.policies.get(&priority).into_iter().flatten() {
        for name in &step.notify {
            let address = notifications.recipients.get(name).map(|r| format!(" ({} {})", r.channel, r.address));
            let first = told.entry(format!("{name}{}", address.unwrap_or_default())).or_insert(step.after);
            *first = step.after.min(*first);
        }
    }
    told
}

fn told_text(told: &BTreeMap<String, Millis>) -> String {
    let mut told: Vec<_> = told.iter().collect();
    told.sort_by_key(|(_, after)| **after);
    let told: Vec<String> = told
        .into_iter()
        .map(|(who, after)| if after.is_positive() { format!("{who} after {}", after.text()) } else { who.clone() })
        .collect();
    if told.is_empty() {
        "nobody".to_string()
    } else {
        told.join(", ")
    }
}

fn is_weaker(before: &Watch, after: &Watch) -> bool {
    match (before, after) {
        (Watch::Level(before), Watch::Level(after)) => after < before,
        (Watch::Told(before), Watch::Told(after)) => before.iter().any(|(who, at)| after.get(who).is_none_or(|later| later > at)),
        (Watch::Told(before), Watch::Unjudged) => !before.is_empty(),
        _ => false,
    }
}

fn differences(before: &Facts, after: &Facts) -> Vec<AlarmField> {
    let nothing = Fact { value: None, watch: Watch::Unjudged, weaker: "" };
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let differing = names.into_iter().filter_map(|name| {
        let (old, new) = (before.get(name).unwrap_or(&nothing), after.get(name).unwrap_or(&nothing));
        let weaker = is_weaker(&old.watch, &new.watch).then_some(old.weaker);
        let field = FieldChange { field: name.clone(), before: old.value.clone(), after: new.value.clone() };
        (old.value != new.value).then_some(AlarmField { field, weaker })
    });
    differing.collect()
}

fn what_it_was(facts: &Facts, change: How) -> Vec<AlarmField> {
    let tells = |name: &str, value: &str| {
        matches!(name, "limit" | "state" | "priority" | "suppressed_when") || (name == "on_delay" && value != "0s")
    };
    let told = facts.iter().filter_map(|(name, fact)| fact.value.as_ref().filter(|value| tells(name, value)).map(|value| (name, value)));
    told.map(|(name, value)| {
        let (before, after) = if change == How::Removed { (Some(value.clone()), None) } else { (None, Some(value.clone())) };
        AlarmField { field: FieldChange { field: name.clone(), before, after }, weaker: None }
    })
    .collect()
}

fn overrides_it(instance: &Instance, tag: &str, alarm: &str, fields: &[AlarmField]) -> bool {
    let of_tag = format!("tags.{}", tag.rsplit('.').next().unwrap_or(tag));
    let of_alarm = format!("{of_tag}.alarms.{alarm}");
    let place = |field: &AlarmField| match field.field.field.strip_prefix("tag.") {
        Some(field) => format!("{of_tag}.{field}"),
        None => format!("{of_alarm}.{}", field.field.field),
    };
    let places: BTreeSet<String> = fields.iter().map(place).chain([of_tag.clone(), of_alarm.clone()]).collect();
    instance.overrides.iter().any(|path| places.contains(path))
}

fn causes(tag: &str, alarm: &str, fields: &[AlarmField], [before, after]: [&Side; 2]) -> Vec<String> {
    let [was, is] = [before, after].map(|side| side.instances.get(tag).map(|(_, instance)| *instance));
    let unaffected = was.zip(is).filter(|(was, is)| {
        (&was.of, &was.given) == (&is.of, &is.given) && ![was, is].into_iter().any(|instance| overrides_it(instance, tag, alarm, fields))
    });
    let instance_file = unaffected.map(|(_, is)| is.at.file.as_str());
    let mut files: BTreeSet<&str> = before.defined_in(tag).union(&after.defined_in(tag)).copied().collect();
    if fields.iter().any(|f| f.field.field == "notified") {
        files.insert(NOTIFICATIONS.location.path());
    }
    let changed = |file: &&str| before.files.get(*file) != after.files.get(*file);
    let certain: Vec<String> =
        files.iter().copied().filter(changed).filter(|file| Some(*file) != instance_file).map(str::to_string).collect();
    if certain.is_empty() {
        files.into_iter().map(str::to_string).collect()
    } else {
        certain
    }
}

#[must_use]
pub fn alarm_changes(before: &Files, after: &Files) -> Vec<AlarmChange> {
    let projects = [check(before).project, check(after).project];
    let sides = [&Side::new(before, &projects[0]), &Side::new(after, &projects[1])];
    let [old, new] = [sides[0].alarms(), sides[1].alarms()];
    let mut groups: BTreeMap<AlarmChange, Vec<String>> = BTreeMap::new();
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (path, name) = *key;
        let facts = |side: &Side, found: Option<&(&Tag, &NamedAlarm)>| found.map(|(tag, alarm)| side.facts(path, tag, alarm));
        let (change, fields) = match (facts(sides[0], old.get(key)), facts(sides[1], new.get(key))) {
            (Some(was), None) => (How::Removed, what_it_was(&was, How::Removed)),
            (None, Some(is)) => (How::Added, what_it_was(&is, How::Added)),
            (Some(was), Some(is)) => (How::Changed, differences(&was, &is)),
            (None, None) => continue,
        };
        if change == How::Changed && fields.is_empty() {
            continue;
        }
        let instance = sides[0].instances.get(path).map(|(instance, _)| *instance);
        let because = match change {
            How::Removed if instance.is_some_and(|i| !projects[1].instances.contains_key(i)) => Some("its instance is gone"),
            How::Removed if !projects[1].tags.contains_key(path) => Some("its tag is gone"),
            _ => None,
        };
        let weaker = change == How::Removed || fields.iter().any(|f| f.weaker.is_some());
        let causes = causes(path, name, &fields, sides);
        let group = AlarmChange { change, weaker, causes, because, fields, alarms: Vec::new() };
        groups.entry(group).or_default().push(format!("{path}.{name}"));
    }
    let mut changes: Vec<AlarmChange> = groups.into_iter().map(|(group, alarms)| AlarmChange { alarms, ..group }).collect();
    changes.sort_by(|a, b| (b.weaker, &a.causes, &a.alarms).cmp(&(a.weaker, &b.causes, &b.alarms)));
    changes
}

#[must_use]
pub fn text(changes: &[AlarmChange]) -> String {
    let mut out = String::new();
    for (weaker, mark, what) in [(true, "⚠️  ", "weaker or gone"), (false, "", "new or changed, none of them weaker")] {
        let told: Vec<_> = changes.iter().filter(|c| c.weaker == weaker).collect();
        if told.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{mark}{} {what}:", plural(told.iter().map(|c| c.alarms.len()).sum(), "alarm"));
        for change in told {
            out.push_str(&group(change));
        }
    }
    out
}

fn group(change: &AlarmChange) -> String {
    let how = match change.change {
        How::Added => "added",
        How::Removed => "removed",
        How::Changed => "changed",
    };
    let because = change.because.map(|why| format!(", {why}")).unwrap_or_default();
    let more = change.alarms.len().saturating_sub(SHOWN);
    let more = if more == 0 { String::new() } else { format!(" and {more} more (--json names them)") };
    let named = change.alarms.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    let count = plural(change.alarms.len(), "alarm");
    let mut out = format!("  {}: {count} {how}{because}: {}{more}\n", one_line(&change.causes.join(", ")), one_line(&named));
    for AlarmField { field, weaker } in &change.fields {
        let side = |value: &Option<String>| one_line(value.as_deref().unwrap_or("(none)"));
        let values = match change.change {
            How::Added => side(&field.after),
            How::Removed => side(&field.before),
            How::Changed => format!("{} → {}", side(&field.before), side(&field.after)),
        };
        let weaker = weaker.map(|why| format!("  weaker: {why}")).unwrap_or_default();
        let _ = writeln!(out, "    {}: {values}{weaker}", one_line(&field.field));
    }
    out
}
