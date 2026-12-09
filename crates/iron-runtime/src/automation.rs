use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Arc;
use std::time::Duration;

use iron_command::{Commander, FeedbackSource, SubmitRequest, Submitted};
use iron_domain::report::quoted;
use iron_domain::rule::{RuleDef, RulePath, RuleState};
use iron_domain::time::Timestamp;
use iron_domain::Value;
use iron_transport::Clock;

pub const EVALUATE_EVERY: Duration = Duration::from_millis(250);

struct Rule {
    path: RulePath,
    def: RuleDef,
    state: RuleState,
}

struct RequestIds {
    run: u64,
    sent: u64,
}

impl RequestIds {
    fn new() -> RequestIds {
        RequestIds { run: RandomState::new().hash_one(0u8), sent: 0 }
    }

    fn next(&mut self, now: Timestamp) -> String {
        self.sent += 1;
        format!("rule-{}-{:016x}-{}", now.epoch_ms(), self.run, self.sent)
    }
}

pub struct Automation {
    rules: Vec<Rule>,
    commander: Commander,
    current: FeedbackSource,
    clock: Arc<dyn Clock>,
    request_ids: RequestIds,
}

impl Automation {
    #[must_use]
    pub fn new(commander: Commander, current: FeedbackSource, clock: Arc<dyn Clock>) -> Automation {
        let rules =
            commander.rules().into_iter().map(|(path, named)| Rule { path, def: named.def.clone(), state: RuleState::default() }).collect();
        Automation { rules, commander, current, clock, request_ids: RequestIds::new() }
    }

    pub async fn run(mut self) {
        if self.rules.is_empty() {
            return std::future::pending().await;
        }
        let mut every = tokio::time::interval(EVALUATE_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.evaluate().await;
        }
    }

    pub async fn evaluate(&mut self) {
        let now = self.clock.now();
        let current = self.current.clone();
        let mut due = Vec::new();
        for rule in &mut self.rules {
            due.extend(rule.state.step(&rule.def, now, &|tag| current(tag)).into_iter().map(|value| (rule.path.clone(), value)));
        }
        for (rule, value) in due {
            self.send(&rule, value).await;
        }
    }

    async fn send(&mut self, rule: &RulePath, value: Value) {
        if let Some(scope) = self.commander.held_by(rule) {
            log::info!("rule changed state while in manual; nothing sent rule={rule} manual={}", quoted(&scope));
            return;
        }
        let request = SubmitRequest {
            command: rule.command.to_string(),
            value,
            request_id: self.request_ids.next(self.clock.now()),
            confirmed: false,
        };
        match self.commander.submit(request, rule.actor()).await {
            Ok(Submitted::Issued(entry)) => log::info!("rule sent its command rule={rule} id={}", entry.id),
            Ok(Submitted::Refused { code, entry, .. }) => {
                log::warn!("rule's command was refused rule={rule} id={} reason={code}", entry.id)
            }
            Ok(other) => log::warn!("rule's command was not issued rule={rule} outcome={other:?}"),
            Err(e) => log::error!("rule's command could not be submitted rule={rule} error={e:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_command::request::MAX_REQUEST_ID;

    #[test]
    fn req_cmd_020_a_restart_under_a_repeating_clock_never_reuses_a_request_id() {
        let now = Timestamp::from_epoch_ms(1_000);
        let (first_run, second_run) = (RequestIds::new().next(now), RequestIds::new().next(now));
        assert_ne!(first_run, second_run);
        assert!(first_run.len() <= MAX_REQUEST_ID, "{first_run}");
    }
}
