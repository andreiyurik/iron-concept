use crate::path::TagPath;
use crate::time::{Millis, Timestamp};
use crate::{Quality, Value};

pub const LEVELS: [&str; 4] = ["low_low", "low", "high", "high_high"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Condition {
    High(f64),
    Low(f64),
    State(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlarmDef {
    pub condition: Condition,
    pub deadband: f64,
    pub on_delay: Millis,
    pub off_delay: Millis,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AlarmKey {
    pub tag: TagPath,
    pub alarm: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedAlarm {
    pub name: String,
    pub def: AlarmDef,
}

impl AlarmDef {
    #[must_use]
    pub fn level(name: &str, limit: f64) -> Option<Condition> {
        match LEVELS.iter().position(|l| *l == name)? {
            0 | 1 => Some(Condition::Low(limit)),
            _ => Some(Condition::High(limit)),
        }
    }

    #[must_use]
    pub fn delays(&self) -> Delays {
        Delays { on: self.on_delay, off: self.off_delay }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delays {
    pub on: Millis,
    pub off: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    pub active: bool,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Detector {
    pub active: bool,
    pending_since: Option<Timestamp>,
    last_transition: Option<Timestamp>,
}

impl Detector {
    #[must_use]
    pub fn resumed(active: bool, last_transition: Option<Timestamp>) -> Detector {
        Detector { active, pending_since: None, last_transition }
    }

    pub fn update(&mut self, def: &AlarmDef, at: Timestamp, value: Value, quality: Quality) -> [Option<Transition>; 2] {
        let unreadable = quality == Quality::Bad || matches!(value, Value::Number(n) if !n.is_finite());
        self.settle(def.delays(), at, |active| Detector::wanted(active, def, value).filter(|_| !unreadable))
    }

    pub fn settle(&mut self, delays: Delays, at: Timestamp, wanted: impl FnOnce(bool) -> Option<bool>) -> [Option<Transition>; 2] {
        let done = self.lapse(delays, at);
        match wanted(self.active) {
            Some(wanted) if wanted != self.active => {
                self.pending_since.get_or_insert(at);
                [done, self.lapse(delays, at)]
            }
            _ => {
                self.pending_since = None;
                [done, None]
            }
        }
    }

    pub fn poll(&mut self, def: &AlarmDef, at: Timestamp) -> Option<Transition> {
        self.lapse(def.delays(), at)
    }

    fn lapse(&mut self, delays: Delays, at: Timestamp) -> Option<Transition> {
        let since = self.pending_since?;
        let delay = if self.active { delays.off } else { delays.on };
        if at.saturating_since(since) < delay {
            return None;
        }
        self.active = !self.active;
        self.pending_since = None;
        let at = self.after_last_transition(since.saturating_add(delay));
        self.last_transition = Some(at);
        Some(Transition { active: self.active, at })
    }

    fn after_last_transition(&self, at: Timestamp) -> Timestamp {
        match self.last_transition {
            Some(last) if at <= last => last.saturating_add(Millis::ONE),
            _ => at,
        }
    }

    fn wanted(active: bool, def: &AlarmDef, value: Value) -> Option<bool> {
        let band = def.deadband;
        Some(match (def.condition, value) {
            (Condition::High(limit), Value::Number(v)) if active && band > 0.0 => v > limit - band,
            (Condition::High(limit), Value::Number(v)) => v >= limit,
            (Condition::Low(limit), Value::Number(v)) if active && band > 0.0 => v < limit + band,
            (Condition::Low(limit), Value::Number(v)) => v <= limit,
            (Condition::State(state), Value::Bool(b)) => b == state,
            _ => return None,
        })
    }
}
