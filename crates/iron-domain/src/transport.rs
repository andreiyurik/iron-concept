use crate::{Quality, Value};
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_HEARTBEAT_INTERVAL_MS: i64 = 2_000;
pub const MISSED_HEARTBEATS_UNTIL_DEAD: i64 = 3;
pub const SYSTEM_AREA: &str = "_iron";

#[derive(Debug, Clone, PartialEq)]
pub struct SampleMessage {
    pub tag: String,
    pub value: Option<Value>,
    pub quality: Quality,
    pub ts: i64,
    pub clock_suspect: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmTransition {
    Active,
    Rtn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmEvent {
    pub tag: String,
    pub alarm: String,
    pub transition: AlarmTransition,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapMarker {
    pub edge: String,
    pub areas: Vec<String>,
    pub from: i64,
    pub to: i64,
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
    pub command: String,
    pub value: Value,
    pub issued_at: i64,
    pub ttl: i64,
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
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub edge: String,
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
    pub t0: i64,
    pub t1: i64,
    pub t2: i64,
    pub t3: i64,
}

impl HeartbeatExchange {
    #[must_use]
    pub fn clock_offset_ms(&self) -> i64 {
        self.t1.saturating_sub(self.t0).saturating_add(self.t2.saturating_sub(self.t3)).div_euclid(2)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Identity {
    Sample { tag: String, ts: i64 },
    Alarm { tag: String, alarm: String, transition: AlarmTransition, ts: i64 },
    Gap { edge: String, areas: Vec<String>, from: i64, to: i64 },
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
    pub fn sent_by_owner(&self, edge: &str, owned: &[String]) -> bool {
        match self {
            DataMessage::Sample(s) => may_publish(edge, owned, &s.tag),
            DataMessage::Alarm(a) => may_publish(edge, owned, &a.tag),
            DataMessage::Gap(g) => g.edge == edge && g.from <= g.to && !g.areas.is_empty() && g.areas.iter().all(|a| owned.contains(a)),
        }
    }
}

impl CommandState {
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
    pub fn expired_at(&self, now: i64) -> bool {
        now > self.issued_at.saturating_add(self.ttl)
    }

    #[must_use]
    pub fn area(&self) -> &str {
        area(&self.command)
    }
}

#[must_use]
pub fn area(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

#[must_use]
pub fn may_publish(edge: &str, owned: &[String], tag: &str) -> bool {
    let mut segments = tag.split('.');
    match (segments.next(), segments.next()) {
        (Some(SYSTEM_AREA), Some(owner)) => owner == edge && segments.next().is_some(),
        (Some(first), Some(_)) => owned.iter().any(|a| a == first),
        _ => false,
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
pub fn heartbeat_dead(last_heartbeat: i64, now: i64, interval_ms: i64) -> bool {
    now.saturating_sub(last_heartbeat) > interval_ms.saturating_mul(MISSED_HEARTBEATS_UNTIL_DEAD)
}
