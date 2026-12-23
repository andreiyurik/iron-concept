use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use iron_config::model::{Notifications, Project, DELIVERY_ALARM};
use iron_config::system_alarms::system_alarms;
use iron_domain::alarm::{AlarmKey, Condition};
use iron_domain::alarm_state::{Change, Lifecycle};
use iron_domain::path::{Leaf, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::{TagValue, Value};
use iron_server::journal::{AlarmJournal, AlarmView, Entry, JournalError, Record};
use iron_server::{Notifier, TagState};
use std::time::Duration;

use crate::channel::{Channel, Outcome, Ping};
use crate::message::{self, FollowUp, Subject};
use crate::store::{Episode, Lane, Store, StoreError, LAST_ALIVE, LAST_SEQ};
use crate::telegram::MAX_RETRY_AFTER;
use crate::text::{Text, MAX_UNITS, SEPARATOR};

pub const BACKOFF_FIRST: Millis = Millis::from_secs(1);
pub const BACKOFF_MAX: Millis = Millis::from_mins(5);
pub const SYSTEM_PRIORITY: u8 = iron_config::model::SYSTEM_ALARM_PRIORITY;
pub const ALIVE_PRIORITY: u8 = 4;
pub const TAG_PREFIX: &str = iron_config::model::NOTIFY_TAG_PREFIX;
const NOTIFY_OWNER: Leaf = Leaf::new("server.notify");
const PING: Leaf = Leaf::new("ping");
const FAILING: Leaf = Leaf::new("failing");
const QUEUED: Leaf = Leaf::new("queued");
const DROPPED: Leaf = Leaf::new("dropped");
const UNDELIVERABLE: Leaf = Leaf::new("undeliverable");

#[must_use]
pub fn backoff(failures: u32) -> Millis {
    match failures {
        0 => Millis::ZERO,
        n => BACKOFF_FIRST.saturating_mul(1_i64 << (n - 1).min(30)).min(BACKOFF_MAX),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub queue_limit: usize,
    pub inbox_limit: usize,
    pub failing_alarm_after: Millis,
    pub max_combined: usize,
    pub busy_timeout: Duration,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            queue_limit: 1000,
            inbox_limit: 10_000,
            failing_alarm_after: Millis::from_mins(10),
            max_combined: 50,
            busy_timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Health {
    pub failing: bool,
    pub failing_since: Option<Timestamp>,
    pub last_error: Option<String>,
    pub queued: u64,
    pub dropped: u64,
    pub undeliverable: u64,
    pub delivered: u64,
    pub delivery_alarm: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Delivered { channel: String, messages: usize },
    Failed { channel: String, error: String, retry_in: Millis },
    Undeliverable { channel: String, messages: usize, error: String },
    Dropped { channel: String, priority: u8 },
    DeliveryAlarm { channel: String, raised: bool },
    Ping { ok: bool, error: Option<String> },
    Unrouted { tag: TagPath, alarm: String },
    Behind,
}

impl Event {
    #[must_use]
    pub fn is_error(&self) -> bool {
        matches!(
            self,
            Event::Undeliverable { .. }
                | Event::Dropped { .. }
                | Event::DeliveryAlarm { raised: true, .. }
                | Event::Ping { ok: false, .. }
                | Event::Behind
        )
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Delivered { channel, messages } => write!(f, "{channel}: delivered {messages} queued notification(s)"),
            Event::Failed { channel, error, retry_in } => {
                write!(f, "{channel}: delivery failed ({error}); retrying in {} ms", retry_in.as_ms())
            }
            Event::Undeliverable { channel, messages, error } => {
                write!(f, "{channel}: {messages} notification(s) cannot be delivered and were removed ({error})")
            }
            Event::Dropped { channel, priority } => {
                write!(f, "{channel}: the queue is full; a priority-{priority} notification was dropped")
            }
            Event::DeliveryAlarm { channel, raised: true } => {
                write!(f, "{channel}: delivery has been failing too long; delivery alarm raised")
            }
            Event::DeliveryAlarm { channel, raised: false } => write!(f, "{channel}: delivery works again; delivery alarm cleared"),
            Event::Ping { ok: true, .. } => f.write_str("dead-man's-switch ping succeeded"),
            Event::Ping { ok: false, error } => write!(f, "dead-man's-switch ping failed ({})", error.as_deref().unwrap_or("unknown")),
            Event::Unrouted { tag, alarm } => write!(f, "an entry for {tag} {alarm} names no configured alarm and was not routed"),
            Event::Behind => f.write_str("the notification inbox is full; entries will be caught up from the alarm journal"),
        }
    }
}

enum Action {
    Queue { names: Vec<String>, priority: u8, text: Text },
    Put(AlarmKey, Episode),
    Close(AlarmKey),
    Mark(&'static str, i64),
}

#[derive(Debug, Clone)]
struct Told {
    entry: Entry,
    value: Option<TagState>,
}

#[derive(Debug, Default)]
struct Inbox {
    told: Vec<Told>,
    limit: usize,
    behind: bool,
}

type SharedInbox = Arc<Mutex<Inbox>>;

fn locked(inbox: &SharedInbox) -> std::sync::MutexGuard<'_, Inbox> {
    inbox.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub struct Hook {
    inbox: SharedInbox,
}

impl Notifier for Hook {
    fn notify(&mut self, entry: &Entry, _alarm: Option<&AlarmView>, value: Option<&TagState>) {
        let mut inbox = locked(&self.inbox);
        if inbox.behind || inbox.told.len() >= inbox.limit {
            inbox.behind = true;
            return;
        }
        inbox.told.push(Told { entry: entry.clone(), value: value.copied() });
    }
}

#[derive(Debug, Clone)]
struct Facts {
    priority: u8,
    message: String,
    limit: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct LaneState {
    not_before: Timestamp,
    failures: u32,
    failing: bool,
    singly_through: Option<i64>,
}

pub struct Dispatch {
    inbox: SharedInbox,
    behind_reported: bool,
    store: Store,
    config: Notifications,
    facts: BTreeMap<AlarmKey, Facts>,
    channels: BTreeMap<String, Box<dyn Channel>>,
    ping: Option<Box<dyn Ping>>,
    settings: Settings,
    lanes: BTreeMap<Lane, LaneState>,
    health: BTreeMap<String, Health>,
    episodes: BTreeMap<AlarmKey, Episode>,
    ping_due: Option<Timestamp>,
    ping_failing: bool,
    events: Vec<Event>,
    last_seq: i64,
    last_alive: Option<Timestamp>,
}

impl Default for LaneState {
    fn default() -> LaneState {
        LaneState { not_before: Timestamp::EPOCH, failures: 0, failing: false, singly_through: None }
    }
}

fn channel_tag(channel: &str, leaf: Leaf) -> Option<TagPath> {
    Some(TagPath::reserved(NOTIFY_OWNER).child(channel).ok()?.leaf(leaf))
}

fn facts(project: &Project) -> BTreeMap<AlarmKey, Facts> {
    let mut out: BTreeMap<AlarmKey, Facts> = system_alarms(project)
        .into_iter()
        .map(|(key, info)| (key, Facts { priority: info.priority, message: info.message, limit: None }))
        .collect();
    for (path, tag) in &project.tags {
        for (name, info) in &tag.alarm_info {
            let limit = tag.alarms.iter().find(|a| a.name == *name).and_then(|a| match a.def.condition {
                Condition::High(l) | Condition::Low(l) => Some(l),
                Condition::State(_) => None,
            });
            out.insert(
                AlarmKey { tag: path.clone(), alarm: name.clone() },
                Facts { priority: info.priority, message: info.message.clone(), limit },
            );
        }
    }
    out
}

impl Dispatch {
    pub fn open(
        path: &Path,
        project: &Project,
        channels: Vec<Box<dyn Channel>>,
        ping: Option<Box<dyn Ping>>,
        settings: Settings,
    ) -> Result<Dispatch, StoreError> {
        let config = project.notifications.clone().unwrap_or_default();
        let mut used: BTreeSet<String> = config.recipients.values().map(|r| r.channel.clone()).collect();
        let channels: BTreeMap<String, Box<dyn Channel>> = channels.into_iter().map(|c| (c.name().to_string(), c)).collect();
        used.extend(channels.keys().cloned());
        let mut dispatch = Dispatch {
            inbox: Arc::new(Mutex::new(Inbox { told: Vec::new(), limit: settings.inbox_limit.max(1), behind: false })),
            behind_reported: false,
            store: Store::open(path, settings.busy_timeout)?,
            config,
            facts: facts(project),
            channels,
            ping,
            settings,
            lanes: BTreeMap::new(),
            health: used.into_iter().map(|c| (c, Health::default())).collect(),
            episodes: BTreeMap::new(),
            ping_due: None,
            ping_failing: false,
            events: Vec::new(),
            last_seq: 0,
            last_alive: None,
        };
        dispatch.reload()?;
        Ok(dispatch)
    }

    fn reload(&mut self) -> Result<(), StoreError> {
        self.episodes = self.store.episodes()?.into_iter().collect();
        self.last_seq = self.store.mark(LAST_SEQ)?.unwrap_or_default();
        self.last_alive = self.store.mark(LAST_ALIVE)?.map(Timestamp::from_epoch_ms);
        Ok(())
    }

    #[must_use]
    pub fn hook(&self) -> Hook {
        Hook { inbox: self.inbox.clone() }
    }

    #[must_use]
    pub fn last_routed(&self) -> i64 {
        self.last_seq
    }

    #[must_use]
    pub fn behind(&self) -> bool {
        locked(&self.inbox).behind
    }

    pub fn begin_with_what_is_active(&mut self, journal: &AlarmJournal, now: Timestamp) -> Result<(), JournalError> {
        let failed = |e: StoreError| JournalError::Database(e.to_string());
        if self.store.mark(LAST_SEQ).map_err(failed)?.is_some() {
            return Ok(());
        }
        let last = journal.last_entry()?;
        let mut plan = Vec::new();
        for entry in journal.entries_of_active_alarms()? {
            self.route_one(&mut plan, &Told { entry, value: None });
        }
        plan.push(Action::Mark(LAST_SEQ, last));
        self.apply(plan, now).map_err(failed)?;
        self.last_seq = last;
        Ok(())
    }

    pub fn catch_up(&mut self, journal: &AlarmJournal) -> Result<usize, JournalError> {
        let mut inbox = locked(&self.inbox);
        let mut after = inbox.told.last().map_or(self.last_seq, |t| t.entry.seq.max(self.last_seq));
        let mut count = 0;
        loop {
            let page = journal.entries(after, 500)?;
            let Some(last) = page.last() else { break };
            after = last.seq;
            count += page.len();
            inbox.told.extend(page.into_iter().map(|entry| Told { entry, value: None }));
        }
        inbox.behind = false;
        self.behind_reported = false;
        Ok(count)
    }

    #[must_use]
    pub fn health(&self, channel: &str) -> Option<&Health> {
        self.health.get(channel)
    }

    #[must_use]
    pub fn ping_failing(&self) -> bool {
        self.ping_failing
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    #[must_use]
    pub fn system_tags(&self) -> Vec<TagValue> {
        let mut tags = Vec::new();
        for (channel, h) in &self.health {
            let count = |n: u64| Value::Number(n.min(u64::from(u32::MAX)) as f64);
            let values = [
                (FAILING, Value::Bool(h.failing)),
                (QUEUED, count(h.queued)),
                (DROPPED, count(h.dropped)),
                (UNDELIVERABLE, count(h.undeliverable)),
            ];
            for (leaf, value) in values {
                tags.extend(channel_tag(channel, leaf).map(|tag| TagValue { tag, value }));
            }
        }
        let ping = TagPath::reserved(NOTIFY_OWNER).leaf(PING).leaf(FAILING);
        tags.push(TagValue { tag: ping, value: Value::Bool(self.ping_failing) });
        tags
    }

    #[must_use]
    pub fn next_wake(&self, now: Timestamp) -> Option<Timestamp> {
        let mut due: Vec<Timestamp> = Vec::new();
        if !locked(&self.inbox).told.is_empty() {
            due.push(now);
        }
        for lane in self.store.lanes().unwrap_or_default() {
            due.push(self.lanes.get(&lane).map_or(now, |s| s.not_before));
        }
        for episode in self.episodes.values().filter(|e| !e.suspended) {
            let steps = self.config.policies.get(&episode.priority).map(Vec::as_slice).unwrap_or_default();
            if let Some(step) = steps.get(episode.steps_taken) {
                due.push(episode.started_at.saturating_add(step.after));
            }
        }
        if !self.config.liveness.notify.is_empty() {
            due.push(self.last_alive.map_or(now, |t| t.saturating_add(self.config.liveness.every)));
        }
        if self.ping.is_some() {
            due.push(self.ping_due.unwrap_or(now));
        }
        due.into_iter().min()
    }

    pub fn pump(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let result = self.pump_inner(now);
        if result.is_err() {
            let _ = self.reload();
        }
        result
    }

    fn pump_inner(&mut self, now: Timestamp) -> Result<(), StoreError> {
        self.route(now)?;
        self.escalate(now)?;
        self.alive(now)?;
        self.deliver(now)?;
        self.refresh(now)?;
        self.send_ping(now);
        Ok(())
    }

    fn apply(&mut self, plan: Vec<Action>, now: Timestamp) -> Result<(), StoreError> {
        if plan.is_empty() {
            return Ok(());
        }
        let limit = self.settings.queue_limit;
        let recipients = &self.config.recipients;
        let batch = self.store.begin()?;
        let mut drops = Vec::new();
        for action in plan {
            match action {
                Action::Queue { names, priority, text } => {
                    let mut seen = BTreeSet::new();
                    for recipient in names.iter().filter_map(|name| recipients.get(name)) {
                        let lane = Lane { channel: recipient.channel.clone(), address: recipient.address.clone() };
                        if seen.insert(lane.clone()) {
                            drops.extend(batch.queue(&lane, priority, &text, now, limit)?);
                        }
                    }
                }
                Action::Put(key, episode) => batch.put_episode(&key, &episode)?,
                Action::Close(key) => batch.close_episode(&key)?,
                Action::Mark(name, value) => batch.set_mark(name, value)?,
            }
        }
        batch.commit()?;
        for d in drops {
            self.health.entry(d.lane.channel.clone()).or_default().dropped += 1;
            self.events.push(Event::Dropped { channel: d.lane.channel, priority: d.priority });
        }
        Ok(())
    }

    fn route(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let told = {
            let mut inbox = locked(&self.inbox);
            if inbox.behind && !self.behind_reported {
                self.behind_reported = true;
                self.events.push(Event::Behind);
            }
            std::mem::take(&mut inbox.told)
        };
        let result = self.route_told(&told, now);
        if result.is_err() {
            let mut inbox = locked(&self.inbox);
            let newer = std::mem::replace(&mut inbox.told, told);
            inbox.told.extend(newer);
        }
        result
    }

    fn route_told(&mut self, told: &[Told], now: Timestamp) -> Result<(), StoreError> {
        let mut plan = Vec::new();
        let mut last = self.last_seq;
        for t in told {
            if t.entry.seq <= last {
                continue;
            }
            self.route_one(&mut plan, t);
            last = t.entry.seq;
        }
        if last == self.last_seq {
            return Ok(());
        }
        plan.push(Action::Mark(LAST_SEQ, last));
        self.apply(plan, now)?;
        self.last_seq = last;
        Ok(())
    }

    fn first_steps(&self) -> Vec<String> {
        self.config.policies.values().filter_map(|steps| steps.first()).flat_map(|s| s.notify.iter().cloned()).collect()
    }

    fn route_one(&mut self, plan: &mut Vec<Action>, told: &Told) {
        let entry = &told.entry;
        let link = self.config.link.clone();
        match &entry.record {
            Record::EventsLost { edge, areas, from, to } if entry.annunciate => {
                let text = message::events_lost(edge, areas, *from, *to, entry.seq, link.as_deref());
                plan.push(Action::Queue { names: self.first_steps(), priority: SYSTEM_PRIORITY, text });
            }
            Record::Flood { area, started } if entry.annunciate => {
                let text = message::flood(area, *started, entry.at, entry.seq, link.as_deref());
                plan.push(Action::Queue { names: self.first_steps(), priority: SYSTEM_PRIORITY, text });
            }
            Record::Alarm { tag, alarm, .. } if tag.is_system() && alarm == DELIVERY_ALARM => {}
            Record::Alarm { tag, alarm, change, actor, state, .. } => {
                let key = AlarmKey { tag: tag.clone(), alarm: alarm.clone() };
                let Some(facts) = self.facts.get(&key).cloned() else {
                    self.events.push(Event::Unrouted { tag: tag.clone(), alarm: alarm.clone() });
                    return;
                };
                let subject = Subject { tag, alarm, priority: facts.priority, message: &facts.message, limit: facts.limit };
                let detail = message::detail(&subject, told.value.as_ref());
                let at = match change {
                    Change::Event { ts, .. } => *ts,
                    _ => entry.at,
                };
                if let Some(mut episode) = self.episodes.get(&key).cloned() {
                    let ends =
                        matches!(change, Change::Acknowledged | Change::Shelved { .. } | Change::RemovedFromService | Change::Suppressed);
                    let cleared = matches!(change, Change::Event { .. }) && matches!(state, Lifecycle::UnackRtn | Lifecycle::Normal);
                    if ends {
                        if *change == Change::Acknowledged {
                            let text = message::follow_up(&subject, FollowUp::Acknowledged(actor.as_ref()), at, entry.seq);
                            plan.push(Action::Queue { names: episode.reached.clone(), priority: episode.priority, text });
                        }
                        plan.push(Action::Close(key.clone()));
                        self.episodes.remove(&key);
                    } else if cleared && !episode.suspended {
                        let text = message::follow_up(&subject, FollowUp::ReturnedToNormal, at, entry.seq);
                        plan.push(Action::Queue { names: episode.reached.clone(), priority: episode.priority, text });
                        episode.suspended = true;
                        plan.push(Action::Put(key.clone(), episode.clone()));
                        self.episodes.insert(key, episode);
                    } else if entry.annunciate && *state == Lifecycle::UnackActive {
                        let text = message::alarm(&subject, change, *state, &detail, at, entry.seq, link.as_deref());
                        plan.push(Action::Queue { names: episode.reached.clone(), priority: episode.priority, text });
                        episode.detail = detail;
                        episode.suspended = false;
                        plan.push(Action::Put(key.clone(), episode.clone()));
                        self.episodes.insert(key, episode);
                    }
                    return;
                }
                let Some(steps) = self.config.policies.get(&facts.priority).filter(|_| entry.annunciate) else { return };
                let immediate: Vec<String> =
                    steps.iter().take_while(|s| s.after == Millis::ZERO).flat_map(|s| s.notify.iter().cloned()).collect();
                let taken = steps.iter().take_while(|s| s.after == Millis::ZERO).count();
                let text = message::alarm(&subject, change, *state, &detail, at, entry.seq, link.as_deref());
                plan.push(Action::Queue { names: immediate.clone(), priority: facts.priority, text });
                if *state == Lifecycle::UnackActive {
                    let episode = Episode {
                        priority: facts.priority,
                        started_at: entry.at,
                        opened_seq: entry.seq,
                        steps_taken: taken,
                        reached: dedup(immediate),
                        detail,
                        suspended: false,
                    };
                    plan.push(Action::Put(key.clone(), episode.clone()));
                    self.episodes.insert(key, episode);
                }
            }
            _ => {}
        }
    }

    fn escalate(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let mut plan = Vec::new();
        let keys: Vec<AlarmKey> = self.episodes.keys().cloned().collect();
        for key in keys {
            let Some(mut episode) = self.episodes.get(&key).filter(|e| !e.suspended).cloned() else { continue };
            let Some(facts) = self.facts.get(&key).cloned() else { continue };
            let steps = self.config.policies.get(&episode.priority).cloned().unwrap_or_default();
            let subject =
                Subject { tag: &key.tag, alarm: &key.alarm, priority: facts.priority, message: &facts.message, limit: facts.limit };
            let before = episode.steps_taken;
            while let Some(step) = steps.get(episode.steps_taken).filter(|s| episode.started_at.saturating_add(s.after) <= now) {
                let open = now.saturating_since(episode.started_at);
                let link = self.config.link.as_deref();
                let text = message::step(&subject, open, &episode.detail, episode.started_at, episode.opened_seq, link);
                plan.push(Action::Queue { names: step.notify.clone(), priority: episode.priority, text });
                episode.reached = dedup(episode.reached.iter().chain(&step.notify).cloned().collect());
                episode.steps_taken += 1;
            }
            if episode.steps_taken != before {
                plan.push(Action::Put(key.clone(), episode.clone()));
                self.episodes.insert(key, episode);
            }
        }
        self.apply(plan, now)
    }

    fn alive(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let liveness = &self.config.liveness;
        if liveness.notify.is_empty() || self.last_alive.is_some_and(|t| now < t.saturating_add(liveness.every)) {
            return Ok(());
        }
        let text = message::alive(now, now.saturating_add(liveness.every));
        let plan = vec![
            Action::Queue { names: liveness.notify.clone(), priority: ALIVE_PRIORITY, text },
            Action::Mark(LAST_ALIVE, now.epoch_ms()),
        ];
        self.apply(plan, now)?;
        self.last_alive = Some(now);
        Ok(())
    }

    fn deliver(&mut self, now: Timestamp) -> Result<(), StoreError> {
        for lane in self.store.lanes()? {
            let mut state = self.lanes.get(&lane).copied().unwrap_or_default();
            if state.not_before > now {
                continue;
            }
            let rows = self.store.head(&lane, self.settings.max_combined.max(1))?;
            if state.singly_through.zip(rows.first()).is_some_and(|(through, first)| first.seq > through) {
                state.singly_through = None;
            }
            let limit = if state.singly_through.is_some() { 1 } else { rows.len() };
            let dropped = self.store.dropped(&lane)?;
            let notice = (dropped > 0 && state.singly_through.is_none()).then(|| message::dropped_notice(dropped));
            let mut parts: Vec<&Text> = notice.iter().collect();
            let mut used = notice.as_ref().map_or(0, |n| n.units);
            let mut taken = Vec::new();
            for row in rows.iter().take(limit) {
                let extra = if parts.is_empty() { row.text.units } else { row.text.units + SEPARATOR.encode_utf16().count() };
                if !taken.is_empty() && used + extra > MAX_UNITS {
                    break;
                }
                used += extra;
                parts.push(&row.text);
                taken.push(row.seq);
            }
            let parts_count = parts.len();
            let combined = Text::joined(&parts);
            let outcome = match self.channels.get_mut(&lane.channel) {
                Some(channel) => channel.send(&lane.address, &combined.html),
                None => Outcome::ChannelDown(format!("no {} channel is available", lane.channel)),
            };
            let interval = self.channels.get(&lane.channel).map_or(BACKOFF_FIRST, |c| c.min_interval(&lane.address));
            let paced = now.saturating_add(interval);
            let health = self.health.entry(lane.channel.clone()).or_default();
            let mut next = state;
            match outcome {
                Outcome::Delivered => {
                    self.store.finish(&lane, &taken, notice.is_some())?;
                    next = LaneState { not_before: paced, failures: 0, failing: false, singly_through: state.singly_through };
                    health.delivered += u64::try_from(taken.len()).unwrap_or_default();
                    self.events.push(Event::Delivered { channel: lane.channel.clone(), messages: taken.len() });
                }
                Outcome::RetryAfter { after, error } => {
                    next.not_before = now.saturating_add(after.clamp(Millis::ZERO, MAX_RETRY_AFTER).max(interval));
                    next.failing = true;
                    health.last_error = Some(error.clone());
                    self.events.push(Event::Failed {
                        channel: lane.channel.clone(),
                        error,
                        retry_in: next.not_before.saturating_since(now),
                    });
                }
                Outcome::Transient(error) | Outcome::ChannelDown(error) => {
                    next.failures = next.failures.saturating_add(1);
                    next.not_before = now.saturating_add(backoff(next.failures));
                    next.failing = true;
                    health.last_error = Some(error.clone());
                    self.events.push(Event::Failed {
                        channel: lane.channel.clone(),
                        error,
                        retry_in: next.not_before.saturating_since(now),
                    });
                }
                Outcome::Rejected(error) if state.singly_through.is_none() && parts_count > 1 => {
                    next = LaneState { not_before: paced, failures: 0, failing: true, singly_through: taken.last().copied() };
                    health.last_error = Some(error.clone());
                    let error = format!("{error}; retrying the {} combined messages one by one", taken.len());
                    self.events.push(Event::Failed { channel: lane.channel.clone(), error, retry_in: interval });
                }
                Outcome::Rejected(error) => {
                    self.store.finish(&lane, &taken, false)?;
                    next = LaneState { not_before: paced, failures: 0, failing: true, singly_through: state.singly_through };
                    health.undeliverable += u64::try_from(taken.len()).unwrap_or_default();
                    health.last_error = Some(error.clone());
                    self.events.push(Event::Undeliverable { channel: lane.channel.clone(), messages: taken.len(), error });
                }
            }
            self.lanes.insert(lane, next);
        }
        Ok(())
    }

    fn refresh(&mut self, now: Timestamp) -> Result<(), StoreError> {
        let used: BTreeSet<&str> = self.config.recipients.values().map(|r| r.channel.as_str()).collect();
        let names: Vec<String> = self.health.keys().cloned().collect();
        for name in names {
            let not_ready = if used.contains(name.as_str()) {
                match self.channels.get(&name) {
                    Some(channel) => channel.ready().err(),
                    None => Some(format!("no {name} channel is available")),
                }
            } else {
                None
            };
            let lane_failing = self.lanes.iter().any(|(lane, s)| lane.channel == name && s.failing);
            let queued = self.store.queued(&name)?;
            let alarm_after = self.settings.failing_alarm_after;
            let health = self.health.entry(name.clone()).or_default();
            health.queued = queued;
            if let Some(error) = &not_ready {
                health.last_error = Some(error.clone());
            }
            let failing = lane_failing || not_ready.is_some();
            match (health.failing, failing) {
                (false, true) => health.failing_since = Some(now),
                (true, false) => health.failing_since = None,
                _ => {}
            }
            health.failing = failing;
            let alarm = health.failing_since.is_some_and(|since| now.saturating_since(since) >= alarm_after);
            if alarm != health.delivery_alarm {
                health.delivery_alarm = alarm;
                self.events.push(Event::DeliveryAlarm { channel: name.clone(), raised: alarm });
            }
        }
        Ok(())
    }

    fn send_ping(&mut self, now: Timestamp) {
        let every = self.config.liveness.ping_every;
        let alarm = self.health.values().any(|h| h.delivery_alarm);
        let Some(ping) = self.ping.as_mut() else { return };
        if self.ping_due.is_some_and(|due| now < due) {
            return;
        }
        self.ping_due = Some(now.saturating_add(every));
        if alarm {
            return;
        }
        match ping.ping() {
            Ok(()) => {
                if self.ping_failing {
                    self.events.push(Event::Ping { ok: true, error: None });
                }
                self.ping_failing = false;
            }
            Err(error) => {
                self.ping_failing = true;
                self.events.push(Event::Ping { ok: false, error: Some(error) });
            }
        }
    }
}

fn dedup(names: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    names.into_iter().filter(|n| seen.insert(n.clone())).collect()
}
