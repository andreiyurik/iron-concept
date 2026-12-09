use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::sim::{Generator, Stepper};
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio::time::Instant;

use crate::driver::{Connection, Event};
use crate::health::Health;

pub const CONNECTION: &str = "sim://";

#[derive(Debug, Clone, PartialEq)]
pub struct SimPoint {
    pub generator: Generator,
    pub ty: TagType,
    pub scan_rate: Duration,
    pub seed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroScanRate {
    pub point: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Motion {
    Ramp { per_second: f64 },
    Step { after: Duration },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Actuation {
    pub point: usize,
    pub target: Value,
    pub motion: Motion,
}

#[derive(Debug, Clone)]
pub struct Actuator {
    requests: mpsc::UnboundedSender<Actuation>,
}

#[derive(Debug, Clone)]
pub struct Actuations {
    requests: Arc<AsyncMutex<mpsc::UnboundedReceiver<Actuation>>>,
}

#[must_use]
pub fn actuator() -> (Actuator, Actuations) {
    let (requests, inbox) = mpsc::unbounded_channel();
    (Actuator { requests }, Actuations { requests: Arc::new(AsyncMutex::new(inbox)) })
}

impl Actuator {
    #[must_use]
    pub fn actuate(&self, actuation: Actuation) -> bool {
        self.requests.send(actuation).is_ok()
    }

    #[must_use]
    pub fn alive(&self) -> bool {
        !self.requests.is_closed()
    }
}

#[derive(Debug, Clone, Copy)]
struct Moving {
    from: Value,
    target: Value,
    motion: Motion,
    since: Instant,
}

impl Moving {
    fn value_at(&self, at: Instant) -> Value {
        let elapsed = at.saturating_duration_since(self.since);
        match (self.motion, self.from, self.target) {
            (Motion::Ramp { per_second }, Value::Number(from), Value::Number(target)) => {
                let travelled = per_second * elapsed.as_secs_f64();
                let distance = target - from;
                if travelled >= distance.abs() {
                    Value::Number(target)
                } else {
                    Value::Number(from + travelled.copysign(distance))
                }
            }
            (Motion::Step { after }, ..) if elapsed < after => self.from,
            _ => self.target,
        }
    }
}

struct Member {
    point: usize,
    ty: TagType,
    stepper: Stepper,
    last: Option<Value>,
    moving: Option<Moving>,
}

struct Group {
    period: Duration,
    next: u64,
    members: Vec<Member>,
}

pub fn spawn(points: Vec<SimPoint>, events: mpsc::Sender<Event>) -> Result<Connection, Vec<ZeroScanRate>> {
    spawn_actuated(points, events, actuator().1)
}

pub fn spawn_actuated(points: Vec<SimPoint>, events: mpsc::Sender<Event>, actuations: Actuations) -> Result<Connection, Vec<ZeroScanRate>> {
    let zero: Vec<ZeroScanRate> =
        points.iter().enumerate().filter(|(_, p)| p.scan_rate.is_zero()).map(|(point, _)| ZeroScanRate { point }).collect();
    if !zero.is_empty() {
        return Err(zero);
    }
    let mut groups: Vec<Group> = Vec::new();
    for (i, p) in points.into_iter().enumerate() {
        let member = Member {
            point: i,
            ty: p.ty,
            stepper: p.generator.stepper(Millis::from_duration(p.scan_rate), p.seed),
            last: None,
            moving: None,
        };
        match groups.iter_mut().find(|g| g.period == p.scan_rate) {
            Some(g) => g.members.push(member),
            None => groups.push(Group { period: p.scan_rate, next: 0, members: vec![member] }),
        }
    }
    let health = Arc::new(Health::default());
    health.answered();
    let task = tokio::spawn(run(groups, events, actuations));
    Ok(Connection::new(health, task))
}

fn offset(period: Duration, sample: u64) -> Duration {
    Duration::from_nanos(u64::try_from(period.as_nanos().saturating_mul(u128::from(sample))).unwrap_or(u64::MAX))
}

fn sample_at(period: Duration, elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_nanos() / period.as_nanos().max(1)).unwrap_or(u64::MAX)
}

fn actuate(groups: &mut [Group], actuation: Actuation, now: Instant) {
    for member in groups.iter_mut().flat_map(|g| g.members.iter_mut()).filter(|m| m.point == actuation.point) {
        let from = member.moving.map(|m| m.value_at(now)).or(member.last).unwrap_or(actuation.target);
        let target = member.ty.hold(actuation.target);
        member.moving = Some(Moving { from, target, motion: actuation.motion, since: now });
    }
}

async fn run(mut groups: Vec<Group>, events: mpsc::Sender<Event>, actuations: Actuations) {
    let origin = Instant::now();
    let connection: Arc<str> = Arc::from(CONNECTION);
    let due = |g: &Group| origin + offset(g.period, g.next);
    let mut inbox = actuations.requests.lock().await;
    loop {
        let Some(earliest) = groups.iter().map(&due).min() else { return };
        tokio::select! {
            biased;
            Some(actuation) = inbox.recv() => {
                actuate(&mut groups, actuation, Instant::now());
                continue;
            }
            () = tokio::time::sleep_until(earliest) => {}
        }
        let now = Instant::now();
        let mut batches: BTreeMap<Instant, Vec<(usize, Outcome)>> = BTreeMap::new();
        for group in groups.iter_mut().filter(|g| due(g) <= now) {
            let sample = group.next.max(sample_at(group.period, now - origin));
            let at = origin + offset(group.period, sample);
            let outcomes = batches.entry(at).or_default();
            for member in &mut group.members {
                let value = match &member.moving {
                    Some(moving) => moving.value_at(now),
                    None => member.ty.hold(member.stepper.value(sample)),
                };
                member.last = Some(value);
                outcomes.push((member.point, Outcome::Value(value)));
            }
            group.next = sample + 1;
        }
        for (at, outcomes) in batches {
            if events.send(Event::Reading { connection: Arc::clone(&connection), at, outcomes }).await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(motion: Motion, from: f64, target: f64, since: Instant) -> Moving {
        Moving { from: Value::Number(from), target: Value::Number(target), motion, since }
    }

    #[test]
    fn a_ramp_moves_at_its_rate_and_holds_at_the_target() {
        let start = Instant::now();
        let ramp = moving(Motion::Ramp { per_second: 10.0 }, 0.0, 40.0, start);
        assert_eq!(ramp.value_at(start), Value::Number(0.0));
        assert_eq!(ramp.value_at(start + Duration::from_secs(2)), Value::Number(20.0));
        assert_eq!(ramp.value_at(start + Duration::from_secs(10)), Value::Number(40.0));
        let down = moving(Motion::Ramp { per_second: 10.0 }, 40.0, 0.0, start);
        assert_eq!(down.value_at(start + Duration::from_secs(1)), Value::Number(30.0));
    }

    #[test]
    fn a_step_switches_after_its_delay() {
        let start = Instant::now();
        let step = Moving {
            from: Value::Bool(false),
            target: Value::Bool(true),
            motion: Motion::Step { after: Duration::from_secs(1) },
            since: start,
        };
        assert_eq!(step.value_at(start + Duration::from_millis(999)), Value::Bool(false));
        assert_eq!(step.value_at(start + Duration::from_secs(1)), Value::Bool(true));
    }
}
