use iron_config::model::{historian_full_tag, HISTORIAN_FULL_ALARM};
use iron_domain::path::AreaName;
use iron_domain::publish::{PublishFilter, DEFAULT_PUBLISH_HEARTBEAT};
use iron_domain::report::quoted;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, Ownership, SampleMessage};
use iron_domain::{Quality, Value};

use crate::intake::{Store, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Unstored {
    since: Timestamp,
    oldest: Timestamp,
    newest: Timestamp,
    count: usize,
}

pub(crate) struct WatchedStore {
    store: Box<dyn Store>,
    unstored: Option<Unstored>,
}

pub(crate) struct FullSignal {
    filter: PublishFilter,
}

fn times(message: &DataMessage) -> (Timestamp, Timestamp) {
    match message {
        DataMessage::Sample(s) => (s.ts, s.ts),
        DataMessage::Alarm(a) => (a.ts, a.ts),
        DataMessage::Gap(g) => (g.from, g.to),
    }
}

impl FullSignal {
    pub(crate) fn new() -> FullSignal {
        FullSignal { filter: PublishFilter::new(0.0, DEFAULT_PUBLISH_HEARTBEAT, Vec::new()) }
    }

    pub(crate) fn signal(&mut self, now: Timestamp, full: bool, alarm_active: bool) -> Vec<DataMessage> {
        let mut out = Vec::new();
        if let Some(stamp) = self.filter.offer(now, Some(Value::Bool(full)), Quality::Good) {
            out.push(DataMessage::Sample(SampleMessage {
                tag: historian_full_tag(),
                value: Some(Value::Bool(full)),
                quality: Quality::Good,
                ts: stamp.at,
                clock_suspect: stamp.restamped,
            }));
        }
        if alarm_active != full {
            let transition = if full { AlarmTransition::Active } else { AlarmTransition::Rtn };
            out.push(DataMessage::Alarm(AlarmEvent {
                tag: historian_full_tag(),
                alarm: HISTORIAN_FULL_ALARM.to_string(),
                transition,
                ts: now,
            }));
        }
        out
    }
}

impl WatchedStore {
    pub(crate) fn new(store: Box<dyn Store>) -> WatchedStore {
        WatchedStore { store, unstored: None }
    }

    pub(crate) fn full(&self) -> bool {
        self.unstored.is_some()
    }

    pub(crate) fn write(&mut self, messages: &[DataMessage], owners: &[Ownership], now: Timestamp) -> Result<(), String> {
        let gaps = self.gaps(owners, now);
        let written = match (gaps.is_empty(), messages.is_empty()) {
            (true, true) => return Ok(()),
            (true, false) => self.store.write(messages),
            (false, _) => self.store.write(&[gaps, messages.to_vec()].concat()),
        };
        match written {
            Ok(()) => self.stored(),
            Err(StoreError::Full(why)) => self.refused(messages, now, &why),
            Err(StoreError::Failed(e)) => return Err(e),
        }
        Ok(())
    }

    fn gaps(&self, owners: &[Ownership], now: Timestamp) -> Vec<DataMessage> {
        let Some(unstored) = self.unstored else { return Vec::new() };
        let from = unstored.since.min(unstored.oldest);
        let to = now.saturating_sub(Millis::ONE).max(unstored.newest);
        owners
            .iter()
            .map(|owner| {
                let areas = owner.areas.iter().cloned().chain([AreaName::system()]).collect();
                DataMessage::Gap(GapMarker { edge: owner.edge.clone(), areas, from, to, alarm_events_lost: false })
            })
            .collect()
    }

    fn refused(&mut self, messages: &[DataMessage], now: Timestamp, why: &str) {
        let span = messages.iter().map(times).reduce(|(a, b), (c, d)| (a.min(c), b.max(d))).unwrap_or((now, now));
        match &mut self.unstored {
            Some(unstored) => {
                unstored.oldest = unstored.oldest.min(span.0);
                unstored.newest = unstored.newest.max(span.1);
                unstored.count += messages.len();
            }
            None => {
                log::error!("historian stopped storing history; alarms and notifications go on reason={}", quoted(why));
                self.unstored = Some(Unstored { since: now, oldest: span.0, newest: span.1, count: messages.len() });
            }
        }
    }

    fn stored(&mut self) {
        if let Some(unstored) = self.unstored.take() {
            log::info!("historian stores history again; a gap marks what was not stored not_stored={}", unstored.count);
        }
    }
}
