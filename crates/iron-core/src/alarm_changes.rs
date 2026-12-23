use crate::equipment::{flatten, FieldChange, How};
use iron_config::diag::{plural, Diagnostic, Severity};
use iron_config::model::{AlarmInfo, Instance, Notifications, Project, Tag};
use iron_config::schema::NOTIFICATIONS;
use iron_config::system_alarms::system_alarms;
use iron_config::visible::one_line;
use iron_config::{check, Checked, Files};
use iron_domain::alarm::{AlarmKey, Condition, NamedAlarm};
use iron_domain::time::Millis;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const SHOWN: usize = 3;
const WATCHED: [&str; 6] = ["source", "derived", "type", "unit", "range", "scaling"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Weaker,
    Check,
    NotWeaker,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AlarmChange {
    pub verdict: Verdict,
    pub causes: Vec<String>,
    pub change: How,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub because: Option<&'static str>,
    pub fields: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub weaker_by: Vec<String>,
    pub count: usize,
    pub values: Vec<Values>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Values {
    pub alarms: Vec<String>,
    pub fields: Vec<AlarmField>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unreadable {
    pub version: &'static str,
    pub first_error: Diagnostic,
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
    OnlyText,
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

    fn system_alarms(&self) -> BTreeMap<String, Facts> {
        let notified =
            |(key, info): (AlarmKey, AlarmInfo)| (format!("{}.{}", key.tag, key.alarm), self.notified(info.priority).into_iter().collect());
        system_alarms(self.project).into_iter().map(notified).collect()
    }

    fn notified(&self, priority: u8) -> Option<(String, Fact)> {
        let told = told(self.project.notifications.as_ref()?, priority);
        let fact = Fact { value: Some(told_text(&told)), watch: Watch::Told(told), weaker: "somebody is told later or not at all" };
        Some(("notified".to_string(), fact))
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
            say("message", Some(info.message.clone()), Watch::OnlyText, "");
            say("cause", info.cause.clone(), Watch::OnlyText, "");
            say("consequence", info.consequence.clone(), Watch::OnlyText, "");
            say("operator_action", info.operator_action.clone(), Watch::OnlyText, "");
            say("adjustable", Some(info.adjustable.to_string()), Watch::Unjudged, "");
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
        facts.extend(tag.alarm_info.get(&alarm.name).and_then(|info| self.notified(info.priority)));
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

fn verdict(before: &Watch, after: &Watch) -> Verdict {
    let weaker = |weaker: bool| if weaker { Verdict::Weaker } else { Verdict::NotWeaker };
    match (before, after) {
        (Watch::Level(before), Watch::Level(after)) if before != after => weaker(after < before),
        (Watch::Told(before), Watch::Told(after)) => weaker(before.iter().any(|(who, at)| after.get(who).is_none_or(|later| later > at))),
        (Watch::Told(before), _) => weaker(!before.is_empty()),
        (_, Watch::Told(_)) | (Watch::OnlyText, _) | (_, Watch::OnlyText) => Verdict::NotWeaker,
        _ => Verdict::Check,
    }
}

struct Difference {
    verdict: Verdict,
    fields: Vec<AlarmField>,
    weakened: Vec<f64>,
}

fn difference(before: &Facts, after: &Facts) -> Option<Difference> {
    let nothing = Fact { value: None, watch: Watch::Unjudged, weaker: "" };
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let mut difference = Difference { verdict: Verdict::NotWeaker, fields: Vec::new(), weakened: Vec::new() };
    for name in names {
        let (old, new) = (before.get(name).unwrap_or(&nothing), after.get(name).unwrap_or(&nothing));
        if old.value == new.value {
            continue;
        }
        let verdict = verdict(&old.watch, &new.watch);
        let field = FieldChange { field: name.clone(), before: old.value.clone(), after: new.value.clone() };
        difference.fields.push(AlarmField { field, weaker: (verdict == Verdict::Weaker).then_some(old.weaker) });
        difference.verdict = difference.verdict.min(verdict);
        difference.weakened.push(match (&old.watch, &new.watch) {
            (Watch::Level(before), Watch::Level(after)) => before - after,
            _ => 0.0,
        });
    }
    (!difference.fields.is_empty()).then_some(difference)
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

type Weakened = Vec<f64>;
type ByValues = BTreeMap<Vec<AlarmField>, (Weakened, Vec<String>)>;

#[derive(Default)]
struct Groups(BTreeMap<AlarmChange, ByValues>);

impl Groups {
    fn add(&mut self, alarm: String, group: AlarmChange, fields: Vec<AlarmField>, weakened: Weakened) {
        let names = |wanted: &dyn Fn(&AlarmField) -> bool| fields.iter().filter(|f| wanted(f)).map(|f| f.field.field.clone()).collect();
        let group = AlarmChange { fields: names(&|_| true), weaker_by: names(&|f| f.weaker.is_some()), ..group };
        self.0.entry(group).or_default().entry(fields).or_insert_with(|| (weakened, Vec::new())).1.push(alarm);
    }

    fn told(self) -> Vec<AlarmChange> {
        let told = self.0.into_iter().map(|(group, values)| {
            let mut values: Vec<_> = values.into_iter().collect();
            values.sort_by(|(_, (a, first)), (_, (b, second))| {
                b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal).then_with(|| first.cmp(second))
            });
            let count = values.iter().map(|(_, (_, alarms))| alarms.len()).sum();
            AlarmChange { count, values: values.into_iter().map(|(fields, (_, alarms))| Values { alarms, fields }).collect(), ..group }
        });
        told.collect()
    }
}

fn readable(version: &'static str, files: &Files) -> (Project, Option<Unreadable>) {
    let Checked { project, report } = check(files);
    let first_error = report.diagnostics.into_iter().find(|d| d.severity == Severity::Error).filter(|_| !files.is_empty());
    (project, first_error.map(|first_error| Unreadable { version, first_error }))
}

pub fn alarm_changes(before: &Files, after: &Files) -> Result<Vec<AlarmChange>, Vec<Unreadable>> {
    let ((before_project, unreadable_before), (after_project, unreadable_after)) = (readable("earlier", before), readable("later", after));
    let unreadable: Vec<Unreadable> = unreadable_before.into_iter().chain(unreadable_after).collect();
    if !unreadable.is_empty() {
        return Err(unreadable);
    }
    let sides = [&Side::new(before, &before_project), &Side::new(after, &after_project)];
    let [old, new] = [sides[0].alarms(), sides[1].alarms()];
    let mut groups = Groups::default();
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (path, name) = *key;
        let facts = |side: &Side, found: Option<&(&Tag, &NamedAlarm)>| found.map(|(tag, alarm)| side.facts(path, tag, alarm));
        let whole =
            |facts: &Facts, change, verdict| (change, Difference { verdict, fields: what_it_was(facts, change), weakened: Vec::new() });
        let (change, difference) = match (facts(sides[0], old.get(key)), facts(sides[1], new.get(key))) {
            (Some(was), None) => whole(&was, How::Removed, Verdict::Weaker),
            (None, Some(is)) => whole(&is, How::Added, Verdict::NotWeaker),
            (Some(was), Some(is)) => match difference(&was, &is) {
                Some(difference) => (How::Changed, difference),
                None => continue,
            },
            (None, None) => continue,
        };
        let instance = sides[0].instances.get(path).map(|(instance, _)| *instance);
        let because = match change {
            How::Removed if instance.is_some_and(|i| !after_project.instances.contains_key(i)) => Some("its instance is gone"),
            How::Removed if !after_project.tags.contains_key(path) => Some("its tag is gone"),
            _ => None,
        };
        let causes = causes(path, name, &difference.fields, sides);
        let group = group(difference.verdict, causes, change, because);
        groups.add(format!("{path}.{name}"), group, difference.fields, difference.weakened);
    }
    let [old, new] = [sides[0].system_alarms(), sides[1].system_alarms()];
    for (name, was) in &old {
        if let Some(difference) = new.get(name).and_then(|is| difference(was, is)) {
            let group = group(difference.verdict, vec![NOTIFICATIONS.location.path().to_string()], How::Changed, None);
            groups.add(name.clone(), group, difference.fields, difference.weakened);
        }
    }
    Ok(groups.told())
}

fn group(verdict: Verdict, causes: Vec<String>, change: How, because: Option<&'static str>) -> AlarmChange {
    AlarmChange { verdict, causes, change, because, fields: Vec::new(), weaker_by: Vec::new(), count: 0, values: Vec::new() }
}

#[must_use]
pub fn text(changes: &Result<Vec<AlarmChange>, Vec<Unreadable>>) -> String {
    let mut out = String::new();
    let changes = match changes {
        Ok(changes) => changes,
        Err(unreadable) => {
            for Unreadable { version, first_error } in unreadable {
                let (file, line) = (one_line(&first_error.location.file), first_error.location.line);
                let message = one_line(&first_error.message);
                let _ = writeln!(
                    out,
                    "⚠️  alarms are not compared: the {version} version has errors, the first in {file}:{line}: {message} [{}]",
                    first_error.code
                );
            }
            return out;
        }
    };
    for (verdict, title) in [
        (Verdict::Weaker, "⚠️  {} weaker or gone:"),
        (Verdict::Check, "⚠️  {} changed, check whether they still do their job:"),
        (Verdict::NotWeaker, "{} new, or changed and not weaker:"),
    ] {
        let told: Vec<_> = changes.iter().filter(|c| c.verdict == verdict).collect();
        if told.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{}", title.replace("{}", &plural(told.iter().map(|c| c.count).sum(), "alarm")));
        for change in told {
            out.push_str(&told_group(change));
        }
    }
    out
}

fn told_group(change: &AlarmChange) -> String {
    let how = match change.change {
        How::Added => "added",
        How::Removed => "removed",
        How::Changed => "changed",
    };
    let because = change.because.map(|why| format!(", {why}")).unwrap_or_default();
    let mut out = format!("  {}: {} {how}{because}", one_line(&change.causes.join(", ")), plural(change.count, "alarm"));
    for (at, values) in change.values.iter().take(SHOWN).enumerate() {
        let more = values.alarms.len().saturating_sub(SHOWN);
        let more = if more == 0 { String::new() } else { format!(" and {more} more (--json names them)") };
        let named = values.alarms.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
        let before = if at == 0 { ": " } else { "  " };
        let _ = writeln!(out, "{before}{}{more}", one_line(&named));
        for AlarmField { field, weaker } in &values.fields {
            let side = |value: &Option<String>| one_line(value.as_deref().unwrap_or("(none)"));
            let shown = match change.change {
                How::Added => side(&field.after),
                How::Removed => side(&field.before),
                How::Changed => format!("{} → {}", side(&field.before), side(&field.after)),
            };
            let weaker = weaker.map(|why| format!("  weaker: {why}")).unwrap_or_default();
            let _ = writeln!(out, "    {}: {shown}{weaker}", one_line(&field.field));
        }
    }
    if change.values.len() > SHOWN {
        let shown: usize = change.values.iter().take(SHOWN).map(|v| v.alarms.len()).sum();
        let _ = writeln!(out, "  and {} more with other values (--json lists them)", change.count - shown);
    }
    out
}
