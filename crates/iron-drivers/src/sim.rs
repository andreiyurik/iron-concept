use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::sim::{Generator, Stepper};
use iron_domain::TagType;
use tokio::sync::mpsc;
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

struct Group {
    period: Duration,
    next: u64,
    members: Vec<(usize, TagType, Stepper)>,
}

pub fn spawn(points: Vec<SimPoint>, events: mpsc::Sender<Event>) -> Result<Connection, Vec<ZeroScanRate>> {
    let zero: Vec<ZeroScanRate> =
        points.iter().enumerate().filter(|(_, p)| p.scan_rate.is_zero()).map(|(point, _)| ZeroScanRate { point }).collect();
    if !zero.is_empty() {
        return Err(zero);
    }
    let mut groups: Vec<Group> = Vec::new();
    for (i, p) in points.into_iter().enumerate() {
        let scan_ms = u64::try_from(p.scan_rate.as_millis()).unwrap_or(u64::MAX);
        let member = (i, p.ty, p.generator.stepper(scan_ms, p.seed));
        match groups.iter_mut().find(|g| g.period == p.scan_rate) {
            Some(g) => g.members.push(member),
            None => groups.push(Group { period: p.scan_rate, next: 0, members: vec![member] }),
        }
    }
    let health = Arc::new(Health::default());
    health.answered();
    let task = tokio::spawn(run(groups, events));
    Ok(Connection::new(health, task))
}

fn offset(period: Duration, sample: u64) -> Duration {
    Duration::from_nanos(u64::try_from(period.as_nanos().saturating_mul(u128::from(sample))).unwrap_or(u64::MAX))
}

fn sample_at(period: Duration, elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_nanos() / period.as_nanos().max(1)).unwrap_or(u64::MAX)
}

async fn run(mut groups: Vec<Group>, events: mpsc::Sender<Event>) {
    let origin = Instant::now();
    let connection: Arc<str> = Arc::from(CONNECTION);
    let due = |g: &Group| origin + offset(g.period, g.next);
    loop {
        let Some(earliest) = groups.iter().map(&due).min() else { return };
        tokio::time::sleep_until(earliest).await;
        let now = Instant::now();
        let mut batches: BTreeMap<Instant, Vec<(usize, Outcome)>> = BTreeMap::new();
        for group in groups.iter_mut().filter(|g| due(g) <= now) {
            let sample = group.next.max(sample_at(group.period, now - origin));
            let at = origin + offset(group.period, sample);
            let outcomes = batches.entry(at).or_default();
            outcomes.extend(group.members.iter_mut().map(|(i, ty, stepper)| (*i, Outcome::Value(ty.hold(stepper.value(sample))))));
            group.next = sample + 1;
        }
        for (at, outcomes) in batches {
            if events.send(Event::Reading { connection: Arc::clone(&connection), at, outcomes }).await.is_err() {
                return;
            }
        }
    }
}
