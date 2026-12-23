use iron_config::model::{historian_full_tag, HISTORIAN_FULL_ALARM};
use iron_domain::history::Lost;
use iron_domain::path::AreaName;
use iron_domain::publish::{PublishFilter, DEFAULT_PUBLISH_HEARTBEAT};
use iron_domain::report::quoted;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, Ownership, SampleMessage};
use iron_domain::{Quality, Value};

use crate::intake::{Store, StoreError};

pub(crate) struct WatchedStore {
    store: Box<dyn Store>,
    open: Vec<GapMarker>,
    newest_refused: Timestamp,
    refused_this_run: usize,
    refusing: bool,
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
    pub(crate) fn new(store: Box<dyn Store>) -> Result<WatchedStore, StoreError> {
        let open = store.open_gaps()?;
        Ok(WatchedStore { store, open, newest_refused: Timestamp::MIN, refused_this_run: 0, refusing: false })
    }

    pub(crate) fn full(&self) -> bool {
        self.refusing || !self.open.is_empty()
    }

    pub(crate) fn write(&mut self, messages: &[DataMessage], owners: &[Ownership], now: Timestamp) -> Result<(), String> {
        let closed = self.closed_gaps(now);
        let written = match (closed.is_empty(), messages.is_empty()) {
            (true, true) => return Ok(()),
            (true, false) => self.store.write(messages),
            (false, _) => self.store.write(&[closed, messages.to_vec()].concat()),
        };
        match written {
            Ok(()) => {
                self.stored();
                Ok(())
            }
            Err(StoreError::Full(why)) => self.refused(messages, owners, now, &why),
            Err(StoreError::Failed(e)) => Err(e),
        }
    }

    fn closed_gaps(&self, now: Timestamp) -> Vec<DataMessage> {
        let to = now.saturating_sub(Millis::ONE).max(self.newest_refused);
        self.open.iter().map(|gap| DataMessage::Gap(GapMarker { to: to.max(gap.from), ..gap.clone() })).collect()
    }

    fn refused(&mut self, messages: &[DataMessage], owners: &[Ownership], now: Timestamp, why: &str) -> Result<(), String> {
        if !self.refusing {
            log::error!("historian stopped storing history; alarms and notifications go on reason={}", quoted(why));
            self.refusing = true;
        }
        let (oldest, newest) = messages.iter().map(times).reduce(|(a, b), (c, d)| (a.min(c), b.max(d))).unwrap_or((now, now));
        self.newest_refused = self.newest_refused.max(newest);
        self.refused_this_run += messages.len();
        self.keep_open_from(oldest.min(now), owners)
    }

    fn keep_open_from(&mut self, from: Timestamp, owners: &[Ownership]) -> Result<(), String> {
        let same = |a: &GapMarker, b: &GapMarker| a.edge == b.edge && a.areas == b.areas;
        let opened: Vec<GapMarker> = owners
            .iter()
            .map(|owner| open_gap(owner, from))
            .filter(|gap| !self.open.iter().any(|open| same(open, gap) && open.from <= from))
            .collect();
        if opened.is_empty() {
            return Ok(());
        }
        self.store.store_open_gaps(&opened).map_err(|e| format!("the start of a gap in the history could not be stored: {e}"))?;
        self.open.retain(|open| !opened.iter().any(|gap| same(open, gap)));
        self.open.extend(opened);
        Ok(())
    }

    fn stored(&mut self) {
        if self.full() {
            log::info!("historian stores history again; a gap marks what was not stored not_stored_this_run={}", self.refused_this_run);
        }
        self.open.clear();
        self.newest_refused = Timestamp::MIN;
        self.refused_this_run = 0;
        self.refusing = false;
    }
}

fn open_gap(owner: &Ownership, from: Timestamp) -> GapMarker {
    let mut areas: Vec<AreaName> = owner.areas.iter().cloned().chain([AreaName::system()]).collect();
    areas.sort();
    areas.dedup();
    GapMarker { edge: owner.edge.clone(), areas, from, to: Lost::STILL_OPEN, alarm_events_lost: false }
}
