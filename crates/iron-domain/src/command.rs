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
                write!(f, "this command needs the {} role, and yours is {}", required.name(), actual.name())
            }
            Refusal::ConfirmationRequired => f.write_str("this command must be confirmed before it is sent"),
            Refusal::Cooldown { ty: TagType::Bool, remaining } => write!(
                f,
                "this command was switched on moments ago; wait {} s to switch it on again, it can be switched off at any time",
                whole_seconds(*remaining)
            ),
            Refusal::Cooldown { remaining, .. } => {
                write!(f, "this command was sent moments ago; wait {} s and send it again", whole_seconds(*remaining))
            }
            Refusal::Kind { ty: TagType::Bool } => f.write_str("this command takes On or Off only"),
            Refusal::Kind { .. } => f.write_str("this command takes a number"),
            Refusal::NotFinite => f.write_str("the value must be a plain number"),
            Refusal::NotWhole { .. } => f.write_str("this command takes whole numbers only"),
            Refusal::OutOfType { .. } => f.write_str("the value is too large or too small for the device"),
            Refusal::OutOfLimits { low, high } => write!(f, "the value is outside the limits {low} to {high} of this command"),
            Refusal::FeedbackUnknown { tag } => {
                write!(f, "the largest step allowed is measured from {tag}, and its present value is not known; check the device first")
            }
            Refusal::MaxStep { from, max_step } => {
                write!(f, "the change from the present {from} is larger than the largest step {max_step}; move in smaller steps")
            }
        }
    }
}

fn whole_seconds(wait: Millis) -> i64 {
    wait.as_ms().saturating_add(999) / 1000
}

macro_rules! device_refusals {
    ($($status:ident $name:literal => $sentence:literal,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum DeviceRefusal {
            $($status,)+
        }

        impl DeviceRefusal {
            pub const ALL: &'static [DeviceRefusal] = &[$(DeviceRefusal::$status,)+];

            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(DeviceRefusal::$status => $name,)+
                }
            }

            #[must_use]
            pub fn sentence(self) -> &'static str {
                match self {
                    $(DeviceRefusal::$status => $sentence,)+
                }
            }
        }
    };
}

device_refusals! {
    AccessDenied "access_denied" => "the controller does not permit this write; check that its protection settings allow PUT/GET access",
    AddressOutOfRange "address_out_of_range" => "the controller has nothing at this address; check the address against the data block in the PLC project",
    TypeNotSupported "type_not_supported" => "the controller does not accept this type of value at this address; check the type against the data block in the PLC project",
    ObjectDoesNotExist "object_does_not_exist" => "the controller does not have this data block; check its number, and that the block is downloaded without optimized access",
    NodeIdUnknown "BadNodeIdUnknown" => "the device does not know this node; check the node's address against the device",
    NodeIdInvalid "BadNodeIdInvalid" => "the device does not accept the node's address as valid; check how the address is written",
    AttributeIdInvalid "BadAttributeIdInvalid" => "this node of the device holds no value; check that the address names a variable",
    NotWritable "BadNotWritable" => "the device allows this value to be read only; check the access level of the node in the device",
    WriteNotSupported "BadWriteNotSupported" => "the device does not support this way of writing the value; check in its manual how the node is written",
    UserAccessDenied "BadUserAccessDenied" => "the device does not let the connection's user write this value; check that user's rights in the device",
    TypeMismatch "BadTypeMismatch" => "the device holds another type of value here; check the type of the command against the node",
    OutOfRange "BadOutOfRange" => "the device does not accept a value this large or this small; check the range set in the device",
    SecurityModeInsufficient "BadSecurityModeInsufficient" => "the device accepts this write over a more secure connection only; check the security settings of the connection",
}

fn refused_with_exception(code: &str) -> &'static str {
    match code {
        "01" => "the device does not support this kind of write; check in its manual how this address is written",
        "02" => "the device has no such address to write to; check the address against the device's manual",
        "03" => "the device does not accept this value; check the range the device allows",
        "06" => "the device was busy and did not write; try again in a moment, and check the device if it stays busy",
        "07" => "the device cannot carry out this write; check the state of the device",
        "08" => "the device found an error in its own memory; check the device",
        "0a" => "the gateway has no way to the device; check the settings of the gateway",
        _ => "the device refused the write without a reason known to IRON; check the answer in the details against the device's manual",
    }
}

fn answer_of_the_device(reason: &str) -> Option<&'static str> {
    if let Some(code) = reason.strip_prefix("exception_") {
        return Some(refused_with_exception(code));
    }
    let status = reason.strip_prefix("refused_")?;
    DeviceRefusal::ALL.iter().find(|refusal| refusal.name() == status).map(|refusal| refusal.sentence())
}

#[must_use]
pub fn explain(reason: &str) -> String {
    let known = match reason {
        OUTCOME_UNKNOWN => "the write may or may not have happened, and nothing that came back says which; check the equipment",
        READBACK_FAILED => "the device took the write, but the value could not be read back; check the equipment",
        EXPIRED_BY_TTL => "the command could not be written in time and was dropped",
        "feedback_timeout" => "the device took the write, but the equipment did not reach the new value in time; check the equipment",
        "readback_mismatch" => "the device holds another value than the one written; check the equipment",
        "connection_down" => "there was no connection to the device",
        "write_queue_full" => "too many commands were waiting for the device",
        "superseded" => "a later order of the same command came before this was sent, so it was never sent",
        "line_noisy" => "the line to the device is disturbed; check the cable and its shielding",
        "unencodable" => "the value cannot be written to this device",
        "duplicate" => "this command may have been taken before, so it was not written now; check the equipment before you send a new one",
        "no_clock_estimate" => {
            "the age of the command could not be judged, because the clocks were not compared yet; try again in a moment"
        }
        "config_mismatch" => "the server and the connected part of the site run different configurations",
        "no_owner" => "no part of the site is set up to write to this equipment",
        "edge_offline" => "the part of the site that writes to this equipment is not connected",
        "executor_offline" => "the part of the site that writes to this equipment does not take commands now",
        "edge_busy" => "too many commands were already on their way to this equipment",
        "unknown_command" => "this command does not exist in the running configuration",
        "manual" => "automatic control is switched to manual here, so the rule sent nothing",
        "role" => "the person who sent it may not use this command",
        "confirmation_required" => "the command was not confirmed",
        "cooldown" => "the command had been sent moments before",
        "type" | "not_finite" | "not_whole" | "out_of_range" => "the value does not fit this command",
        "out_of_limits" => "the value is outside the limits of this command",
        "feedback_unknown" => "the present value of the equipment was not known",
        "max_step" => "the change was larger than the largest step allowed",
        _ => "",
    };
    if known.is_empty() {
        return answer_of_the_device(reason).map_or_else(
            || format!("the command was not carried out, for a reason this version has no words for: {reason}"),
            str::to_string,
        );
    }
    known.to_string()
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
    if held == Value::Number(0.0) && value != held {
        return Err(Refusal::OutOfType { ty: def.ty });
    }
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
    Refused(DeviceRefusal),
    Down,
    Busy,
    Superseded,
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
            Execution::Refused(status) => format!("refused_{}", status.name()),
            Execution::Down => "connection_down".to_string(),
            Execution::Busy => "write_queue_full".to_string(),
            Execution::Superseded => "superseded".to_string(),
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
