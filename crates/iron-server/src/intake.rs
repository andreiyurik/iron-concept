use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use iron_config::model::{historian_full_tag, Project, HISTORIAN_FULL_ALARM};
use iron_domain::alarm_state::{Action, SuppressionGate};
use iron_domain::path::TagPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{DataMessage, GapMarker, Ownership};
use iron_domain::Quality;
use iron_historian::{write_retrying, Storage};
use iron_transport::{Clock, DataReceiver, Delivery};

use crate::engine::{TagEngine, TagState};
use crate::history::{FullSignal, WatchedStore};
use crate::journal::{ActError, AlarmJournal, AlarmView, Condition, Entry, JournalError, Record, Suppression};
use crate::subscribe::{Interest, Subscribers, Subscription, Update};
use iron_domain::auth::Actor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Full(String),
    Failed(String),
}

impl From<iron_historian::Error> for StoreError {
    fn from(e: iron_historian::Error) -> StoreError {
        match e {
            iron_historian::Error::Full(_) => StoreError::Full(e.to_string()),
            _ => StoreError::Failed(e.to_string()),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Full(why) | StoreError::Failed(why) => f.write_str(why),
        }
    }
}

pub trait Store: Send {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), StoreError>;
    fn open_gaps(&self) -> Result<Vec<GapMarker>, StoreError>;
    fn store_open_gaps(&mut self, gaps: &[GapMarker]) -> Result<(), StoreError>;
}

pub struct HistorianStore<S>(pub S);

impl<S: Storage + Send> Store for HistorianStore<S> {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), StoreError> {
        write_retrying(&mut self.0, messages).map(|_| ()).map_err(StoreError::from)
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, StoreError> {
        self.0.open_gaps().map_err(StoreError::from)
    }

    fn store_open_gaps(&mut self, gaps: &[GapMarker]) -> Result<(), StoreError> {
        self.write(&gaps.iter().cloned().map(DataMessage::Gap).collect::<Vec<_>>())
    }
}

pub trait Notifier: Send {
    fn notify(&mut self, entry: &Entry, alarm: Option<&AlarmView>, value: Option<&TagState>);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntakeError {
    Store(String),
    Journal(JournalError),
    Stopped,
}

impl fmt::Display for IntakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IntakeError::Store(e) => write!(f, "a durable store failed: {e}; nothing of the batch was acknowledged"),
            IntakeError::Journal(e) => write!(f, "{e}; nothing of the batch was acknowledged"),
            IntakeError::Stopped => f.write_str("the intake stopped after a failed write; restart the server role"),
        }
    }
}

impl std::error::Error for IntakeError {}

struct Committed {
    changed: BTreeSet<TagPath>,
    unknown: BTreeSet<TagPath>,
    entries: Vec<Entry>,
}

struct Observed {
    messages: Vec<DataMessage>,
    changed: BTreeSet<TagPath>,
    unknown: BTreeSet<TagPath>,
    suppression: Vec<Suppression>,
}

struct Suppressing {
    condition: Condition,
    on_delay: Millis,
    holds: bool,
    gate: SuppressionGate,
}

impl Suppressing {
    fn new(condition: Condition, project: &Project) -> Suppressing {
        let alarms = project.tags.get(&condition.alarm.tag).map(|tag| tag.alarms.as_slice()).unwrap_or_default();
        let on_delay = alarms.iter().find(|a| a.name == condition.alarm.alarm).map_or(Millis::ZERO, |a| a.def.on_delay);
        Suppressing { condition, on_delay, holds: false, gate: SuppressionGate::default() }
    }

    fn reads_any(&self, tags: &BTreeSet<TagPath>) -> bool {
        self.condition.suppressed_when.refs().iter().any(|r| tags.contains(*r))
    }

    fn judge(&mut self, engine: &TagEngine, reevaluate: bool, now: Timestamp) -> Option<Suppression> {
        if reevaluate {
            self.holds = engine.suppresses(&self.condition.suppressed_when);
        }
        let alarm = &self.condition.alarm;
        let readable = engine.current(alarm.tag.as_str()).is_some_and(|state| state.value.is_some() && state.quality != Quality::Bad);
        let suppressed = self.gate.judge(now, self.holds, readable, self.on_delay)?;
        Some(Suppression { alarm: alarm.clone(), suppressed })
    }
}

