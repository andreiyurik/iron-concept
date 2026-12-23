use std::collections::VecDeque;
use std::fmt;

use crate::auth::Role;
use crate::time::{Millis, Timestamp};
use crate::transport::AlarmTransition;

pub const MAX_SHELVE: Millis = Millis::from_hours(8);
pub const FLOOD_WINDOW: Millis = Millis::from_mins(10);
pub const FLOOD_THRESHOLD: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lifecycle {
    Normal,
    UnackActive,
    AckActive,
    UnackRtn,
}

impl Lifecycle {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Lifecycle::Normal => "NORMAL",
            Lifecycle::UnackActive => "UNACK_ACTIVE",
            Lifecycle::AckActive => "ACK_ACTIVE",
            Lifecycle::UnackRtn => "UNACK_RTN",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Lifecycle> {
        [Lifecycle::Normal, Lifecycle::UnackActive, Lifecycle::AckActive, Lifecycle::UnackRtn].into_iter().find(|l| l.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Acknowledge,
    Shelve { duration: Millis, reason: String },
    Unshelve,
    RemoveFromService { reason: String },
    ReturnToService,
}

impl Action {
    #[must_use]
    pub fn minimum_role(&self) -> Role {
        match self {
            Action::Acknowledge | Action::Shelve { .. } | Action::Unshelve => Role::Operator,
            Action::RemoveFromService { .. } | Action::ReturnToService => Role::Engineer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Role { needed: Role },
    NotUnacknowledged,
    PriorityOne,
    ShelveDuration,
    ReasonRequired,
    NotShelved,
    OutOfService,
    Shelved,
    NotOutOfService,
}

impl Refusal {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Role { .. } => "role",
            Refusal::NotUnacknowledged => "not_unacknowledged",
            Refusal::PriorityOne => "priority_one",
            Refusal::ShelveDuration => "shelve_duration",
            Refusal::ReasonRequired => "reason_required",
            Refusal::NotShelved => "not_shelved",
            Refusal::OutOfService => "out_of_service",
            Refusal::Shelved => "shelved",
            Refusal::NotOutOfService => "not_out_of_service",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Role { needed } => write!(f, "this action needs the {} role or higher", needed.name()),
            Refusal::NotUnacknowledged => f.write_str("the alarm has nothing to acknowledge"),
            Refusal::PriorityOne => f.write_str("a priority-1 alarm cannot be shelved"),
            Refusal::ShelveDuration => write!(f, "a shelve lasts from 1ms to {}ms (8h)", MAX_SHELVE.as_ms()),
            Refusal::ReasonRequired => f.write_str("this action needs a reason"),
            Refusal::NotShelved => f.write_str("the alarm is not shelved"),
            Refusal::OutOfService => f.write_str("the alarm is out of service"),
            Refusal::Shelved => f.write_str("the alarm is shelved; unshelve it first"),
            Refusal::NotOutOfService => f.write_str("the alarm is in service"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Event { transition: AlarmTransition, ts: Timestamp, late: bool },
    Acknowledged,
    Shelved { until: Timestamp },
    Unshelved,
    ShelveExpired { at: Timestamp },
    RemovedFromService,
    ReturnedToService,
    Suppressed,
    Unsuppressed,
}

impl Change {
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Change::Event { .. } => "event",
            Change::Acknowledged => "acknowledged",
            Change::Shelved { .. } => "shelved",
            Change::Unshelved => "unshelved",
            Change::ShelveExpired { .. } => "shelve_expired",
            Change::RemovedFromService => "removed_from_service",
            Change::ReturnedToService => "returned_to_service",
            Change::Suppressed => "suppressed",
            Change::Unsuppressed => "unsuppressed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub change: Change,
    pub annunciate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AlarmState {
    pub active: bool,
    pub condition_ts: Option<Timestamp>,
    pub unacknowledged: bool,
    pub shelved_until: Option<Timestamp>,
    pub out_of_service: bool,
    pub suppressed: bool,
    pub untold: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SuppressionGate {
    free_for: Millis,
    counting_since: Option<Timestamp>,
}

impl SuppressionGate {
    pub fn judge(&mut self, now: Timestamp, condition_holds: bool, tag_readable: bool, on_delay: Millis) -> Option<bool> {
        if condition_holds {
            *self = SuppressionGate::default();
            return Some(true);
        }
        let counted = self.counting_since.map_or(Millis::ZERO, |since| now.saturating_since(since).max(Millis::ZERO));
        self.free_for = self.free_for.saturating_add(counted);
        self.counting_since = tag_readable.then_some(now);
        (tag_readable && self.free_for >= on_delay).then_some(false)
    }
}

impl AlarmState {
    #[must_use]
    pub fn lifecycle(&self) -> Lifecycle {
        match (self.active, self.unacknowledged) {
            (false, false) => Lifecycle::Normal,
            (true, true) => Lifecycle::UnackActive,
            (true, false) => Lifecycle::AckActive,
            (false, true) => Lifecycle::UnackRtn,
        }
    }

    #[must_use]
    pub fn annunciated(&self) -> bool {
        self.shelved_until.is_none() && !self.out_of_service && !self.suppressed
    }

    #[must_use]
    pub fn is_newer(&self, transition: AlarmTransition, ts: Timestamp) -> bool {
        match self.condition_ts {
            None => true,
            Some(current) => ts > current || (ts == current && transition == AlarmTransition::Active),
        }
    }

    pub fn apply(&mut self, transition: AlarmTransition, ts: Timestamp) -> Applied {
        let late = !self.is_newer(transition, ts);
        if !late {
            self.active = transition == AlarmTransition::Active;
            self.condition_ts = Some(ts);
        }
        let activation = transition == AlarmTransition::Active;
        if activation {
            self.untold = !late && self.suppressed && (self.untold || !self.unacknowledged);
            self.unacknowledged = true;
        }
        if !self.active && self.suppressed && self.untold {
            (self.unacknowledged, self.untold) = (false, false);
        }
        Applied { change: Change::Event { transition, ts, late }, annunciate: activation && self.annunciated() }
    }

    pub fn act(&mut self, action: &Action, role: Role, priority: u8, now: Timestamp) -> Result<Applied, Refusal> {
        let needed = action.minimum_role();
        if !role.permits(needed) {
            return Err(Refusal::Role { needed });
        }
        let change = match action {
            Action::Acknowledge => {
                if !self.unacknowledged {
                    return Err(Refusal::NotUnacknowledged);
                }
                (self.unacknowledged, self.untold) = (false, false);
                Change::Acknowledged
            }
            Action::Shelve { duration, reason } => {
                if priority == 1 {
                    return Err(Refusal::PriorityOne);
                }
                if self.out_of_service {
                    return Err(Refusal::OutOfService);
                }
                if !(Millis::ONE..=MAX_SHELVE).contains(duration) {
                    return Err(Refusal::ShelveDuration);
                }
                if reason.trim().is_empty() {
                    return Err(Refusal::ReasonRequired);
                }
                let until = now.saturating_add(*duration);
                self.shelved_until = Some(until);
                Change::Shelved { until }
            }
            Action::Unshelve => {
                if self.shelved_until.is_none() {
                    return Err(Refusal::NotShelved);
                }
                self.shelved_until = None;
                Change::Unshelved
            }
            Action::RemoveFromService { reason } => {
                if self.out_of_service {
                    return Err(Refusal::OutOfService);
                }
                if self.shelved_until.is_some() {
                    return Err(Refusal::Shelved);
                }
                if reason.trim().is_empty() {
                    return Err(Refusal::ReasonRequired);
                }
                self.out_of_service = true;
                Change::RemovedFromService
            }
            Action::ReturnToService => {
                if !self.out_of_service {
                    return Err(Refusal::NotOutOfService);
                }
                self.out_of_service = false;
                Change::ReturnedToService
            }
        };
        let regained = matches!(change, Change::Unshelved | Change::ReturnedToService);
        Ok(Applied { change, annunciate: regained && self.demands_attention() })
    }

    pub fn expire(&mut self, now: Timestamp) -> Option<Applied> {
        let until = self.shelved_until.filter(|until| *until <= now)?;
        self.shelved_until = None;
        Some(Applied { change: Change::ShelveExpired { at: until }, annunciate: self.demands_attention() })
    }

    pub fn set_suppressed(&mut self, suppressed: bool) -> Option<Applied> {
        if self.suppressed == suppressed {
            return None;
        }
        self.suppressed = suppressed;
        if suppressed {
            Some(Applied { change: Change::Suppressed, annunciate: false })
        } else {
            self.unacknowledged |= self.active;
            self.untold = false;
            Some(Applied { change: Change::Unsuppressed, annunciate: self.demands_attention() })
        }
    }

    fn demands_attention(&self) -> bool {
        self.unacknowledged && self.annunciated()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FloodWindow {
    annunciations: VecDeque<Timestamp>,
    pub in_flood: bool,
}

impl FloodWindow {
    pub fn record(&mut self, now: Timestamp) -> Option<bool> {
        self.annunciations.push_back(now);
        self.tick(now)
    }

    pub fn tick(&mut self, now: Timestamp) -> Option<bool> {
        while self.annunciations.front().is_some_and(|t| *t <= now.saturating_sub(FLOOD_WINDOW)) {
            self.annunciations.pop_front();
        }
        let flood = self.annunciations.len() > FLOOD_THRESHOLD;
        if flood == self.in_flood {
            return None;
        }
        self.in_flood = flood;
        Some(flood)
    }
}
