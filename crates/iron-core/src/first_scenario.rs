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
const HIGH_WORDS: &[&str] = &["hot", "high", "over", "above", "full"];
const LOW_WORDS: &[&str] = &["cold", "frost", "low", "under", "below", "dry", "empty"];
const WHAT_A_WORD_IS_ABOUT: &[(&str, &str)] =
    &[("hot", "temp"), ("cold", "temp"), ("frost", "temp"), ("dry", "moisture"), ("full", "level"), ("empty", "level")];
const STATE_WORDS: &[&str] = &["trip", "trips", "fault", "fails", "stopped"];
const FORM: &str =
    "# `set` gives tags the values their devices would measure from time `t` on; `expect` checks\n# an alarm as active, normal, or suppressed, or a tag's value. Run it with `iron test --sim`.\n";

struct Moment {
    second: i64,
    entry: String,
}

struct Steps {
    checks: String,
    set: Vec<Moment>,
    expect: Vec<Moment>,
}

pub struct Scenario {
    pub text: String,
    pub checks: String,
}

pub fn passing(files: &Files, file: &str, name: &str) -> Option<Scenario> {
    let project = check(files).project;
    let (named, others): (Vec<_>, Vec<_>) =
        project.tags.iter().filter(|(_, tag)| tag.source.is_some()).partition(|(path, _)| mentions(name, path.area().as_str()));
    let mut alone: Files = files.clone();
    alone.retain(|file, _| !file.starts_with(SCENARIOS_DIR));
    let passes = |scenario: &Scenario| {
        let mut files = alone.clone();
        files.insert(file.to_string(), scenario.text.clone());
        sim::test(&files, TIME_LIMIT).is_ok_and(|outcomes| outcomes.iter().all(|outcome| outcome.passed))
    };
    let found = [named, others].into_iter().find_map(|tags| {
        let mut alarms: Vec<_> =
            tags.iter().flat_map(|(path, tag)| tag.alarms.iter().map(move |alarm| (path.as_str(), *tag, alarm))).collect();
        alarms.sort_by_key(|(path, _, alarm)| std::cmp::Reverse(fit(name, path, alarm)));
        let alarms = alarms.into_iter().filter_map(|(path, tag, alarm)| crossing(path, tag, alarm)).take(ATTEMPTS);
        let values = tags.iter().map(|(path, tag)| holding(path.as_str(), tag)).take(ATTEMPTS);
        alarms.chain(values).map(|steps| Scenario { text: written(name, &steps), checks: steps.checks }).find(passes)
    });
    found
}

fn mentions(name: &str, part: &str) -> bool {
    format!("_{name}_").contains(&format!("_{part}_"))
}

fn fit(name: &str, path: &str, alarm: &NamedAlarm) -> usize {
    let leaf = path.split_once('.').map_or(path, |(_, leaf)| leaf);
    let direction = match alarm.def.condition {
        Condition::High(_) => HIGH_WORDS,
        Condition::Low(_) => LOW_WORDS,
        Condition::State(_) => STATE_WORDS,
    };
    let words = [leaf, alarm.name.as_str()].into_iter().flat_map(|text| text.split('_'));
    let said = words.filter(|word| mentions(name, word)).count();
    let meant = direction.iter().filter(|word| mentions(name, word)).count();
    let measured = WHAT_A_WORD_IS_ABOUT.iter().any(|(word, quantity)| mentions(name, word) && leaf.contains(quantity));
    2 * said + 2 * meant + usize::from(measured)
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
        checks: format!("the alarm {path}.{}", alarm.name),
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
    Steps {
        checks: format!("the value of {path}"),
        set: vec![Moment { second: 0, entry: entry.clone() }],
        expect: vec![Moment { second: SETTLED_AFTER_S, entry }],
    }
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
