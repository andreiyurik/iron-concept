use std::fmt;

use crate::auth::Role;
use crate::decode::{encode, ByteOrder, EncodeError};
use crate::path::TagPath;
use crate::time::{Millis, Timestamp};
use crate::transport::{Command, CommandResult, CommandState, MISSED_HEARTBEATS_UNTIL_DEAD};
use crate::{Quality, Sample, TagType, Value};

pub const DEFAULT_TTL: Millis = Millis::from_secs(10);
pub const DEFAULT_FEEDBACK_TIMEOUT: Millis = Millis::from_secs(10);
pub const RESULT_RETENTION: Millis = Millis::from_mins(10);
pub const DEFAULT_REQUIRES_CONFIRM: bool = false;
pub const DEFAULT_ROLE: Role = Role::Operator;
pub const DEFAULT_TOLERANCE_SHARE_OF_LIMITS: f64 = 0.01;
pub const SEEN_IDS_KEPT_FOR_TTLS: i64 = 2;
pub const OUTCOME_UNKNOWN: &str = "outcome_unknown";
pub const EXPIRED_BY_TTL: &str = "ttl";
pub const READBACK_FAILED: &str = "readback_failed";
pub const EXCEPTIONS_THAT_MAY_HAVE_EXECUTED: [u8; 3] = [0x04, 0x05, 0x0B];
pub const ISSUED: &str = "ISSUED";

#[derive(Debug, Clone, PartialEq)]
pub struct CommandDef {
    pub ty: TagType,
    pub requires_role: Role,
    pub requires_confirm: bool,
    pub cooldown: Option<Millis>,
    pub limits: Option<(f64, f64)>,
    pub max_step: Option<f64>,
    pub feedback_tag: Option<TagPath>,
    pub feedback_timeout: Millis,
    pub feedback_tolerance: Option<f64>,
    pub ttl: Millis,
}

impl CommandDef {
    #[must_use]
    pub fn new(ty: TagType) -> CommandDef {
        CommandDef {
            ty,
            requires_role: DEFAULT_ROLE,
            requires_confirm: DEFAULT_REQUIRES_CONFIRM,
            cooldown: None,
            limits: None,
            max_step: None,
            feedback_tag: None,
            feedback_timeout: DEFAULT_FEEDBACK_TIMEOUT,
            feedback_tolerance: None,
            ttl: DEFAULT_TTL,
        }
    }

    #[must_use]
    pub fn cooldown_covers(&self, value: Value) -> bool {
        self.ty != TagType::Bool || value == Value::Bool(true)
    }

    #[must_use]
    pub fn awaits_feedback(&self) -> bool {
        self.feedback_tag.is_some()
    }

    #[must_use]
    pub fn tolerance(&self) -> f64 {
        self.feedback_tolerance
            .unwrap_or_else(|| self.limits.map_or(0.0, |(low, high)| (high - low).abs() * DEFAULT_TOLERANCE_SHARE_OF_LIMITS))
    }

    #[must_use]
    pub fn feedback_reached(&self, written: Value, observed: Option<Sample>) -> bool {
        let Some(sample) = observed.filter(|s| s.quality == Quality::Good) else { return false };
        match (written, sample.value) {
            (Value::Bool(want), Value::Bool(got)) => want == got,
            (Value::Number(want), Value::Number(got)) => (want - got).abs() <= self.tolerance(),
            _ => false,
        }
    }

    #[must_use]
    pub fn window(&self, grace: Millis) -> Millis {
        let feedback = if self.awaits_feedback() { self.feedback_timeout } else { Millis::ZERO };
        self.ttl.saturating_add(grace).saturating_add(feedback)
    }
}

#[must_use]
pub fn grace(heartbeat_interval: Millis, timeout: Millis, retries: u32) -> Millis {
    let attempts = 3_i64.saturating_add(3_i64.saturating_mul(i64::from(retries)));
    heartbeat_interval.saturating_mul(MISSED_HEARTBEATS_UNTIL_DEAD).saturating_add(timeout.saturating_mul(attempts))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    Role { required: Role, actual: Role },
    ConfirmationRequired,
    Cooldown { ty: TagType, remaining: Millis },
    Kind { ty: TagType },
    NotFinite,
    NotWhole { ty: TagType },
    OutOfType { ty: TagType },
    OutOfLimits { low: f64, high: f64 },
    FeedbackUnknown { tag: String },
    MaxStep { from: f64, max_step: f64 },
}

