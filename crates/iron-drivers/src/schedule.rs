use std::time::Duration;

use iron_domain::poll::next_due;
use tokio::time::Instant;

use crate::health::Health;

pub(crate) struct Group {
    pub period: Duration,
    pub members: Vec<usize>,
}

pub(crate) fn groups_by_rate(rates: impl Iterator<Item = Duration>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (i, period) in rates.enumerate() {
        match groups.iter_mut().find(|g| g.period == period) {
            Some(g) => g.members.push(i),
            None => groups.push(Group { period, members: vec![i] }),
        }
    }
    groups.sort_by_key(|g| g.period);
    groups
}

pub(crate) struct Schedule<'a> {
    origin: Instant,
    groups: Vec<(&'a Group, Duration)>,
}

impl<'a> Schedule<'a> {
    pub fn starting_now(groups: &'a [Group]) -> Schedule<'a> {
        Schedule { origin: Instant::now(), groups: groups.iter().map(|g| (g, Duration::ZERO)).collect() }
    }

    pub fn next(&self) -> Option<(&'a Group, Instant)> {
        self.groups.iter().min_by_key(|(_, due)| *due).map(|(group, due)| (*group, self.origin + *due))
    }

    pub fn finished(&mut self, group: &Group, health: &Health) {
        let Some((_, due)) = self.groups.iter_mut().find(|(g, _)| g.period == group.period) else { return };
        let next = next_due(*due, group.period, Instant::now() - self.origin);
        if next.skipped > 0 {
            health.overran(next.skipped);
        }
        *due = next.due;
    }
}
