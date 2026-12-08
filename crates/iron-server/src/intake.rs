use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use iron_core::model::Project;
use iron_domain::alarm_state::Action;
use iron_domain::transport::DataMessage;
use iron_historian::Storage;
use iron_transport::{Clock, DataReceiver, Delivery};

use crate::engine::{TagEngine, TagState};
use crate::journal::{ActError, Actor, AlarmJournal, AlarmView, Entry, JournalError, Record};
use crate::subscribe::{Interest, Subscribers, Subscription, Update};

pub trait Store: Send {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), String>;
}

pub struct HistorianStore<S>(pub S);

impl<S: Storage + Send> Store for HistorianStore<S> {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), String> {
        self.0.write(messages).map(|_| ()).map_err(|e| e.to_string())
    }
}

pub trait Notifier: Send {
    fn notify(&mut self, entry: &Entry, alarm: Option<&AlarmView>);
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
    changed: BTreeSet<String>,
    unknown: BTreeSet<String>,
    entries: Vec<Entry>,
}

pub struct Server {
    clock: Arc<dyn Clock>,
    engine: TagEngine,
    journal: AlarmJournal,
    stores: Vec<Box<dyn Store>>,
    notifiers: Vec<Box<dyn Notifier>>,
    subscribers: Subscribers,
    stopped: bool,
}

impl Server {
    #[must_use]
    pub fn new(
        project: &Project,
        ownership: &[(String, Vec<String>)],
        heartbeat_ms: i64,
        journal: AlarmJournal,
        clock: Arc<dyn Clock>,
    ) -> Server {
        Server {
            clock,
            engine: TagEngine::new(project, ownership, heartbeat_ms),
            journal,
            stores: Vec::new(),
            notifiers: Vec::new(),
            subscribers: Subscribers::default(),
            stopped: false,
        }
    }

    pub fn add_store(&mut self, store: Box<dyn Store>) {
        self.stores.push(store);
    }

    pub fn add_notifier(&mut self, notifier: Box<dyn Notifier>) {
        self.notifiers.push(notifier);
    }

    #[must_use]
    pub fn engine(&self) -> &TagEngine {
        &self.engine
    }

    #[must_use]
    pub fn journal(&self) -> &AlarmJournal {
        &self.journal
    }

    #[must_use]
    pub fn current(&self, tag: &str) -> Option<TagState> {
        self.engine.current(tag)
    }

    pub fn subscribe(&mut self, interest: Interest) -> Subscription {
        let mut snapshot: Vec<Update> =
            interest.tags.iter().filter_map(|tag| Some(Update::Tag { tag: tag.clone(), state: self.engine.current(tag)? })).collect();
        if interest.alarms {
            snapshot.extend(self.journal.alarms().into_iter().map(Update::Alarm));
        }
        self.subscribers.subscribe(interest, snapshot)
    }

    pub fn ingest(&mut self, batch: &[Delivery]) -> Result<(), IntakeError> {
        let received: Vec<DataMessage> = batch.iter().map(|d| d.message.clone()).collect();
        let committed = self.commit(&received)?;
        for delivery in batch {
            delivery.ack();
        }
        self.tell(committed);
        Ok(())
    }

    pub fn tick(&mut self) -> Result<(), IntakeError> {
        let committed = self.commit(&[])?;
        self.tell(committed);
        Ok(())
    }

    pub fn act(&mut self, tag: &str, alarm: &str, action: &Action, actor: &Actor) -> Result<(), ActError> {
        let entries = self.journal.act(tag, alarm, action, actor, self.clock.now_ms())?;
        self.tell(Committed { changed: BTreeSet::new(), unknown: BTreeSet::new(), entries });
        Ok(())
    }

    fn commit(&mut self, received: &[DataMessage]) -> Result<Committed, IntakeError> {
        if self.stopped {
            return Err(IntakeError::Stopped);
        }
        let now = self.clock.now_ms();
        let mut applied = self.engine.apply(received, now);
        let ticked = self.engine.tick(now);
        applied.changed.retain(|tag| !ticked.became_unknown.contains(tag));
        applied.became_unknown.extend(ticked.became_unknown);
        let mut messages = received.to_vec();
        messages.extend(applied.produced);
        messages.extend(ticked.produced);
        let touched: BTreeSet<String> = applied.changed.union(&applied.became_unknown).cloned().collect();
        let result = self.write(&messages, &touched, now);
        if result.is_err() {
            self.stopped = true;
        }
        Ok(Committed { changed: applied.changed, unknown: applied.became_unknown, entries: result? })
    }

    fn write(&mut self, messages: &[DataMessage], changed: &BTreeSet<String>, now: i64) -> Result<Vec<Entry>, IntakeError> {
        if !messages.is_empty() {
            for store in &mut self.stores {
                store.write(messages).map_err(IntakeError::Store)?;
            }
        }
        let engine = &self.engine;
        self.journal.apply(messages, changed, &|condition| engine.suppresses(condition), now).map_err(IntakeError::Journal)
    }

    fn tell(&mut self, committed: Committed) {
        for tag in &committed.changed {
            if let Some(state) = self.engine.current(tag) {
                self.subscribers.publish(&Update::Tag { tag: tag.clone(), state });
            }
        }
        for tag in committed.unknown {
            self.subscribers.publish(&Update::Unknown { tag });
        }
        for entry in &committed.entries {
            let alarm = match &entry.record {
                Record::Alarm { tag, alarm, .. } => self.journal.alarm(tag, alarm),
                Record::Flood { area, started } => {
                    self.subscribers.publish(&Update::Flood { area: area.clone(), in_flood: *started });
                    None
                }
                Record::EventsLost { .. } => None,
            };
            if let Some(view) = &alarm {
                self.subscribers.publish(&Update::Alarm(view.clone()));
            }
            for notifier in &mut self.notifiers {
                notifier.notify(entry, alarm.as_ref());
            }
        }
    }
}

pub async fn run(data: &mut DataReceiver, server: &Mutex<Server>, max_batch: usize) -> Result<(), IntakeError> {
    let max_batch = max_batch.max(1);
    while let Some(first) = data.recv().await {
        let mut batch = vec![first];
        while batch.len() < max_batch {
            match data.try_recv() {
                Some(next) => batch.push(next),
                None => break,
            }
        }
        server.lock().unwrap_or_else(PoisonError::into_inner).ingest(&batch)?;
    }
    Ok(())
}
