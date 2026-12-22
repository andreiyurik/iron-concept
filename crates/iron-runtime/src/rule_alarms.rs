use std::sync::{Arc, Weak};

use iron_command::Entry;
use iron_config::system_alarms::rule_alarm;
use iron_domain::report::quoted;
use iron_domain::rule::RulePath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_server::Server;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub transition: AlarmTransition,
    pub ts: Timestamp,
}

impl Verdict {
    #[must_use]
    pub fn on(entry: &Entry) -> Option<Verdict> {
        let done = entry.final_event()?;
        if done.reason.as_deref() == Some(iron_command::MANUAL) {
            return None;
        }
        let transition = if entry.verified() { AlarmTransition::Rtn } else { AlarmTransition::Active };
        Some(Verdict { transition, ts: done.ts })
    }

    fn newer_than(self, condition: Option<Timestamp>) -> Verdict {
        let Some(condition) = condition else { return self };
        let earliest = match self.transition {
            AlarmTransition::Active => condition,
            AlarmTransition::Rtn => condition.saturating_add(Millis::ONE),
        };
        Verdict { ts: self.ts.max(earliest), ..self }
    }
}

#[derive(Default)]
pub struct RuleAlarms {
    server: Weak<Server>,
}

impl RuleAlarms {
    #[must_use]
    pub fn new(server: &Arc<Server>) -> RuleAlarms {
        RuleAlarms { server: Arc::downgrade(server) }
    }

    pub async fn catch_up(&self, rule: &RulePath, verdict: Verdict) {
        self.apply(rule, verdict, |verdict, _| verdict).await;
    }

    pub async fn report(&self, rule: &RulePath, verdict: Verdict) {
        self.apply(rule, verdict, Verdict::newer_than).await;
    }

    async fn apply(&self, rule: &RulePath, verdict: Verdict, timed: fn(Verdict, Option<Timestamp>) -> Verdict) {
        let (Some(server), Some(key)) = (self.server.upgrade(), rule_alarm(&rule.to_string())) else { return };
        let told = tokio::task::spawn_blocking(move || {
            let Some(state) = server.journal().alarm(&key.tag, &key.alarm).map(|view| view.state) else { return Ok(()) };
            if verdict.transition == AlarmTransition::Rtn && !state.active {
                return Ok(());
            }
            let Verdict { transition, ts } = timed(verdict, state.condition_ts);
            server.ingest_own(&[DataMessage::Alarm(AlarmEvent { tag: key.tag, alarm: key.alarm, transition, ts })])
        });
        match told.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log::error!("rule's alarm not journaled rule={rule} error={}", quoted(&e.to_string())),
            Err(e) => log::error!("rule's alarm not journaled rule={rule} error={}", quoted(&e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_cmd_029_a_live_verdict_counts_even_when_the_clock_stepped_back_behind_the_last_one() {
        let at = Timestamp::from_epoch_ms;
        let timed = |transition, ts, condition: i64| Verdict { transition, ts: at(ts) }.newer_than(Some(at(condition))).ts;
        assert_eq!(timed(AlarmTransition::Rtn, 5, 1_000), at(1_001));
        assert_eq!(timed(AlarmTransition::Rtn, 1_000, 1_000), at(1_001));
        assert_eq!(timed(AlarmTransition::Active, 5, 1_000), at(1_000));
        assert_eq!(timed(AlarmTransition::Active, 2_000, 1_000), at(2_000));
    }
}