impl Refusal {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Role { .. } => "role",
            Refusal::ConfirmationRequired => "confirmation_required",
            Refusal::Cooldown { .. } => "cooldown",
            Refusal::Kind { .. } => "type",
            Refusal::NotFinite => "not_finite",
            Refusal::NotWhole { .. } => "not_whole",
            Refusal::OutOfType { .. } => "out_of_range",
            Refusal::OutOfLimits { .. } => "out_of_limits",
            Refusal::FeedbackUnknown { .. } => "feedback_unknown",
            Refusal::MaxStep { .. } => "max_step",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Role { required, actual } => {
                write!(f, "this command needs the {} role; the request has {}", required.name(), actual.name())
            }
            Refusal::ConfirmationRequired => write!(f, "this command requires confirmation; send it again with \"confirmed\": true"),
            Refusal::Cooldown { ty: TagType::Bool, remaining } => {
                write!(
                    f,
                    "this command was switched on moments ago; it can be switched on again in {}, and off at any time",
                    remaining.text()
                )
            }
            Refusal::Cooldown { remaining, .. } => {
                write!(f, "this command was issued moments ago; it can be issued again in {}", remaining.text())
            }
            Refusal::Kind { ty } => write!(f, "the value does not fit the command's type {}", ty.name()),
            Refusal::NotFinite => write!(f, "the value must be a finite number"),
            Refusal::NotWhole { ty } => write!(f, "the command's type {} takes whole numbers only", ty.name()),
            Refusal::OutOfType { ty } => write!(f, "the value does not fit in the command's type {}", ty.name()),
            Refusal::OutOfLimits { low, high } => write!(f, "the value is outside the command's limits [{low}, {high}]"),
            Refusal::FeedbackUnknown { tag } => write!(
                f,
                "max_step is measured from the feedback tag {tag}, which has no current GOOD value; check the device before commanding it"
            ),
            Refusal::MaxStep { from, max_step } => {
                write!(f, "the change from the current {from} is larger than max_step {max_step}; move in smaller steps")
            }
        }
    }
}

pub fn hold_value(ty: TagType, value: Value) -> Result<Value, Refusal> {
    match encode(ty, ByteOrder::Abcd, value) {
        Ok(_) => Ok(ty.hold(value)),
        Err(EncodeError::Kind) => Err(Refusal::Kind { ty }),
        Err(EncodeError::NotFinite) => Err(Refusal::NotFinite),
        Err(EncodeError::NotWhole) => Err(Refusal::NotWhole { ty }),
        Err(EncodeError::OutOfRange) => Err(Refusal::OutOfType { ty }),
    }
}

pub fn check_value(def: &CommandDef, value: Value) -> Result<Value, Refusal> {
    let held = hold_value(def.ty, value)?;
    if let (Some((low, high)), Value::Number(n)) = (def.limits, held) {
        if n < low || n > high {
            return Err(Refusal::OutOfLimits { low, high });
        }
    }
    Ok(held)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub value: Value,
    pub role: Role,
    pub confirmed: bool,
    pub feedback: Option<Sample>,
    pub cooldown_since: Option<Timestamp>,
    pub now: Timestamp,
}

pub fn check(def: &CommandDef, request: &Request) -> Result<Value, Refusal> {
    if !request.role.permits(def.requires_role) {
        return Err(Refusal::Role { required: def.requires_role, actual: request.role });
    }
    if def.requires_confirm && !request.confirmed {
        return Err(Refusal::ConfirmationRequired);
    }
    if let (Some(cooldown), Some(last)) = (def.cooldown.filter(|_| def.cooldown_covers(request.value)), request.cooldown_since) {
        let elapsed = request.now.saturating_since(last);
        if elapsed < cooldown {
            return Err(Refusal::Cooldown { ty: def.ty, remaining: cooldown.saturating_sub(elapsed) });
        }
    }
    let held = check_value(def, request.value)?;
    if let (Some(max_step), Value::Number(n)) = (def.max_step, held) {
        let tag = def.feedback_tag.as_ref().map(ToString::to_string).unwrap_or_default();
        let from = match request.feedback {
            Some(Sample { value: Value::Number(from), quality: Quality::Good }) if def.feedback_tag.is_some() => from,
            _ => return Err(Refusal::FeedbackUnknown { tag }),
        };
        if (n - from).abs() > max_step {
            return Err(Refusal::MaxStep { from, max_step });
        }
    }
    Ok(held)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub state: CommandState,
    pub reason: String,
}

