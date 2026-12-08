use std::collections::{BTreeMap, BTreeSet, HashMap};

use iron_domain::transport::{area, DataMessage, GapMarker, SYSTEM_AREA};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Gap,
    Entry(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Flight {
    pub session: u64,
    pub seq: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub puts: BTreeMap<u64, DataMessage>,
    pub removes: BTreeSet<u64>,
}

impl Changes {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.puts.is_empty() && self.removes.is_empty()
    }

    fn put(&mut self, id: u64, message: DataMessage) {
        self.puts.insert(id, message);
    }

    fn remove(&mut self, id: u64) {
        if self.puts.remove(&id).is_none() {
            self.removes.insert(id);
        }
    }

    pub fn absorb_older(&mut self, older: Changes) {
        for (id, message) in older.puts {
            if !self.removes.remove(&id) {
                self.puts.entry(id).or_insert(message);
            }
        }
        self.removes.extend(older.removes);
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    pub entries: Vec<(u64, DataMessage)>,
    pub pending_gap: Option<GapMarker>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Buffer {
    edge: String,
    capacity: usize,
    next_id: u64,
    waiting: BTreeMap<u64, DataMessage>,
    waiting_samples: BTreeSet<u64>,
    waiting_alarms: BTreeSet<u64>,
    in_flight: HashMap<Flight, (u64, DataMessage)>,
    in_flight_data: usize,
    pending_gap: Option<GapMarker>,
    owned: Option<Vec<String>>,
    dropped: u64,
    changes: Option<Changes>,
}

fn is_gap(message: &DataMessage) -> bool {
    matches!(message, DataMessage::Gap(_))
}

fn merge(into: &mut Option<GapMarker>, gap: GapMarker) {
    match into {
        None => *into = Some(gap),
        Some(pending) => {
            for a in gap.areas {
                if !pending.areas.contains(&a) {
                    pending.areas.push(a);
                }
            }
            pending.from = pending.from.min(gap.from);
            pending.to = pending.to.max(gap.to);
            pending.alarm_events_lost |= gap.alarm_events_lost;
        }
    }
}

impl Buffer {
    #[must_use]
    pub fn new(edge: &str, capacity: usize) -> Buffer {
        Buffer {
            edge: edge.to_string(),
            capacity: capacity.max(1),
            next_id: 0,
            waiting: BTreeMap::new(),
            waiting_samples: BTreeSet::new(),
            waiting_alarms: BTreeSet::new(),
            in_flight: HashMap::new(),
            in_flight_data: 0,
            pending_gap: None,
            owned: None,
            dropped: 0,
            changes: None,
        }
    }

    #[must_use]
    pub fn recover(edge: &str, capacity: usize, image: Image, downtime: Option<GapMarker>) -> Buffer {
        let mut buffer = Buffer::new(edge, capacity);
        buffer.changes = Some(Changes::default());
        buffer.pending_gap = image.pending_gap;
        for (id, message) in image.entries {
            buffer.next_id = buffer.next_id.max(id + 1);
            match message {
                DataMessage::Gap(g) => {
                    merge(&mut buffer.pending_gap, g);
                    buffer.journal_remove(id);
                }
                other => buffer.wait(id, other),
            }
        }
        if let Some(gap) = downtime {
            merge(&mut buffer.pending_gap, gap);
        }
        buffer.trim();
        buffer
    }

    pub fn track_changes(&mut self) {
        self.changes.get_or_insert_with(Changes::default);
    }

    pub fn stop_tracking(&mut self) {
        self.changes = None;
    }

    pub fn take_changes(&mut self) -> Changes {
        self.changes.as_mut().map(std::mem::take).unwrap_or_default()
    }

    pub fn restore_changes(&mut self, older: Changes) {
        if let Some(changes) = &mut self.changes {
            changes.absorb_older(older);
        }
    }

    #[must_use]
    pub fn image(&self) -> Image {
        let mut entries: Vec<(u64, DataMessage)> = self.waiting.iter().map(|(id, m)| (*id, m.clone())).collect();
        entries.extend(self.in_flight.values().cloned());
        entries.sort_by_key(|(id, _)| *id);
        Image { entries, pending_gap: self.pending_gap.clone() }
    }

    fn journal_put(&mut self, id: u64, message: &DataMessage) {
        if let Some(changes) = &mut self.changes {
            changes.put(id, message.clone());
        }
    }

    fn journal_remove(&mut self, id: u64) {
        if let Some(changes) = &mut self.changes {
            changes.remove(id);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.waiting.len() + self.in_flight_data
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn held(&self) -> usize {
        self.waiting.len() + self.in_flight.len() + usize::from(self.pending_gap.is_some())
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    #[must_use]
    pub fn pending_gap(&self) -> Option<&GapMarker> {
        self.pending_gap.as_ref()
    }

    #[must_use]
    pub fn get(&self, key: Key) -> Option<DataMessage> {
        match key {
            Key::Gap => self.pending_gap.clone().map(DataMessage::Gap),
            Key::Entry(id) => self.waiting.get(&id).cloned(),
        }
    }

    pub fn push(&mut self, message: DataMessage) -> Option<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.journal_put(id, &message);
        self.wait(id, message);
        self.trim();
        self.waiting.contains_key(&id).then_some(id)
    }

    fn trim(&mut self) {
        while self.len() > self.capacity {
            let victim = self.waiting_samples.first().or_else(|| self.waiting_alarms.first()).copied();
            let Some(victim) = victim else { break };
            self.discard(victim);
        }
    }

    fn wait(&mut self, id: u64, message: DataMessage) {
        match &message {
            DataMessage::Sample(_) => drop(self.waiting_samples.insert(id)),
            DataMessage::Alarm(_) => drop(self.waiting_alarms.insert(id)),
            DataMessage::Gap(_) => {}
        }
        self.waiting.insert(id, message);
    }

    fn unwait(&mut self, id: u64) -> Option<DataMessage> {
        self.waiting_samples.remove(&id);
        self.waiting_alarms.remove(&id);
        self.waiting.remove(&id)
    }

    fn release(&mut self, id: u64) -> Option<DataMessage> {
        let message = self.unwait(id)?;
        self.journal_remove(id);
        Some(message)
    }

    pub fn refuse(&mut self, key: Key) {
        match key {
            Key::Gap => {
                if self.owned.is_none() {
                    self.pending_gap = None;
                }
                self.prune_gap();
            }
            Key::Entry(id) => drop(self.release(id)),
        }
    }

    fn owns(&self, area: &str) -> bool {
        self.owned.as_ref().is_none_or(|owned| owned.iter().any(|a| a == area))
    }

    pub fn set_owned(&mut self, areas: Vec<String>) {
        self.owned = Some(areas);
        self.prune_gap();
    }

    fn prune_gap(&mut self) {
        let Some(mut gap) = self.pending_gap.take() else { return };
        gap.areas.retain(|a| self.owns(a));
        if !gap.areas.is_empty() {
            self.pending_gap = Some(gap);
        }
    }

    fn discard(&mut self, id: u64) {
        let Some(message) = self.release(id) else { return };
        self.dropped += 1;
        let (tag, ts, alarm) = match &message {
            DataMessage::Sample(s) => (s.tag.as_str(), s.ts, false),
            DataMessage::Alarm(a) => (a.tag.as_str(), a.ts, true),
            DataMessage::Gap(g) => {
                merge(&mut self.pending_gap, g.clone());
                return;
            }
        };
        let area = area(tag);
        if area == SYSTEM_AREA || !self.owns(area) {
            return;
        }
        let lost = GapMarker { edge: self.edge.clone(), areas: vec![area.to_string()], from: ts, to: ts, alarm_events_lost: alarm };
        merge(&mut self.pending_gap, lost);
    }

    #[must_use]
    pub fn next_waiting(&self) -> Option<(Key, DataMessage)> {
        if let Some(gap) = &self.pending_gap {
            return Some((Key::Gap, DataMessage::Gap(gap.clone())));
        }
        self.waiting.iter().next().map(|(id, m)| (Key::Entry(*id), m.clone()))
    }

    pub fn sent(&mut self, key: Key, flight: Flight) {
        let entry = match key {
            Key::Gap => self.pending_gap.take().map(|g| {
                let id = self.next_gap_id();
                let message = DataMessage::Gap(g);
                self.journal_put(id, &message);
                (id, message)
            }),
            Key::Entry(id) => self.unwait(id).map(|m| (id, m)),
        };
        if let Some(entry) = entry {
            if !is_gap(&entry.1) {
                self.in_flight_data += 1;
            }
            self.in_flight.insert(flight, entry);
        }
    }

    fn next_gap_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn ack(&mut self, flight: Flight) -> bool {
        let Some((id, message)) = self.in_flight.remove(&flight) else { return false };
        self.journal_remove(id);
        if !is_gap(&message) {
            self.in_flight_data -= 1;
        }
        true
    }

    pub fn session_ended(&mut self, session: u64) {
        let ended: Vec<Flight> = self.in_flight.keys().filter(|f| f.session == session).copied().collect();
        for flight in ended {
            let Some((id, message)) = self.in_flight.remove(&flight) else { continue };
            match message {
                DataMessage::Gap(g) => {
                    self.journal_remove(id);
                    merge(&mut self.pending_gap, g);
                }
                other => {
                    self.in_flight_data -= 1;
                    self.wait(id, other);
                }
            }
        }
    }

    #[must_use]
    pub fn waiting(&self) -> Vec<DataMessage> {
        self.waiting.values().cloned().collect()
    }
}
