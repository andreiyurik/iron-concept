use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use iron_domain::path::TagPath;
use iron_domain::poll::Outcome;
use iron_domain::report::{quoted, Change, Throttle, Transitions, BURST, QUIET};
use iron_drivers::Event;

use crate::plan::ConnectionPlan;
use crate::store::StoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Unreachable,
    NoAnswer,
}

impl Cause {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Cause::Unreachable => "unreachable",
            Cause::NoAnswer => "no-answer",
        }
    }
}

#[must_use]
pub fn link_state(outcomes: &[(usize, Outcome)]) -> Option<Result<(), Cause>> {
    let answered = outcomes.iter().any(|(_, o)| !matches!(o, Outcome::Timeout | Outcome::Unreachable));
    if answered {
        return Some(Ok(()));
    }
    if outcomes.iter().any(|(_, o)| *o == Outcome::Unreachable) {
        return Some(Err(Cause::Unreachable));
    }
    outcomes.iter().any(|(_, o)| *o == Outcome::Timeout).then_some(Err(Cause::NoAnswer))
}

struct Link {
    target: String,
    cause: Cause,
    transitions: Transitions<bool>,
}

pub struct Report {
    links: BTreeMap<String, Link>,
    repeats: HashMap<String, Throttle<String>>,
    buffer: Transitions<bool>,
    buffer_error: String,
}

fn changes(change: &Change<bool>) -> String {
    if change.changes > 1 {
        format!(" changes={}", change.changes)
    } else {
        String::new()
    }
}

fn suppressed(count: u32) -> String {
    if count > 0 {
        format!(" suppressed={count}")
    } else {
        String::new()
    }
}

impl Report {
    #[must_use]
    pub fn new(connections: &[ConnectionPlan]) -> Report {
        let links = connections
            .iter()
            .map(|c| {
                let link =
                    Link { target: c.connection.endpoint(), cause: Cause::Unreachable, transitions: Transitions::unknown(QUIET, BURST) };
                (c.alias.as_str().to_string(), link)
            })
            .collect();
        Report { links, repeats: HashMap::new(), buffer: Transitions::settled(QUIET, BURST, true), buffer_error: String::new() }
    }

    pub fn reading(&mut self, connection: &str, outcomes: &[(usize, Outcome)], now: Instant) {
        let Some(state) = link_state(outcomes) else { return };
        let Some(link) = self.links.get_mut(connection) else { return };
        if let Err(cause) = state {
            link.cause = cause;
        }
        if let Some(change) = link.transitions.observe(state.is_ok(), now) {
            link_line(connection, link, &change);
        }
    }

    pub fn shutdown(&mut self) {
        for (alias, link) in &mut self.links {
            if let Some(change) = link.transitions.flush() {
                link_line(alias, link, &change);
            }
        }
        if let Some(change) = self.buffer.flush() {
            buffer_line(&change, &self.buffer_error);
        }
    }

    pub fn tick(&mut self, now: Instant) {
        for (alias, link) in &mut self.links {
            if let Some(change) = link.transitions.due(now) {
                link_line(alias, link, &change);
            }
        }
        if let Some(change) = self.buffer.due(now) {
            buffer_line(&change, &self.buffer_error);
        }
    }

    pub fn driver_event(&mut self, event: &Event, tag: Option<&TagPath>, now: Instant) {
        match event {
            Event::Notice { connection, what, detail, payload, repeats } => {
                self.notice(connection, what, (detail, payload.as_deref()), *repeats, now);
            }
            Event::Undecodable { connection, .. } => self.undecodable(connection, tag, now),
            Event::Reading { .. } | Event::Checkpoint(_) => {}
        }
    }

    fn repeats_of(&mut self, connection: &str) -> &mut Throttle<String> {
        self.repeats.entry(connection.to_string()).or_insert_with(|| Throttle::new(QUIET))
    }

