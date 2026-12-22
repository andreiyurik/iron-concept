use crate::sim;
use iron_config::model::Tag;
use iron_config::schema::SCENARIOS_DIR;
use iron_config::{check, Files};
use iron_domain::alarm::{Condition, NamedAlarm};
use iron_domain::TagType;
use std::fmt::Write;
use std::time::Duration;

const ATTEMPTS: usize = 20;
const TIME_LIMIT: Duration = Duration::from_secs(5);
const SETTLED_AFTER_S: i64 = 5;
const DISTURBED_AT_S: i64 = 10;
const FORM: &str =
    "# `set` gives tags the values their devices would measure from time `t` on; `expect` checks\n# an alarm as active or normal, or a tag's value. Run it with `iron test --sim`.\n";

struct Moment {
    second: i64,
    entry: String,
}

struct Steps {
    set: Vec<Moment>,
    expect: Vec<Moment>,
}

pub fn passing(files: &Files, file: &str, name: &str) -> Option<String> {
    let project = check(files).project;
    let mut tags: Vec<_> = project.tags.iter().filter(|(_, tag)| tag.source.is_some()).collect();
    tags.sort_by_key(|(path, _)| !name.contains(path.area().as_str()));
    let settable = || tags.iter().copied();
    let alarms = settable().flat_map(|(path, tag)| tag.alarms.iter().filter_map(move |alarm| crossing(path.as_str(), tag, alarm)));
    let values = settable().map(|(path, tag)| holding(path.as_str(), tag));
    let mut alone: Files = files.clone();
    alone.retain(|file, _| !file.starts_with(SCENARIOS_DIR));
    let passes = |text: &String| {
        let mut files = alone.clone();
        files.insert(file.to_string(), text.clone());
        sim::test(&files, TIME_LIMIT).is_ok_and(|outcomes| outcomes.iter().all(|outcome| outcome.passed))
    };
    alarms.take(ATTEMPTS).chain(values.take(ATTEMPTS)).map(|steps| written(name, &steps)).find(passes)
}

fn crossing(path: &str, tag: &Tag, alarm: &NamedAlarm) -> Option<Steps> {
    let (normal, active) = match alarm.def.condition {
        Condition::State(state) => ((!state).to_string(), state.to_string()),
        Condition::High(limit) => either_side(tag, limit, 1.0)?,
        Condition::Low(limit) => either_side(tag, limit, -1.0)?,
    };
    let delay = alarm.def.on_delay.as_ms().div_euclid(1000) + 1;
    let state = |second, state| Moment { second, entry: format!("{path}.{}: {state}", alarm.name) };
    let set = |second, value| Moment { second, entry: format!("{path}: {value}") };
    Some(Steps {
        set: vec![set(0, normal), set(DISTURBED_AT_S, active)],
        expect: vec![state(SETTLED_AFTER_S, "normal"), state(DISTURBED_AT_S + delay + SETTLED_AFTER_S, "active")],
    })
}

fn either_side(tag: &Tag, limit: f64, outward: f64) -> Option<(String, String)> {
    let (lowest, highest) = tag.range?;
    let end = if outward > 0.0 { highest } else { lowest };
    let inside = limit - outward * (highest - lowest) / 10.0;
    Some((shown(tag, inside.clamp(lowest, highest)), shown(tag, f64::midpoint(limit, end))))
}

fn holding(path: &str, tag: &Tag) -> Steps {
    let value = match (tag.ty, tag.range) {
        (TagType::Bool, _) => "true".to_string(),
        (_, Some((lowest, highest))) => shown(tag, f64::midpoint(lowest, highest)),
        _ => "1".to_string(),
    };
    let entry = format!("{path}: {value}");
    Steps { set: vec![Moment { second: 0, entry: entry.clone() }], expect: vec![Moment { second: SETTLED_AFTER_S, entry }] }
}

fn shown(tag: &Tag, value: f64) -> String {
    let decimals = usize::from(tag.decimals().unwrap_or(0));
    let text = format!("{value:.decimals$}");
    text.parse::<f64>().map_or(text, |rounded| rounded.to_string())
}

fn written(name: &str, steps: &Steps) -> String {
    let mut text = format!("{FORM}name: {name}\n");
    for (list, time, body, moments) in [("timeline", "t", "set", &steps.set), ("assertions", "at", "expect", &steps.expect)] {
        let _ = writeln!(text, "{list}:");
        for moment in moments {
            let _ = writeln!(text, "  - {time}: {}s\n    {body}: {{ {} }}", moment.second, moment.entry);
        }
    }
    text
}
