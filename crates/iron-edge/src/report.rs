use std::collections::BTreeMap;
use std::time::Instant;

use iron_domain::path::TagPath;
use iron_domain::poll::Outcome;
use iron_domain::report::{quoted, Change, Throttle, Transitions, BURST, QUIET};
use iron_domain::source::Table;
use iron_drivers::Event;

use crate::plan::ModbusPlan;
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
    let answered = outcomes.iter().any(|(_, o)| matches!(o, Outcome::Value(_) | Outcome::Exception(_) | Outcome::Undecodable));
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
    repeats: Throttle<String>,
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

fn table_name(table: Table) -> &'static str {
    match table {
        Table::Coil => "coil",
        Table::Discrete => "discrete",
        Table::Holding => "holding",
        Table::Input => "input",
    }
}

impl Report {
    #[must_use]
    pub fn new(modbus: &[ModbusPlan]) -> Report {
        let links = modbus
            .iter()
            .map(|m| {
                let link = Link {
                    target: format!("{}:{}", m.host, m.port),
                    cause: Cause::Unreachable,
                    transitions: Transitions::unknown(QUIET, BURST),
                };
                (m.config.alias.as_str().to_string(), link)
            })
            .collect();
        Report { links, repeats: Throttle::new(QUIET), buffer: Transitions::settled(QUIET, BURST, true), buffer_error: String::new() }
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
            Event::Exception { connection, table, start, count, code } => self.exception(connection, *table, *start, *count, *code, now),
            Event::Undecodable { connection, .. } => self.undecodable(connection, tag, now),
            Event::UnitMismatch { connection, requested, answered } => self.unit_mismatch(connection, *requested, *answered),
            _ => {}
        }
    }

    pub fn exception(&mut self, connection: &str, table: Table, start: u16, count: u16, code: u8, now: Instant) {
        let key = format!("exception {connection} {} {start} {count} {code}", table_name(table));
        if let Some(admitted) = self.repeats.admit(&key, now) {
            log::warn!(
                "device exception alias={} table={} start={start} count={count} code={code}{}",
                quoted(connection),
                table_name(table),
                suppressed(admitted.suppressed)
            );
        }
    }

    pub fn undecodable(&mut self, connection: &str, tag: Option<&TagPath>, now: Instant) {
        let tag = tag.map_or("unknown", TagPath::as_str);
        if let Some(admitted) = self.repeats.admit(&format!("undecodable {tag}"), now) {
            log::warn!("value undecodable alias={} tag={}{}", quoted(connection), quoted(tag), suppressed(admitted.suppressed));
        }
    }

    pub fn unit_mismatch(&self, connection: &str, requested: u8, answered: u8) {
        log::warn!("unit id mismatch alias={} requested={requested} answered={answered}", quoted(connection));
    }

    pub fn restarted(&mut self, connection: &str, restarts: u32, now: Instant) {
        if let Some(admitted) = self.repeats.admit(&format!("restart {connection}"), now) {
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
    fn req_dep_015_a_device_that_answers_anything_is_up_and_silence_names_its_cause() {
        assert_eq!(link_state(&[(0, Outcome::Value(Value::Bool(true)))]), Some(Ok(())));
        assert_eq!(link_state(&[(0, Outcome::Exception(2)), (1, Outcome::Timeout)]), Some(Ok(())));
        assert_eq!(link_state(&[(0, Outcome::Unreachable)]), Some(Err(Cause::Unreachable)));
        assert_eq!(link_state(&[(0, Outcome::Timeout)]), Some(Err(Cause::NoAnswer)));
        assert_eq!(link_state(&[]), None);
    }
}
