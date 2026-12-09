use crate::time::{Millis, Timestamp};
use crate::{Quality, Value};

pub const DEFAULT_PUBLISH_HEARTBEAT: Millis = Millis::from_mins(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Published {
    pub at: Timestamp,
    pub value: Option<Value>,
    pub quality: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub at: Timestamp,
    pub restamped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishFilter {
    pub deadband: f64,
    pub max_interval: Millis,
    pub alarm_limits: Vec<f64>,
    pub last: Option<Published>,
}

impl PublishFilter {
    #[must_use]
    pub fn new(deadband: f64, max_interval: Millis, alarm_limits: Vec<f64>) -> PublishFilter {
        PublishFilter { deadband, max_interval, alarm_limits, last: None }
    }

    #[must_use]
    pub fn should_publish(&self, at: Timestamp, value: Option<Value>, quality: Quality) -> Option<Stamp> {
        let Some(last) = self.last else { return Some(Stamp { at, restamped: false }) };
        let value_moved = match (last.value, value) {
            (Some(Value::Number(a)), Some(Value::Number(b))) => a != b && (b - a).abs() >= self.deadband,
            (Some(Value::Bool(a)), Some(Value::Bool(b))) => a != b,
            (None, None) => false,
            _ => true,
        };
        let limit_crossed = match (last.value, value) {
            (Some(Value::Number(a)), Some(Value::Number(b))) => self.alarm_limits.iter().any(|&l| reaches_or_crosses(a, b, l)),
            _ => false,
        };
        let changed = value_moved || quality != last.quality || limit_crossed;
        if at <= last.at {
            return changed.then(|| Stamp { at: last.at.saturating_add(Millis::ONE), restamped: true });
        }
        let heartbeat_due = at.saturating_since(last.at) >= self.max_interval;
        (changed || heartbeat_due).then_some(Stamp { at, restamped: false })
    }

    pub fn offer(&mut self, at: Timestamp, value: Option<Value>, quality: Quality) -> Option<Stamp> {
        let stamp = self.should_publish(at, value, quality)?;
        self.last = Some(Published { at: stamp.at, value, quality });
        Some(stamp)
    }
}

fn reaches_or_crosses(a: f64, b: f64, limit: f64) -> bool {
    (a < limit) != (b < limit) || (a <= limit) != (b <= limit)
}
