use iron_domain::alarm_state::{Change, Lifecycle};
use iron_domain::auth::Actor;
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::AlarmTransition;
use iron_domain::{Quality, Value};
use iron_server::TagState;

use crate::text::{duration, shorten, utc, Text};

pub const MAX_NAME_CHARS: usize = 200;
pub const MAX_MESSAGE_CHARS: usize = 1000;
pub const MAX_LINK_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Subject<'a> {
    pub tag: &'a TagPath,
    pub alarm: &'a str,
    pub priority: u8,
    pub message: &'a str,
    pub limit: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUp<'a> {
    Acknowledged(Option<&'a Actor>),
    ReturnedToNormal,
}

#[must_use]
pub fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        let short = format!("{n:.6}");
        short.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[must_use]
pub fn detail(subject: &Subject<'_>, value: Option<&TagState>) -> String {
    let limit = subject.limit.map(|l| format!("limit {}", number(l)));
    let shown = value.and_then(|v| {
        let text = match v.value? {
            Value::Number(n) => number(n),
            Value::Bool(b) => b.to_string(),
        };
        let quality = match v.quality {
            Quality::Good => "",
            Quality::Uncertain => ", UNCERTAIN",
            Quality::Bad => ", BAD",
        };
        Some(format!("{text}{quality}"))
    });
    match (shown, limit) {
        (Some(v), Some(l)) => format!("Value {v} ({l})"),
        (Some(v), None) => format!("Value {v}"),
        (None, Some(l)) => format!("No current value ({l})"),
        (None, None) => String::new(),
    }
}

fn what(change: &Change) -> &'static str {
    match change {
        Change::Event { transition: AlarmTransition::Active, late: false, .. } => "ACTIVE",
        Change::Event { transition: AlarmTransition::Active, late: true, .. } => "ACTIVE (reported late)",
        Change::Event { transition: AlarmTransition::Rtn, .. } => "RETURNED TO NORMAL",
        Change::Acknowledged => "ACKNOWLEDGED",
        Change::Shelved { .. } => "SHELVED",
        Change::Unshelved => "UNSHELVED, STILL UNACKNOWLEDGED",
        Change::ShelveExpired { .. } => "SHELVE EXPIRED, STILL UNACKNOWLEDGED",
        Change::RemovedFromService => "REMOVED FROM SERVICE",
        Change::ReturnedToService => "BACK IN SERVICE, STILL UNACKNOWLEDGED",
        Change::Suppressed => "SUPPRESSED",
        Change::Unsuppressed => "NO LONGER SUPPRESSED, STILL UNACKNOWLEDGED",
    }
}

fn heading(text: &mut Text, priority: u8, what: &str, subject: &Subject<'_>) {
    text.bold(&format!("P{priority} {what}")).line();
    text.plain(&shorten(subject.tag.as_str(), MAX_NAME_CHARS)).plain("  ").plain(&shorten(subject.alarm, MAX_NAME_CHARS)).line();
    text.plain(&shorten(subject.message, MAX_MESSAGE_CHARS));
}

fn footer(text: &mut Text, at: Timestamp, seq: Option<i64>, link: Option<&str>) {
    match seq {
        Some(seq) => text.line().plain(&format!("{}  #{seq}", utc(at))),
        None => text.line().plain(&utc(at)),
    };
    if let Some(link) = link {
        text.line().plain(&shorten(link, MAX_LINK_CHARS));
    }
}

#[must_use]
pub fn alarm(subject: &Subject<'_>, change: &Change, state: Lifecycle, detail: &str, at: Timestamp, seq: i64, link: Option<&str>) -> Text {
    let mut text = Text::default();
    let what = match (change, state) {
        (Change::Event { transition: AlarmTransition::Active, .. }, Lifecycle::UnackRtn) => "ACTIVE, ALREADY RETURNED TO NORMAL",
        (Change::Unsuppressed, Lifecycle::UnackActive) => "ACTIVE",
        _ => what(change),
    };
    heading(&mut text, subject.priority, what, subject);
    if !detail.is_empty() {
        text.line().plain(detail);
    }
    footer(&mut text, at, Some(seq), link);
    text
}

