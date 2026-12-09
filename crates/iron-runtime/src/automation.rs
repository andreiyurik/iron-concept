use std::sync::Arc;
use std::time::Duration;

use iron_command::{Commander, FeedbackSource, SubmitRequest, Submitted};
use iron_domain::report::quoted;
use iron_domain::rule::{RuleDef, RulePath, RuleState};
use iron_domain::Value;
use iron_transport::Clock;

pub const EVALUATE_EVERY: Duration = Duration::from_millis(250);

struct Rule {
    path: RulePath,
    def: RuleDef,
    state: RuleState,
}

pub struct Automation {
    rules: Vec<Rule>,
    commander: Commander,
    current: FeedbackSource,
    clock: Arc<dyn Clock>,
    sent: u64,
}

impl Automation {
    #[must_use]
    pub fn new(commander: Commander, current: FeedbackSource, clock: Arc<dyn Clock>) -> Automation {
        let rules =
            commander.rules().into_iter().map(|(path, named)| Rule { path, def: named.def.clone(), state: RuleState::default() }).collect();
        Automation { rules, commander, current, clock, sent: 0 }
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
            if let Some(value) = rule.state.step(&rule.def, now, &|tag| current(tag)) {
                due.push((rule.path.clone(), value));
            }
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
        self.sent += 1;
        let request = SubmitRequest {
            command: rule.command.to_string(),
            value,
            request_id: format!("rule-{}-{}", self.clock.now().epoch_ms(), self.sent),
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
