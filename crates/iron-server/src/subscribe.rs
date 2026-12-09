use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use iron_domain::alarm::AlarmKey;
use iron_domain::path::{AreaName, TagPath};
use tokio::sync::Notify;

use crate::engine::TagState;
use crate::journal::AlarmView;

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Tag { tag: TagPath, state: TagState },
    Unknown { tag: TagPath },
    Alarm(AlarmView),
    Flood { area: AreaName, in_flood: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Tag(TagPath),
    Alarm(AlarmKey),
    Flood(AreaName),
}

impl Update {
    fn key(&self) -> Key {
        match self {
            Update::Tag { tag, .. } | Update::Unknown { tag } => Key::Tag(tag.clone()),
            Update::Alarm(view) => Key::Alarm(AlarmKey { tag: view.tag.clone(), alarm: view.alarm.clone() }),
            Update::Flood { area, .. } => Key::Flood(area.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Delivered {
    pub update: Update,
    pub coalesced: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interest {
    pub tags: BTreeSet<TagPath>,
    pub alarms: bool,
}

impl Interest {
    fn wants(&self, update: &Update) -> bool {
        match update {
            Update::Tag { tag, .. } | Update::Unknown { tag } => self.tags.contains(tag),
            Update::Alarm(_) | Update::Flood { .. } => self.alarms,
        }
    }
}

#[derive(Default)]
struct Queue {
    order: VecDeque<Key>,
    pending: HashMap<Key, Delivered>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Notify,
}

impl Shared {
    fn offer(&self, update: Update) {
        let key = update.key();
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        match queue.pending.get_mut(&key) {
            Some(waiting) => {
                waiting.update = update;
                waiting.coalesced += 1;
            }
            None => {
                queue.pending.insert(key.clone(), Delivered { update, coalesced: 0 });
                queue.order.push_back(key);
            }
        }
        drop(queue);
        self.ready.notify_one();
    }
}

pub struct Subscription {
    shared: Arc<Shared>,
}

impl Subscription {
    #[must_use]
    pub fn try_next(&self) -> Option<Delivered> {
        let mut queue = self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let key = queue.order.pop_front()?;
        queue.pending.remove(&key)
    }

    pub async fn next(&self) -> Delivered {
        loop {
            if let Some(d) = self.try_next() {
                return d;
            }
            self.shared.ready.notified().await;
        }
    }

    #[must_use]
    pub fn pending(&self) -> usize {
        self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner).order.len()
    }
}

#[derive(Default)]
pub struct Subscribers {
    subscribers: Vec<(Interest, Arc<Shared>)>,
}

impl Subscribers {
    pub fn subscribe(&mut self, interest: Interest, snapshot: Vec<Update>) -> Subscription {
        let shared = Arc::new(Shared::default());
        for update in snapshot.into_iter().filter(|u| interest.wants(u)) {
            shared.offer(update);
        }
        self.subscribers.push((interest, shared.clone()));
        Subscription { shared }
    }

    pub fn publish(&mut self, update: &Update) {
        self.subscribers.retain(|(_, shared)| Arc::strong_count(shared) > 1);
        for (interest, shared) in &self.subscribers {
            if interest.wants(update) {
                shared.offer(update.clone());
            }
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.subscribers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.subscribers.is_empty()
    }
}