#[must_use]
pub fn step(subject: &Subject<'_>, open: Millis, detail: &str, started_at: Timestamp, seq: i64, link: Option<&str>) -> Text {
    let mut text = Text::default();
    heading(&mut text, subject.priority, &format!("UNACKNOWLEDGED FOR {}", duration(open)), subject);
    if !detail.is_empty() {
        text.line().plain(detail);
    }
    text.line().plain("Active since");
    footer(&mut text, started_at, Some(seq), link);
    text
}

#[must_use]
pub fn follow_up(subject: &Subject<'_>, kind: FollowUp<'_>, at: Timestamp, seq: i64) -> Text {
    let mut text = Text::default();
    let what = match kind {
        FollowUp::Acknowledged(Some(actor)) => format!("ACKNOWLEDGED by {}", shorten(&actor.identity, MAX_NAME_CHARS)),
        FollowUp::Acknowledged(None) => "ACKNOWLEDGED".to_string(),
        FollowUp::ReturnedToNormal => "RETURNED TO NORMAL".to_string(),
    };
    heading(&mut text, subject.priority, &what, subject);
    footer(&mut text, at, Some(seq), None);
    text
}

#[must_use]
pub fn events_lost(edge: &EdgeId, areas: &[AreaName], from: Timestamp, to: Timestamp, seq: i64, link: Option<&str>) -> Text {
    let areas: Vec<&str> = areas.iter().map(AreaName::as_str).collect();
    let mut text = Text::default();
    text.bold("P1 ALARM EVENTS LOST").line();
    text.plain(&format!(
        "Edge {} lost alarm events for {} between {} and {}. Alarm states there may be wrong until their next event.",
        shorten(edge.as_str(), MAX_NAME_CHARS),
        shorten(&areas.join(", "), MAX_MESSAGE_CHARS),
        utc(from),
        utc(to)
    ));
    footer(&mut text, to, Some(seq), link);
    text
}

#[must_use]
pub fn flood(area: &AreaName, started: bool, at: Timestamp, seq: i64, link: Option<&str>) -> Text {
    let mut text = Text::default();
    let area = shorten(area.as_str(), MAX_NAME_CHARS);
    if started {
        text.bold("P1 ALARM FLOOD")
            .line()
            .plain(&format!("Area {area} is in an alarm flood. Waiting notifications are combined; none is dropped."));
    } else {
        text.bold("ALARM FLOOD ENDED").line().plain(&format!("Area {area} is no longer in an alarm flood."));
    }
    footer(&mut text, at, Some(seq), link);
    text
}

#[must_use]
pub fn alive(now: Timestamp, next_by: Timestamp) -> Text {
    let mut text = Text::default();
    text.bold("IRON is running").line();
    text.plain(&format!("Notifications reach you. The next check-in is due by {}; if it does not come, check IRON.", utc(next_by)));
    footer(&mut text, now, None, None);
    text
}

#[must_use]
pub fn restored(taken: Timestamp, waiting: u64) -> Text {
    let mut text = Text::default();
    let (noun, verb) = if waiting == 1 { ("notification", "was") } else { ("notifications", "were") };
    text.bold("IRON was restored from a backup").line();
    text.plain(&format!(
        "The backup is from {}. {waiting} {noun} to you {verb} still waiting then and will not be sent. Look at the alarm list.",
        utc(taken)
    ));
    text
}

#[must_use]
pub fn dropped_notice(count: u64) -> Text {
    let mut text = Text::default();
    let (noun, verb) = if count == 1 { ("notification", "was") } else { ("notifications", "were") };
    text.bold(&format!("{count} earlier {noun} to you {verb} dropped: the notification queue was full."));
    text
}
