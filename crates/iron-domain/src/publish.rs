use crate::{Quality, Value};

pub const DEFAULT_PUBLISH_HEARTBEAT_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Published {
    pub t_ms: i64,
    pub value: Option<Value>,
    pub quality: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub t_ms: i64,
    pub restamped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishFilter {
    pub deadband: f64,
    pub max_interval_ms: i64,
    pub alarm_limits: Vec<f64>,
    pub last: Option<Published>,
}

impl PublishFilter {
    #[must_use]
    pub fn new(deadband: f64, max_interval_ms: i64, alarm_limits: Vec<f64>) -> PublishFilter {
        PublishFilter { deadband, max_interval_ms, alarm_limits, last: None }
    }

    #[must_use]
    pub fn should_publish(&self, t_ms: i64, value: Option<Value>, quality: Quality) -> Option<Stamp> {
        let Some(last) = self.last else { return Some(Stamp { t_ms, restamped: false }) };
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
        if t_ms <= last.t_ms {
            return changed.then(|| Stamp { t_ms: last.t_ms.saturating_add(1), restamped: true });
        }
        let heartbeat_due = t_ms - last.t_ms >= self.max_interval_ms;
        (changed || heartbeat_due).then_some(Stamp { t_ms, restamped: false })
    }

    pub fn offer(&mut self, t_ms: i64, value: Option<Value>, quality: Quality) -> Option<Stamp> {
        let stamp = self.should_publish(t_ms, value, quality)?;
        self.last = Some(Published { t_ms: stamp.t_ms, value, quality });
        Some(stamp)
    }
}

fn reaches_or_crosses(a: f64, b: f64, limit: f64) -> bool {
    (a < limit) != (b < limit) || (a <= limit) != (b <= limit)
}
