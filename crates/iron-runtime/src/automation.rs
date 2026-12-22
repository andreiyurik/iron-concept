use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Arc;
use std::time::Duration;

use iron_command::{Commander, Entry, FeedbackSource, SubmitRequest, Submitted};
use iron_domain::report::quoted;
use iron_domain::rule::{Now, RuleDef, RulePath, RuleState, Trigger};
use iron_domain::schedule::{LocalTime, TimeOfDay};
use iron_domain::time::Timestamp;
use iron_domain::transport::AlarmTransition;
use iron_domain::Value;
use iron_transport::Clock;
use jiff::tz::TimeZone;

use crate::rule_alarms::{RuleAlarms, Verdict};

pub const EVALUATE_EVERY: Duration = Duration::from_millis(250);

struct Rule {
    path: RulePath,
    def: RuleDef,
    state: RuleState,
    in_flight: Option<String>,
    in_manual: bool,
}

struct RequestIds {
    run: u64,
    sent: u64,
}

impl RequestIds {
    fn new() -> RequestIds {
        RequestIds { run: RandomState::new().hash_one(0u8), sent: 0 }
    }

    fn next(&mut self, now: Timestamp) -> String {
        self.sent += 1;
        format!("rule-{}-{:016x}-{}", now.epoch_ms(), self.run, self.sent)
    }
}

pub struct Automation {
    rules: Vec<Rule>,
    commander: Commander,
    current: FeedbackSource,
    clock: Arc<dyn Clock>,
    zone: Option<TimeZone>,
    request_ids: RequestIds,
    alarms: RuleAlarms,
}

#[must_use]
pub fn local_time(zone: &TimeZone, at: Timestamp) -> Option<LocalTime> {
    let civil = zone.to_datetime(jiff::Timestamp::from_millisecond(at.epoch_ms()).ok()?);
    let seconds = [(civil.hour(), 3600), (civil.minute(), 60), (civil.second(), 1)]
        .into_iter()
        .try_fold(0u32, |sum, (part, unit)| Some(sum + u32::try_from(part).ok()? * unit))?;
    let (month, day) = (u32::try_from(civil.month()).ok()?, u32::try_from(civil.day()).ok()?);
    Some(LocalTime::new(i64::from(civil.year()), month, day, TimeOfDay::of_seconds(seconds)?))
}

#[must_use]
pub fn site_local_time(clock: &dyn Clock, zone: Option<&TimeZone>, at: Timestamp) -> Option<LocalTime> {
    if clock.trusted() == Some(false) {
        return None;
    }
    local_time(zone?, at)
}

pub fn site_zone() -> Option<TimeZone> {
    match TimeZone::try_system() {
        Ok(zone) => {
            log::info!("schedules run in the box's time zone zone={}", quoted(zone.iana_name().unwrap_or("unnamed")));
            Some(zone)
        }
        Err(e) => {
            log::error!(
                "the box's time zone cannot be determined; schedules send nothing until it is set and the server restarts error={}",
                quoted(&e.to_string())
            );
            None
        }
    }
}

impl Automation {
    #[must_use]
    pub fn new(
        commander: Commander,
        current: FeedbackSource,
        clock: Arc<dyn Clock>,
        zone_of_site: fn() -> Option<TimeZone>,
        alarms: RuleAlarms,
    ) -> Automation {
        let rules: Vec<Rule> = commander
            .rules()
            .into_iter()
            .map(|(path, named)| Rule { path, def: named.def.clone(), state: RuleState::default(), in_flight: None, in_manual: false })
            .collect();
        let scheduled = rules.iter().any(|rule| !matches!(rule.def.trigger, Trigger::Condition { .. }));
        let zone = if scheduled { zone_of_site() } else { None };
        Automation { rules, commander, current, clock, zone, request_ids: RequestIds::new(), alarms }
    }

    pub async fn run(mut self) {
        if self.rules.is_empty() {
            return std::future::pending().await;
        }
        self.catch_up().await;
        let mut every = tokio::time::interval(EVALUATE_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.evaluate().await;
        }
    }

    async fn catch_up(&self) {
        for rule in self.rules.iter().filter(|rule| self.commander.held_by(&rule.path).is_none()) {
            match self.commander.latest_since_manual(rule.path.clone()).await {
                Ok(latest) => {
                    if let Some(verdict) = latest.as_ref().and_then(Verdict::on) {
                        self.alarms.catch_up(&rule.path, verdict).await;
                    }
                }
                Err(e) => log::error!("rule's last command could not be read rule={} error={}", rule.path, quoted(&e)),
            }
        }
    }

    async fn follow_manual(&mut self) {
        for rule in &mut self.rules {
            let held = self.commander.held_by(&rule.path).is_some();
            let entered = held && !rule.in_manual;
            rule.in_manual = held;
            if entered {
                rule.in_flight = None;
                let taken_over = Verdict { transition: AlarmTransition::Rtn, ts: self.clock.now() };
                self.alarms.report(&rule.path, taken_over).await;
            }
        }
    }