    pub fn notice(&mut self, connection: &str, what: &str, (detail, payload): (&str, Option<&str>), repeats: u32, now: Instant) {
        if let Some(admitted) = self.repeats_of(connection).admit_with(&format!("{what} {detail}"), repeats, now) {
            let payload = payload.map(|p| format!(" payload={}", quoted(p))).unwrap_or_default();
            log::warn!("{what} alias={} {detail}{payload}{}", quoted(connection), suppressed(admitted.suppressed));
        }
    }

    pub fn undecodable(&mut self, connection: &str, tag: Option<&TagPath>, now: Instant) {
        let tag = tag.map_or("unknown", TagPath::as_str);
        if let Some(admitted) = self.repeats_of(connection).admit(&format!("undecodable {tag}"), now) {
            log::warn!("value undecodable alias={} tag={}{}", quoted(connection), quoted(tag), suppressed(admitted.suppressed));
        }
    }

    pub fn restarted(&mut self, connection: &str, restarts: u32, now: Instant) {
        if let Some(admitted) = self.repeats_of(connection).admit(&"restart".to_string(), now) {
            log::error!(
                "connection task stopped and was restarted alias={} restarts={restarts}{}",
                quoted(connection),
                suppressed(admitted.suppressed)
            );
        }
    }

    pub fn buffer_written(&mut self, result: &Result<(), StoreError>, now: Instant) {
        if let Err(e) = result {
            self.buffer_error = e.to_string();
        }
        if let Some(change) = self.buffer.observe(result.is_ok(), now) {
            buffer_line(&change, &self.buffer_error);
        }
    }

    pub fn buffer_lost(&self) {
        log::error!("edge buffer store task failed; buffering in memory only until restart");
    }
}

fn link_line(alias: &str, link: &Link, change: &Change<bool>) {
    let (alias, target) = (quoted(alias), quoted(&link.target));
    if change.state {
        log::info!("connection up alias={alias} target={target}{}", changes(change));
    } else {
        log::warn!("connection down alias={alias} target={target} cause={}{}", link.cause.as_str(), changes(change));
    }
}

fn buffer_line(change: &Change<bool>, error: &str) {
    if change.state {
        log::info!("edge buffer store writes again{}", changes(change));
    } else {
        log::warn!("edge buffer store write failed error={}{}", quoted(error), changes(change));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_domain::Value;

    #[test]
    fn req_dep_016_drv_074_the_same_trouble_with_another_payload_is_a_repeat() {
        let (now, mut report) = (Instant::now(), Report::new(&[]));
        for n in 0..300 {
            let detail = "topic=t cause=\"not a number\"".to_string();
            let event =
                Event::Notice { connection: "broker".into(), what: "not understood", detail, payload: Some(n.to_string()), repeats: 1 };
            report.driver_event(&event, None, now);
        }
        assert_eq!(
            report.repeats_of("broker").forget(&"not understood topic=t cause=\"not a number\"".to_string()),
            Some(598),
            "what the driver held back is counted too"
        );
    }

    #[test]
    fn req_dep_016_a_flood_on_one_connection_hides_nothing_of_another() {
        let (now, mut report) = (Instant::now(), Report::new(&[]));
        for n in 0..3000 {
            report.notice("broker", "not understood", (&format!("topic=t{n}"), None), 0, now);
        }
        report.notice("plc", "server certificate not trusted", ("sha256=1", None), 0, now);
        assert_eq!(report.repeats_of("plc").forget(&"server certificate not trusted sha256=1".to_string()), Some(0), "it was written");
    }

    #[test]
    fn req_dep_015_a_device_that_answers_anything_is_up_and_silence_names_its_cause() {
        assert_eq!(link_state(&[(0, Outcome::Value(Value::Bool(true)))]), Some(Ok(())));
        assert_eq!(link_state(&[(0, Outcome::Exception(2)), (1, Outcome::Timeout)]), Some(Ok(())));
        assert_eq!(link_state(&[(0, Outcome::Unreachable)]), Some(Err(Cause::Unreachable)));
        assert_eq!(link_state(&[(0, Outcome::Timeout)]), Some(Err(Cause::NoAnswer)));
        assert_eq!(link_state(&[]), None);
    }
}