pub struct Server {
    clock: Arc<dyn Clock>,
    owners: Vec<Ownership>,
    full_signal: Mutex<FullSignal>,
    suppressing: Mutex<Vec<Suppressing>>,
    first_batch: AtomicBool,
    commits: Mutex<()>,
    engine: Mutex<TagEngine>,
    journal: Mutex<AlarmJournal>,
    stores: Mutex<Vec<WatchedStore>>,
    notifiers: Mutex<Vec<Box<dyn Notifier>>>,
    subscribers: Mutex<Subscribers>,
    stopped: AtomicBool,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    #[must_use]
    pub fn new(project: &Project, ownership: &[Ownership], heartbeat: Millis, journal: AlarmJournal, clock: Arc<dyn Clock>) -> Server {
        Server {
            clock,
            owners: ownership.to_vec(),
            full_signal: Mutex::new(FullSignal::new()),
            suppressing: Mutex::new(journal.conditions().into_iter().map(|c| Suppressing::new(c, project)).collect()),
            first_batch: AtomicBool::new(true),
            commits: Mutex::new(()),
            engine: Mutex::new(TagEngine::new(project, ownership, heartbeat)),
            journal: Mutex::new(journal),
            stores: Mutex::new(Vec::new()),
            notifiers: Mutex::new(Vec::new()),
            subscribers: Mutex::new(Subscribers::default()),
            stopped: AtomicBool::new(false),
        }
    }

    pub fn add_store(&self, store: Box<dyn Store>) -> Result<(), StoreError> {
        locked(&self.stores).push(WatchedStore::new(store)?);
        Ok(())
    }

    pub fn add_notifier(&self, notifier: Box<dyn Notifier>) {
        locked(&self.notifiers).push(notifier);
    }

