use crate::time::{Millis, Timestamp};

pub const LOCAL_IDENTITY: &str = "local";
pub const IDLE_LIMIT: Millis = Millis::from_hours(12);
pub const LIFETIME: Millis = Millis::from_days(30);
pub const ACTIVITY_GRAIN: Millis = Millis::from_mins(1);
pub const FREE_FAILURES: u32 = 5;
pub const FIRST_WAIT: Millis = Millis::from_secs(30);
pub const LONGEST_WAIT: Millis = Millis::from_mins(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Viewer,
    Operator,
    Engineer,
    Admin,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Viewer, Role::Operator, Role::Engineer, Role::Admin];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Engineer => "engineer",
            Role::Admin => "admin",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.name() == name)
    }

    #[must_use]
    pub fn permits(self, minimum: Role) -> bool {
        self >= minimum
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub identity: String,
    pub role: Role,
}

impl Actor {
    #[must_use]
    pub fn local() -> Actor {
        Actor { identity: LOCAL_IDENTITY.to_string(), role: Role::Admin }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Valid,
    Idle,
    Lifetime,
}

impl Session {
    #[must_use]
    pub fn at(role: Role, login: Timestamp, activity: Timestamp, now: Timestamp) -> Session {
        if now < login || now.saturating_since(login) >= LIFETIME {
            Session::Lifetime
        } else if role.permits(Role::Operator) && now.saturating_since(activity) >= IDLE_LIMIT {
            Session::Idle
        } else {
            Session::Valid
        }
    }
}

#[must_use]
pub fn records_activity(recorded: Timestamp, now: Timestamp) -> bool {
    now.saturating_since(recorded) >= ACTIVITY_GRAIN
}

#[must_use]
pub fn throttle_wait(failures: u32) -> Option<Millis> {
    let doublings = failures.checked_sub(FREE_FAILURES)?;
    let factor = 1_i64.checked_shl(doublings).filter(|f| *f > 0).unwrap_or(i64::MAX);
    Some(FIRST_WAIT.saturating_mul(factor).min(LONGEST_WAIT))
}

#[must_use]
pub fn throttled_for(failures: u32, last_failure: Timestamp, now: Timestamp) -> Option<Millis> {
    let wait = throttle_wait(failures)?;
    let set_back = last_failure.saturating_since(now);
    let remaining = wait.saturating_sub(now.saturating_since(last_failure)).min(wait);
    (set_back < wait && remaining.is_positive()).then_some(remaining)
}

#[must_use]
pub fn retry_after_secs(wait: Millis) -> i64 {
    (wait.as_ms() + 999) / 1_000
}