impl Refused {
    fn new(state: CommandState, reason: &str) -> Refused {
        Refused { state, reason: reason.to_string() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeCheck<'a> {
    pub server_now: Option<Timestamp>,
    pub config_hash: &'a str,
    pub started_at: Timestamp,
}

pub fn admit(command: &Command, edge: &EdgeCheck<'_>, seen: bool, def: Option<&CommandDef>) -> Result<Value, Refused> {
    if seen || command.issued_at < edge.started_at {
        return Err(Refused::new(CommandState::Rejected, "duplicate"));
    }
    let Some(now) = edge.server_now else { return Err(Refused::new(CommandState::Expired, "no_clock_estimate")) };
    if command.expired_at(now) {
        return Err(Refused::new(CommandState::Expired, EXPIRED_BY_TTL));
    }
    if command.config_hash != edge.config_hash {
        return Err(Refused::new(CommandState::Rejected, "config_mismatch"));
    }
    let Some(def) = def else { return Err(Refused::new(CommandState::Rejected, "unknown_command")) };
    if def.awaits_feedback() != command.awaits_feedback {
        return Err(Refused::new(CommandState::Rejected, "config_mismatch"));
    }
    check_value(def, command.value).map_err(|refusal| Refused::new(CommandState::Rejected, refusal.code()))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Execution {
    ReadBack { observed: Value, matches: bool },
    Exception(u8),
    Refused(&'static str),
    Down,
    Busy,
    LineNoisy,
    Expired,
    Unknown,
    ReadBackFailed,
    Unencodable,
}

#[must_use]
pub fn may_have_happened(reason: Option<&str>) -> bool {
    matches!(reason, Some(OUTCOME_UNKNOWN | READBACK_FAILED))
}

impl Execution {
    #[must_use]
    pub fn state(&self, awaits_feedback: bool) -> CommandState {
        match self {
            Execution::ReadBack { matches: true, .. } => CommandState::Executed,
            Execution::ReadBackFailed if awaits_feedback => CommandState::Executed,
            Execution::Expired => CommandState::Expired,
            _ => CommandState::Failed,
        }
    }

    #[must_use]
    pub fn reason(&self) -> Option<String> {
        Some(match self {
            Execution::ReadBack { matches: true, .. } => return None,
            Execution::ReadBack { matches: false, .. } => "readback_mismatch".to_string(),
            Execution::Exception(code) if EXCEPTIONS_THAT_MAY_HAVE_EXECUTED.contains(code) => OUTCOME_UNKNOWN.to_string(),
            Execution::Exception(code) => format!("exception_{code:02x}"),
            Execution::Refused(status) => format!("refused_{status}"),
            Execution::Down => "connection_down".to_string(),
            Execution::Busy => "write_queue_full".to_string(),
            Execution::LineNoisy => "line_noisy".to_string(),
            Execution::Expired => EXPIRED_BY_TTL.to_string(),
            Execution::Unknown => OUTCOME_UNKNOWN.to_string(),
            Execution::ReadBackFailed => READBACK_FAILED.to_string(),
            Execution::Unencodable => "unencodable".to_string(),
        })
    }

    #[must_use]
    pub fn observed(&self) -> Option<Value> {
        match self {
            Execution::ReadBack { observed, .. } => Some(*observed),
            _ => None,
        }
    }

    #[must_use]
    pub fn result(&self, id: &str, ts: Timestamp, awaits_feedback: bool) -> CommandResult {
        CommandResult { id: id.to_string(), state: self.state(awaits_feedback), observed: self.observed(), reason: self.reason(), ts }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Final {
    pub state: CommandState,
    pub reason: Option<String>,
}

impl Final {
    #[must_use]
    pub fn unknown(&self) -> bool {
        self.state == CommandState::Failed && may_have_happened(self.reason.as_deref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Transition,
    Final,
    Correction,
    Ignored,
}

impl Recorded {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Recorded::Transition => "transition",
            Recorded::Final => "final",
            Recorded::Correction => "correction",
            Recorded::Ignored => "ignored",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracker {
    awaits_feedback: bool,
    deadline: Timestamp,
    seen: Vec<CommandState>,
    outcome: Option<Final>,
}

impl Tracker {
    #[must_use]
    pub fn new(awaits_feedback: bool, deadline: Timestamp) -> Tracker {
        Tracker { awaits_feedback, deadline, seen: Vec::new(), outcome: None }
    }

    #[must_use]
    pub fn outcome(&self) -> Option<&Final> {
        self.outcome.as_ref()
    }

    #[must_use]
    pub fn deadline(&self) -> Timestamp {
        self.deadline
    }

    #[must_use]
    pub fn latest(&self) -> Option<CommandState> {
        self.outcome.as_ref().map(|f| f.state).or_else(|| self.seen.last().copied())
    }

    pub fn record(&mut self, state: CommandState, reason: Option<&str>) -> Recorded {
        match &self.outcome {
            Some(done) if done.unknown() => Recorded::Correction,
            Some(done) if done.state == CommandState::Expired && state != CommandState::Expired => Recorded::Correction,
            Some(_) => Recorded::Ignored,
            None if state.is_final(self.awaits_feedback) => {
                self.outcome = Some(Final { state, reason: reason.map(str::to_string) });
                Recorded::Final
            }
            None if self.seen.contains(&state) => Recorded::Ignored,
            None => {
                self.seen.push(state);
                Recorded::Transition
            }
        }
    }

    pub fn lapse(&mut self, now: Timestamp) -> bool {
        if self.outcome.is_some() || now <= self.deadline {
            return false;
        }
        self.outcome = Some(Final { state: CommandState::Failed, reason: Some(OUTCOME_UNKNOWN.to_string()) });
        true
    }
}