    async fn follow_results(&mut self) {
        for rule in &mut self.rules {
            let Some(id) = &rule.in_flight else { continue };
            if let Some(verdict) = self.commander.entry(id).await.ok().flatten().as_ref().and_then(Verdict::on) {
                rule.in_flight = None;
                self.alarms.report(&rule.path, verdict).await;
            }
        }
    }

    pub async fn evaluate(&mut self) {
        self.follow_manual().await;
        self.follow_results().await;
        let at = self.clock.now();
        let now = Now { at, local: site_local_time(self.clock.as_ref(), self.zone.as_ref(), at) };
        let current = self.current.clone();
        let mut due = Vec::new();
        for (i, rule) in self.rules.iter_mut().enumerate() {
            due.extend(rule.state.step(&rule.def, now, &|tag| current(tag)).into_iter().map(|value| (i, value)));
        }
        for (i, value) in due {
            let rule = self.rules[i].path.clone();
            self.rules[i].in_flight = self.send(&rule, value).await;
        }
    }

    async fn send(&mut self, rule: &RulePath, value: Value) -> Option<String> {
        if let Some(scope) = self.commander.held_by(rule) {
            log::info!("rule changed state while in manual; nothing sent rule={rule} manual={}", quoted(&scope));
            return None;
        }
        let request = SubmitRequest {
            command: rule.command.to_string(),
            value,
            request_id: self.request_ids.next(self.clock.now()),
            confirmed: false,
        };
        match self.commander.submit(request, rule.actor()).await {
            Ok(Submitted::Issued(entry)) => {
                log::info!("rule sent its command rule={rule} id={}", entry.id);
                Some(entry.id)
            }
            Ok(Submitted::Refused { entry, .. } | Submitted::Unknown(entry) | Submitted::Duplicate(entry)) => {
                log::warn!("rule's command was not issued rule={rule} id={} reason={}", entry.id, reason(&entry));
                Some(entry.id)
            }
            Err(e) => {
                log::error!("rule's command could not be submitted rule={rule} error={e:?}");
                self.alarms.report(rule, Verdict { transition: AlarmTransition::Active, ts: self.clock.now() }).await;
                None
            }
        }
    }
}

fn reason(entry: &Entry) -> &str {
    entry.final_event().and_then(|done| done.reason.as_deref()).unwrap_or("duplicate")
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_command::request::MAX_REQUEST_ID;
    use iron_transport::CheckedClock;

    #[test]
    fn req_cmd_020_a_restart_under_a_repeating_clock_never_reuses_a_request_id() {
        let now = Timestamp::from_epoch_ms(1_000);
        let (first_run, second_run) = (RequestIds::new().next(now), RequestIds::new().next(now));
        assert_ne!(first_run, second_run);
        assert!(first_run.len() <= MAX_REQUEST_ID, "{first_run}");
    }

    fn central_europe() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn utc(text: &str) -> Timestamp {
        Timestamp::from_epoch_ms(text.parse::<jiff::Timestamp>().unwrap().as_millisecond())
    }

    fn local(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Option<LocalTime> {
        Some(LocalTime::new(year, month, day, TimeOfDay::of_seconds(hour * 3600 + minute * 60 + second).unwrap()))
    }

    #[test]
    fn req_cmd_026_the_local_time_follows_the_zone_through_a_dst_gap_and_a_repeated_hour() {
        let zone = central_europe();
        let at = |text: &str| local_time(&zone, utc(text));
        assert_eq!(at("2026-03-29T00:59:59Z"), local(2026, 3, 29, 1, 59, 59));
        assert_eq!(at("2026-03-29T01:00:00Z"), local(2026, 3, 29, 3, 0, 0), "02:00 to 03:00 local is skipped");
        assert_eq!(at("2026-10-25T00:59:59Z"), local(2026, 10, 25, 2, 59, 59));
        assert_eq!(at("2026-10-25T01:00:00Z"), local(2026, 10, 25, 2, 0, 0), "02:00 to 03:00 local comes twice");
        assert_eq!(at("2026-12-11T23:30:00Z"), local(2026, 12, 12, 0, 30, 0));
    }

    #[test]
    fn req_cmd_025_026_an_untrusted_clock_or_an_unknown_zone_gives_schedules_no_local_time() {
        let (clock, zone, at) = (CheckedClock::default(), central_europe(), utc("2026-12-11T05:00:00Z"));
        let read = |zone: Option<&TimeZone>| site_local_time(&clock, zone, at);
        assert_eq!(read(Some(&zone)), local(2026, 12, 11, 6, 0, 0), "a clock whose trust cannot be checked is not held");
        clock.trust.set(Some(false));
        assert_eq!(read(Some(&zone)), None, "an untrusted clock fires no schedule");
        clock.trust.set(Some(true));
        assert_eq!(read(Some(&zone)), local(2026, 12, 11, 6, 0, 0));
        assert_eq!(read(None), None, "no time zone, no schedule");
    }
}
