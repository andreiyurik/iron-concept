use std::sync::{Arc, Weak};

use iron_command::Entry;
use iron_domain::alarm::AlarmKey;
use iron_domain::report::quoted;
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
        let earliest = condition.map(|condition| condition.saturating_add(Millis::ONE));
        Verdict { ts: earliest.map_or(self.ts, |earliest| self.ts.max(earliest)), ..self }
    }
}

#[derive(Default)]
pub struct SystemAlarms {
    server: Weak<Server>,
}

impl SystemAlarms {
    #[must_use]
    pub fn new(server: &Arc<Server>) -> SystemAlarms {
        SystemAlarms { server: Arc::downgrade(server) }
    }

    pub async fn catch_up(&self, alarm: Option<AlarmKey>, verdict: Verdict) {
        self.apply(alarm, verdict, |verdict, _| verdict).await;
    }

    pub async fn report(&self, alarm: Option<AlarmKey>, verdict: Verdict) {
        self.apply(alarm, verdict, Verdict::newer_than).await;
    }

    async fn apply(&self, alarm: Option<AlarmKey>, verdict: Verdict, timed: fn(Verdict, Option<Timestamp>) -> Verdict) {
        let (Some(server), Some(key)) = (self.server.upgrade(), alarm) else { return };
        let tag = key.tag.to_string();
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
            Ok(Err(e)) => log::error!("system alarm not journaled tag={tag} error={}", quoted(&e.to_string())),
            Err(e) => log::error!("system alarm not journaled tag={tag} error={}", quoted(&e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_cmd_028_029_a_live_verdict_counts_even_when_the_clock_stepped_back_behind_the_last_one() {
        let at = Timestamp::from_epoch_ms;
        let timed = |transition, ts, condition: i64| Verdict { transition, ts: at(ts) }.newer_than(Some(at(condition))).ts;
        assert_eq!(timed(AlarmTransition::Rtn, 5, 1_000), at(1_001));
        assert_eq!(timed(AlarmTransition::Rtn, 1_000, 1_000), at(1_001));
        assert_eq!(timed(AlarmTransition::Active, 5, 1_000), at(1_001));
        assert_eq!(timed(AlarmTransition::Active, 2_000, 1_000), at(2_000));
    }
}
