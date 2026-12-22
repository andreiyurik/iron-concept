use crate::path::{AreaName, CommandPath, EdgeId, TagPath};
use crate::time::{Millis, Timestamp};
use crate::{Quality, Value};
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_HEARTBEAT_INTERVAL: Millis = Millis::from_secs(2);
pub const MISSED_HEARTBEATS_UNTIL_DEAD: i64 = 3;
pub use crate::path::SYSTEM_AREA;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ownership {
    pub edge: EdgeId,
    pub areas: Vec<AreaName>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SampleMessage {
    pub tag: TagPath,
    pub value: Option<Value>,
    pub quality: Quality,
    pub ts: Timestamp,
    pub clock_suspect: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmTransition {
    Active,
    Rtn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmEvent {
    pub tag: TagPath,
    pub alarm: String,
    pub transition: AlarmTransition,
    pub ts: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapMarker {
    pub edge: EdgeId,
    pub areas: Vec<AreaName>,
    pub from: Timestamp,
    pub to: Timestamp,
    pub alarm_events_lost: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DataMessage {
    Sample(SampleMessage),
    Alarm(AlarmEvent),
    Gap(GapMarker),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    pub identity: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub id: String,
    pub command: CommandPath,
    pub value: Value,
    pub issued_at: Timestamp,
    pub ttl: Millis,
    pub config_hash: String,
    pub issuer: Issuer,
    pub awaits_feedback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandState {
    Delivered,
    Executed,
    Confirmed,
    Rejected,
    Failed,
    Expired,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandResult {
    pub id: String,
    pub state: CommandState,
    pub observed: Option<Value>,
    pub reason: Option<String>,
    pub ts: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub edge: EdgeId,
    pub protocol_version: u32,
    pub config_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcome {
    pub site: String,
    pub protocol_version: u32,
    pub config_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeartbeatExchange {
    pub t0: Timestamp,
    pub t1: Timestamp,
    pub t2: Timestamp,
    pub t3: Timestamp,
}

impl HeartbeatExchange {
    #[must_use]
    pub fn clock_offset(&self) -> Millis {
        let sum = self.t1.saturating_since(self.t0).saturating_add(self.t2.saturating_since(self.t3));
        Millis::from_ms(sum.as_ms().div_euclid(2))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Identity {
    Sample { tag: TagPath, ts: Timestamp },
    Alarm { tag: TagPath, alarm: String, transition: AlarmTransition, ts: Timestamp },
    Gap { edge: EdgeId, areas: Vec<AreaName>, from: Timestamp, to: Timestamp },
    Result { id: String, state: CommandState },
}

impl DataMessage {
    #[must_use]
    pub fn identity(&self) -> Identity {
        match self {
            DataMessage::Sample(s) => Identity::Sample { tag: s.tag.clone(), ts: s.ts },
            DataMessage::Alarm(a) => Identity::Alarm { tag: a.tag.clone(), alarm: a.alarm.clone(), transition: a.transition, ts: a.ts },
            DataMessage::Gap(g) => {
                let mut areas = g.areas.clone();
                areas.sort();
                areas.dedup();
                Identity::Gap { edge: g.edge.clone(), areas, from: g.from, to: g.to }
            }
        }
    }

    #[must_use]
    pub fn sent_by_owner(&self, edge: &EdgeId, owned: &[AreaName]) -> bool {
        match self {
            DataMessage::Sample(s) => may_publish(edge, owned, &s.tag),
            DataMessage::Alarm(a) => may_publish(edge, owned, &a.tag),
            DataMessage::Gap(g) => g.edge == *edge && g.from <= g.to && !g.areas.is_empty() && g.areas.iter().all(|a| owned.contains(a)),
        }
    }
}

impl CommandState {
    pub const ALL: [CommandState; 6] = [
        CommandState::Delivered,
        CommandState::Executed,
        CommandState::Confirmed,
        CommandState::Rejected,
        CommandState::Failed,
        CommandState::Expired,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            CommandState::Delivered => "DELIVERED",
            CommandState::Executed => "EXECUTED",
            CommandState::Confirmed => "CONFIRMED",
            CommandState::Rejected => "REJECTED",
            CommandState::Failed => "FAILED",
            CommandState::Expired => "EXPIRED",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<CommandState> {
        CommandState::ALL.into_iter().find(|s| s.name() == name)
    }

    #[must_use]
    pub fn allowed(self, awaits_feedback: bool) -> bool {
        awaits_feedback || self != CommandState::Confirmed
    }

    #[must_use]
    pub fn is_final(self, awaits_feedback: bool) -> bool {
        match self {
            CommandState::Delivered => false,
            CommandState::Executed => !awaits_feedback,
            CommandState::Confirmed | CommandState::Rejected | CommandState::Failed | CommandState::Expired => true,
        }
    }
}

impl CommandResult {
    #[must_use]
    pub fn identity(&self) -> Identity {
        Identity::Result { id: self.id.clone(), state: self.state }
    }
}

impl Command {
    #[must_use]
    pub fn time_left(&self, now: Timestamp) -> Millis {
        self.issued_at.saturating_add(self.ttl).saturating_since(now)
    }

    #[must_use]
    pub fn expired_at(&self, now: Timestamp) -> bool {
        now > self.issued_at.saturating_add(self.ttl)
    }

    #[must_use]
    pub fn area(&self) -> AreaName {
        self.command.area()
    }
}

#[must_use]
pub fn may_publish(edge: &EdgeId, owned: &[AreaName], tag: &TagPath) -> bool {
    if tag.is_system() {
        tag.system_owner() == Some(edge.as_str())
    } else {
        tag.in_any(owned)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedVersion {
    pub offered: u32,
    pub oldest: u32,
    pub newest: u32,
}

impl fmt::Display for UnsupportedVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "transport protocol version {} is not supported; this server speaks {}", self.offered, self.oldest)?;
        if self.newest != self.oldest {
            write!(f, " to {}", self.newest)?;
        }
        if self.offered > self.newest {
            write!(f, " (upgrade the server before its edges)")?;
        }
        Ok(())
    }
}

pub fn negotiate(server_current: u32, offered: u32) -> Result<u32, UnsupportedVersion> {
    let oldest = server_current.saturating_sub(1).max(1);
    if (oldest..=server_current).contains(&offered) {
        Ok(offered)
    } else {
        Err(UnsupportedVersion { offered, oldest, newest: server_current })
    }
}

#[must_use]
pub fn heartbeat_dead(last_heartbeat: Timestamp, now: Timestamp, interval: Millis) -> bool {
    now.saturating_since(last_heartbeat) > interval.saturating_mul(MISSED_HEARTBEATS_UNTIL_DEAD)
}
