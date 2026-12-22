use crate::alarm::{Delays, Detector};
use crate::auth::{Actor, Role};
use crate::expr::{self, Expr, ExprError};
use crate::path::CommandPath;
use crate::schedule::{At, Crossing, LocalTime, Window};
use crate::time::{Millis, Timestamp};
use crate::{Quality, Sample, Value};

pub const ROLE: Role = Role::Operator;
pub const IDENTITY_PREFIX: &str = "rule:";
pub const DEFAULT_DELAY: Millis = Millis::ZERO;

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub text: String,
    pub expr: Expr,
}

impl Condition {
    pub fn parse(text: &str) -> Result<Condition, ExprError> {
        Ok(Condition { text: text.to_string(), expr: expr::parse(text)? })
    }

    #[must_use]
    pub fn holds(&self, inputs: &dyn Fn(&str) -> Option<Sample>) -> Option<bool> {
        let evaluated = self.expr.evaluate(inputs);
        match (evaluated.quality, evaluated.value) {
            (Quality::Good, Some(Value::Bool(b))) => Some(b),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    Condition { when: Condition, until: Option<Condition> },
    Window(Window),
    At(At),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleDef {
    pub trigger: Trigger,
    pub on_delay: Millis,
    pub off_delay: Millis,
    pub value: Value,
    pub release: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedRule {
    pub name: String,
    pub def: RuleDef,
}

impl RuleDef {
    #[must_use]
    pub fn delays(&self) -> Delays {
        Delays { on: self.on_delay, off: self.off_delay }
    }

    #[must_use]
    pub fn wanted(&self, active: bool, now: Now, inputs: &dyn Fn(&str) -> Option<Sample>) -> Option<bool> {
        match &self.trigger {
            Trigger::Condition { when, until } => wanted_by_condition(active, when, until.as_ref(), inputs),
            Trigger::Window(window) => now.local.map(|local| window.holds(local)),
            Trigger::At(_) => None,
        }
    }

    #[must_use]
    pub fn can_judge(&self, active: bool, now: Now, inputs: &dyn Fn(&str) -> Option<Sample>) -> bool {
        match &self.trigger {
            Trigger::At(_) => now.local.is_some(),
            _ => self.wanted(active, now, inputs).is_some(),
        }
    }
}

fn wanted_by_condition(active: bool, when: &Condition, until: Option<&Condition>, inputs: &dyn Fn(&str) -> Option<Sample>) -> Option<bool> {
    let when = when.holds(inputs);
    let released = match until {
        Some(until) => until.holds(inputs),
        None => when.map(|w| !w),
    };
    match (active, when) {
        (true, _) | (false, Some(true)) => released.map(|r| !r),
        (false, Some(false)) => Some(false),
        (false, None) => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub at: Timestamp,
    pub local: Option<LocalTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuleState {
    detector: Detector,
    crossing: Crossing,
}

impl RuleState {
    #[must_use]
    pub fn active(&self) -> bool {
        self.detector.active
    }

    pub fn step(&mut self, def: &RuleDef, now: Now, inputs: &dyn Fn(&str) -> Option<Sample>) -> Vec<Value> {
        if let Trigger::At(at) = &def.trigger {
            return if self.crossing.step(at, now.local) { vec![def.value] } else { Vec::new() };
        }
        let changes = self.detector.settle(def.delays(), now.at, |active| def.wanted(active, now, inputs));
        changes.into_iter().flatten().filter_map(|change| if change.active { Some(def.value) } else { def.release }).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RulePath {
    pub command: CommandPath,
    pub name: String,
}

impl RulePath {
    #[must_use]
    pub fn new(command: &CommandPath, name: &str) -> RulePath {
        RulePath { command: command.clone(), name: name.to_string() }
    }

    #[must_use]
    pub fn scopes(&self) -> [String; 3] {
        [self.command.area().into_string(), self.command.to_string(), self.to_string()]
    }

    #[must_use]
    pub fn held_by(&self, in_manual: &dyn Fn(&str) -> bool) -> Option<String> {
        self.scopes().into_iter().find(|scope| in_manual(scope))
    }

    #[must_use]
    pub fn actor(&self) -> Actor {
        Actor { identity: format!("{IDENTITY_PREFIX}{self}"), role: ROLE }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<RulePath> {
        let (command, name) = text.rsplit_once('.')?;
        Some(RulePath::new(&CommandPath::parse(command).ok()?, name))
    }

    #[must_use]
    pub fn of_identity(identity: &str) -> Option<RulePath> {
        RulePath::parse(identity.strip_prefix(IDENTITY_PREFIX)?)
    }
}

impl std::fmt::Display for RulePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.command, self.name)
    }
}
