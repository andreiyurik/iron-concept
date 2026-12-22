use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use iron_domain::rule::RulePath;
use iron_domain::transport::AlarmTransition;
use tokio::time::Instant;

pub const BLIND_AFTER: Duration = Duration::from_secs(5 * 60);
pub const ANNOUNCED_TOGETHER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Blindness {
    since: BTreeMap<RulePath, Instant>,
    announced: BTreeSet<RulePath>,
    judged: Option<Instant>,
}

impl Blindness {
    pub fn check(&mut self, now: Instant, unseeing: &BTreeSet<RulePath>) -> Option<AlarmTransition> {
        self.since.retain(|rule, _| unseeing.contains(rule));
        self.announced.retain(|rule| unseeing.contains(rule));
        for rule in unseeing {
            self.since.entry(rule.clone()).or_insert(now);
        }
        if self.judged.is_some_and(|last| now.duration_since(last) < ANNOUNCED_TOGETHER) {
            return None;
        }
        self.judged = Some(now);
        if self.since.is_empty() {
            return Some(AlarmTransition::Rtn);
        }
        let newly: Vec<&RulePath> = self
            .since
            .iter()
            .filter(|(rule, since)| now.duration_since(**since) >= BLIND_AFTER && !self.announced.contains(*rule))
            .map(|(rule, _)| rule)
            .collect();
        for rule in &newly {
            log::warn!("rule has not seen what it needs to act for {} s rule={rule}", BLIND_AFTER.as_secs());
        }
        let any = !newly.is_empty();
        self.announced.extend(newly.into_iter().cloned());
        any.then_some(AlarmTransition::Active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(names: &[&str]) -> BTreeSet<RulePath> {
        names.iter().map(|name| RulePath::parse(&format!("site.vent.{name}")).unwrap()).collect()
    }

    #[test]
    fn req_cmd_031_rules_blinded_together_are_announced_once_and_a_further_one_is_announced_again() {
        let start = Instant::now();
        let mut blindness = Blindness::default();
        let mut raised = Vec::new();
        for s in 0..1_200 {
            let unseeing = match s {
                0..100 => rules(&[]),
                100..103 => rules(&["a"]),
                103..500 => rules(&["a", "b"]),
                500..1_000 => rules(&["a", "b", "c"]),
                _ => rules(&[]),
            };
            if let Some(transition) = blindness.check(start + Duration::from_secs(s), &unseeing) {
                raised.push((s, transition));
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
        let mut blindness = Blindness::default();
        let lost = |s: u64| if s.is_multiple_of(299) { rules(&[]) } else { rules(&["a"]) };
        let any = (0..2_000).any(|s| blindness.check(start + Duration::from_secs(s), &lost(s)) == Some(AlarmTransition::Active));
        assert!(!any);
    }
}
