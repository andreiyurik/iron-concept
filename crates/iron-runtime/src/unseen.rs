use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use iron_domain::transport::AlarmTransition;
use tokio::time::Instant;

pub const ANNOUNCED_TOGETHER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged<K> {
    Announce(Vec<K>),
    AllSeen,
}

impl<K> Judged<K> {
    #[must_use]
    pub fn transition(&self) -> AlarmTransition {
        match self {
            Judged::Announce(_) => AlarmTransition::Active,
            Judged::AllSeen => AlarmTransition::Rtn,
        }
    }
}

pub struct Unseen<K> {
    since: BTreeMap<K, Instant>,
    announced: BTreeSet<K>,
    judged: Option<Instant>,
}

impl<K> Default for Unseen<K> {
    fn default() -> Unseen<K> {
        Unseen { since: BTreeMap::new(), announced: BTreeSet::new(), judged: None }
    }
}

impl<K: Ord + Clone> Unseen<K> {
    pub fn check(&mut self, now: Instant, announce_after: &BTreeMap<K, Duration>) -> Option<Judged<K>> {
        self.since.retain(|key, _| announce_after.contains_key(key));
        self.announced.retain(|key| announce_after.contains_key(key));
        for key in announce_after.keys() {
            self.since.entry(key.clone()).or_insert(now);
        }
        if self.judged.is_some_and(|last| now.duration_since(last) < ANNOUNCED_TOGETHER) {
            return None;
        }
        self.judged = Some(now);
        if self.since.is_empty() {
            return Some(Judged::AllSeen);
        }
        let due =
            |key: &K| self.since.get(key).zip(announce_after.get(key)).is_some_and(|(since, after)| now.duration_since(*since) >= *after);
        let newly: Vec<K> = announce_after.keys().filter(|key| due(key) && !self.announced.contains(*key)).cloned().collect();
        self.announced.extend(newly.iter().cloned());
        (!newly.is_empty()).then_some(Judged::Announce(newly))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(names: &[&'static str]) -> BTreeMap<&'static str, Duration> {
        names.iter().map(|name| (*name, Duration::from_secs(5 * 60))).collect()
    }

    #[test]
    fn req_cmd_031_rules_blinded_together_are_announced_once_and_a_further_one_is_announced_again() {
        let start = Instant::now();
        let mut unseen = Unseen::default();
        let mut raised = Vec::new();
        for s in 0..1_200 {
            let unseeing = match s {
                0..100 => rules(&[]),
                100..103 => rules(&["a"]),
                103..500 => rules(&["a", "b"]),
                500..1_000 => rules(&["a", "b", "c"]),
                _ => rules(&[]),
            };
            if let Some(judged) = unseen.check(start + Duration::from_secs(s), &unseeing) {
                raised.push((s, judged.transition()));
            }
        }
        let active: Vec<u64> = raised.iter().filter(|(_, t)| *t == AlarmTransition::Active).map(|(s, _)| *s).collect();
        assert_eq!(active, vec![420, 840]);
        assert!(raised.contains(&(1_020, AlarmTransition::Rtn)), "{raised:?}");
        assert!(!raised.iter().any(|(s, t)| (100..1_000).contains(s) && *t == AlarmTransition::Rtn), "{raised:?}");
    }

    #[test]
    fn req_cmd_031_an_input_lost_for_less_than_the_time_allowed_announces_nothing() {
        let start = Instant::now();
        let mut unseen = Unseen::default();
        let lost = |s: u64| if s.is_multiple_of(299) { rules(&[]) } else { rules(&["a"]) };
        let any = (0..2_000).any(|s| matches!(unseen.check(start + Duration::from_secs(s), &lost(s)), Some(Judged::Announce(_))));
        assert!(!any);
    }
}