    pub fn engine(&self) -> MutexGuard<'_, TagEngine> {
        locked(&self.engine)
    }

    pub fn journal(&self) -> MutexGuard<'_, AlarmJournal> {
        locked(&self.journal)
    }

    #[must_use]
    pub fn current(&self, tag: &str) -> Option<TagState> {
        locked(&self.engine).current(tag)
    }

    pub fn subscribe(&self, interest: Interest) -> Subscription {
        let _turn = locked(&self.commits);
        let mut snapshot: Vec<Update> = {
            let engine = locked(&self.engine);
            interest.tags.iter().filter_map(|tag| Some(Update::Tag { tag: tag.clone(), state: engine.current(tag.as_str())? })).collect()
        };
        if interest.alarms {
            let journal = locked(&self.journal);
            snapshot.extend(journal.alarms().into_iter().map(Update::Alarm));
            snapshot.extend(journal.flooded().into_iter().map(|area| Update::Flood { area, in_flood: true }));
        }
        locked(&self.subscribers).subscribe(interest, snapshot)
    }

    pub fn ingest(&self, batch: &[Delivery]) -> Result<(), IntakeError> {
        let received: Vec<DataMessage> = batch.iter().map(|d| d.message.clone()).collect();
        let _turn = locked(&self.commits);
        let committed = self.commit(&received)?;
        for delivery in batch {
            delivery.ack();
        }
        self.tell(committed);
        Ok(())
    }

    pub fn ingest_own(&self, messages: &[DataMessage]) -> Result<(), IntakeError> {
        let _turn = locked(&self.commits);
        let committed = self.commit(messages)?;
        self.tell(committed);
        Ok(())
    }

    pub fn tick(&self) -> Result<(), IntakeError> {
        let _turn = locked(&self.commits);
        let committed = self.commit(&[])?;
        self.tell(committed);
        Ok(())
    }

    pub fn act(&self, tag: &TagPath, alarm: &str, action: &Action, actor: &Actor) -> Result<(), ActError> {
        let _turn = locked(&self.commits);
        let entries = locked(&self.journal).act(tag, alarm, action, actor, self.clock.now())?;
        self.tell(Committed { changed: BTreeSet::new(), unknown: BTreeSet::new(), entries });
        Ok(())
    }

    fn observe(&self, received: Vec<DataMessage>, now: Timestamp) -> Observed {
        let mut engine = locked(&self.engine);
        let mut applied = engine.apply(&received, now);
        let ticked = engine.tick(now);
        applied.changed.retain(|tag| !ticked.became_unknown.contains(tag));
        applied.became_unknown.extend(ticked.became_unknown);
        let mut messages = received;
        messages.extend(applied.produced);
        messages.extend(ticked.produced);
        let every = self.first_batch.swap(false, Ordering::SeqCst);
        let suppression = locked(&self.suppressing)
            .iter_mut()
            .filter_map(|s| {
                let reevaluate = every || s.reads_any(&applied.changed) || s.reads_any(&applied.became_unknown);
                s.judge(&engine, reevaluate, now)
            })
            .collect();
        Observed { messages, changed: applied.changed, unknown: applied.became_unknown, suppression }
    }

    fn commit(&self, received: &[DataMessage]) -> Result<Committed, IntakeError> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err(IntakeError::Stopped);
        }
        let now = self.clock.now();
        let mut batch = received.to_vec();
        batch.extend(self.history_signal(now));
        let observed = self.observe(batch, now);
        let result = self.write(&observed, now);
        if result.is_err() {
            self.stopped.store(true, Ordering::SeqCst);
        }
        Ok(Committed { changed: observed.changed, unknown: observed.unknown, entries: result? })
    }

    #[must_use]
    pub fn history_full(&self) -> bool {
        locked(&self.stores).iter().any(WatchedStore::full)
    }

    fn history_signal(&self, now: Timestamp) -> Vec<DataMessage> {
        let active = locked(&self.journal).alarm(&historian_full_tag(), HISTORIAN_FULL_ALARM).is_some_and(|view| view.state.active);
        let full = self.history_full();
        locked(&self.full_signal).signal(now, full, active)
    }

    fn write(&self, observed: &Observed, now: Timestamp) -> Result<Vec<Entry>, IntakeError> {
        self.store(&observed.messages, now)?;
        locked(&self.journal).apply(&observed.messages, &observed.suppression, now).map_err(IntakeError::Journal)
    }

    fn store(&self, messages: &[DataMessage], now: Timestamp) -> Result<(), IntakeError> {
        for store in locked(&self.stores).iter_mut() {
            store.write(messages, &self.owners, now).map_err(IntakeError::Store)?;
        }
        Ok(())
    }

    fn tell(&self, committed: Committed) {
        let states: Vec<(TagPath, TagState)> = {
            let engine = locked(&self.engine);
            committed.changed.iter().filter_map(|tag| Some((tag.clone(), engine.current(tag.as_str())?))).collect()
        };
        let views: Vec<Option<AlarmView>> = {
            let journal = locked(&self.journal);
            committed
                .entries
                .iter()
                .map(|entry| match &entry.record {
                    Record::Alarm { tag, alarm, .. } => journal.alarm(tag, alarm),
                    _ => None,
                })
                .collect()
        };
        let values: Vec<Option<TagState>> = {
            let engine = locked(&self.engine);
            committed
                .entries
                .iter()
                .map(|entry| match &entry.record {
                    Record::Alarm { tag, .. } => engine.current(tag.as_str()),
                    _ => None,
                })
                .collect()
        };
        let mut subscribers = locked(&self.subscribers);
        for (tag, state) in states {
            subscribers.publish(&Update::Tag { tag, state });
        }
        for tag in committed.unknown {
            subscribers.publish(&Update::Unknown { tag });
        }
        for (entry, view) in committed.entries.iter().zip(&views) {
            if let Record::Flood { area, started } = &entry.record {
                subscribers.publish(&Update::Flood { area: area.clone(), in_flood: *started });
            }
            if let Some(view) = view {
                subscribers.publish(&Update::Alarm(view.clone()));
            }
        }
        drop(subscribers);
        let mut notifiers = locked(&self.notifiers);
        for ((entry, view), value) in committed.entries.iter().zip(&views).zip(&values) {
            for notifier in notifiers.iter_mut() {
                notifier.notify(entry, view.as_ref(), value.as_ref());
            }
        }
    }
}

pub async fn run(data: &mut DataReceiver, server: Arc<Server>, max_batch: usize) -> Result<(), IntakeError> {
    run_until(data, server, max_batch, std::future::pending()).await
}

pub async fn run_until<F: Future<Output = ()>>(
    data: &mut DataReceiver,
    server: Arc<Server>,
    max_batch: usize,
    stop: F,
) -> Result<(), IntakeError> {
    let max_batch = max_batch.max(1);
    let mut stop = pin!(stop);
    loop {
        let first = tokio::select! {
            biased;
            () = &mut stop => break,
            next = data.recv() => match next {
                Some(first) => first,
                None => return Ok(()),
            },
        };
        ingest_from(data, &server, first, max_batch).await?;
    }
    while let Some(first) = data.try_recv() {
        ingest_from(data, &server, first, max_batch).await?;
    }
    Ok(())
}

async fn ingest_from(data: &mut DataReceiver, server: &Arc<Server>, first: Delivery, max_batch: usize) -> Result<(), IntakeError> {
    let mut batch = vec![first];
    while batch.len() < max_batch {
        match data.try_recv() {
            Some(next) => batch.push(next),
            None => break,
        }
    }
    let server = server.clone();
    tokio::task::spawn_blocking(move || server.ingest(&batch)).await.map_err(|_| IntakeError::Stopped)?
}
