use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use iron_config::model::{Project, Source};
use iron_domain::command::{admit, CommandDef, Execution, READBACK_FAILED, SEEN_IDS_KEPT_FOR_TTLS};
use iron_domain::decode::{decode, encode, ByteOrder};
use iron_domain::path::{Alias, CommandPath, TagPath};
use iron_domain::report::{quoted, Throttle, QUIET};
use iron_domain::source::Table;
use iron_domain::time::Millis;
use iron_domain::time::Timestamp;
use iron_domain::transport::{Command, CommandResult, CommandState};
use iron_domain::{Sample, TagType, Value};
use iron_drivers::modbus::frame::Reply;
use iron_drivers::modbus::{WriteData, WriteOutcome, Writer};
use iron_drivers::sim::{Actuation, Actuator, Motion};
use iron_transport::{Clock, EdgeCommands, ResultError};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::config::EdgeConfig;
use crate::plan::Plan;

pub const UNSENT_RESULTS_KEPT: usize = 1024;
pub const SIMULATED_STEP_AT_MOST: Duration = Duration::from_secs(1);

pub type Feedback = BTreeMap<TagPath, Option<Sample>>;

#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub def: CommandDef,
    pub target: Option<iron_domain::source::ModbusSource>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Commands {
    pub specs: BTreeMap<CommandPath, CommandSpec>,
    pub simulated: bool,
}

impl Commands {
    #[must_use]
    pub fn from_project(project: &Project, config: &EdgeConfig, simulated: bool) -> Commands {
        let owned = |path: &CommandPath| config.areas.contains(&path.area());
        let specs = project
            .commands
            .iter()
            .filter(|(path, _)| owned(path))
            .map(|(path, c)| {
                let target = match &c.target {
                    Source::Modbus(m) => Some(m.clone()),
                    Source::Sim(_) | Source::Unsupported(_) => None,
                };
                (path.clone(), CommandSpec { def: c.def.clone(), target })
            })
            .collect();
        Commands { specs, simulated }
    }

    #[must_use]
    pub fn feedback_tags(&self) -> Vec<TagPath> {
        let mut tags: Vec<TagPath> = self.specs.values().filter_map(|s| s.def.feedback_tag.clone()).collect();
        tags.sort();
        tags.dedup();
        tags
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    pub command: CommandPath,
    pub message: String,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "command {}: {}", self.command, self.message)
    }
}

enum Encoding {
    Coil,
    Registers { ty: TagType, order: ByteOrder },
}

enum Destination {
    Modbus { writer: Writer, address: u16, encoding: Encoding },
    Sim { actuator: Actuator, point: Option<usize>, motion: Motion },
}

struct Prepared {
    def: CommandDef,
    destination: Destination,
}

fn simulated_motion(def: &CommandDef) -> Motion {
    let half = def.feedback_timeout.to_duration() / 2;
    match (def.ty, def.limits) {
        (TagType::Bool, _) | (_, None) => Motion::Step { after: half.min(SIMULATED_STEP_AT_MOST) },
        (_, Some((low, high))) => {
            let seconds = half.as_secs_f64().max(0.001);
            Motion::Ramp { per_second: (high - low).abs() / seconds }
        }
    }
}

pub(crate) struct Wiring {
    pub writers: HashMap<Alias, Writer>,
    pub actuator: Option<Actuator>,
}

fn prepare(
    commands: &Commands,
    project: &Project,
    plan: &Plan,
    wiring: &Wiring,
) -> Result<BTreeMap<CommandPath, Prepared>, Vec<CommandError>> {
    let mut prepared = BTreeMap::new();
    let mut errors = Vec::new();
    for (path, spec) in &commands.specs {
        let fail = |message: &str| CommandError { command: path.clone(), message: message.to_string() };
        let destination = if commands.simulated {
            let Some(actuator) = wiring.actuator.clone() else {
                errors.push(fail("the simulator is not running"));
                continue;
            };
            let point = spec
                .def
                .feedback_tag
                .as_ref()
                .and_then(|tag| plan.index.get(tag))
                .and_then(|index| plan.sim_tags.iter().position(|t| t == index));
            Destination::Sim { actuator, point, motion: simulated_motion(&spec.def) }
        } else {
            let Some(target) = &spec.target else {
                errors.push(fail("only modbus:// targets can be written"));
                continue;
            };
            let alias =
                project.connections.get_key_value(target.host.as_str()).map_or_else(|| Alias::of_host(&target.host), |(a, _)| a.clone());
            let Some(modbus) = plan.modbus.iter().find(|m| m.config.alias == alias) else {
                errors.push(fail(&format!("connection '{alias}' has no polled tag on this edge, so it is not open")));
                continue;
            };
            let Some(writer) = wiring.writers.get(&alias).cloned() else {
                errors.push(fail(&format!("connection '{alias}' has no write handle")));
                continue;
            };
            let encoding = match target.table {
                Table::Coil => Encoding::Coil,
                Table::Holding => Encoding::Registers { ty: spec.def.ty, order: target.order.unwrap_or(modbus.config.order) },
                Table::Discrete | Table::Input => {
                    errors.push(fail("a discrete input or input register cannot be written"));
                    continue;
                }
            };
            Destination::Modbus { writer, address: target.address, encoding }
        };
        prepared.insert(path.clone(), Prepared { def: spec.def.clone(), destination });
    }
    if errors.is_empty() {
        Ok(prepared)
    } else {
        Err(errors)
    }
}

struct Awaiting {
    id: String,
    command: CommandPath,
    written: Value,
    until: Instant,
    unverified: bool,
}

pub(crate) struct Executor {
    clock: Arc<dyn Clock>,
    config_hash: String,
    started_at: Timestamp,
    commands: BTreeMap<CommandPath, Prepared>,
    seen: HashSet<String>,
    forget: VecDeque<(Timestamp, String)>,
    feedback: watch::Receiver<Feedback>,
    awaiting: Vec<Awaiting>,
    handle: Option<EdgeCommands>,
    unsent: VecDeque<CommandResult>,
    refusals: Throttle<&'static str>,
}

pub(crate) fn plan_executor(
    commands: &Commands,
    project: &Project,
    plan: &Plan,
    wiring: &Wiring,
    config: &EdgeConfig,
    clock: Arc<dyn Clock>,
    feedback: watch::Receiver<Feedback>,
) -> Result<Executor, Vec<CommandError>> {
    let prepared = prepare(commands, project, plan, wiring)?;
    let started_at = clock.now();
    Ok(Executor {
        clock,
        config_hash: config.config_hash.clone(),
        started_at,
        commands: prepared,
        seen: HashSet::new(),
        forget: VecDeque::new(),
        feedback,
        awaiting: Vec::new(),
        handle: None,
        unsent: VecDeque::new(),
        refusals: Throttle::new(QUIET),
    })
}

async fn next_command(handle: &mut Option<EdgeCommands>) -> Option<Command> {
    match handle {
        Some(h) => h.recv().await,
        None => std::future::pending().await,
    }
}

fn registers_observed(ty: TagType, order: ByteOrder, words: &[u16], written: &[u16]) -> Execution {
    match decode(ty, order, words, None) {
        Ok(observed) => Execution::ReadBack { observed, matches: words == written },
        Err(_) => Execution::ReadBackFailed,
    }
}

impl Executor {
    pub(crate) async fn run(mut self, mut sessions: mpsc::UnboundedReceiver<EdgeCommands>) {
        loop {
            let deadline = self.awaiting.iter().map(|a| a.until).min();
            tokio::select! {
                biased;
                handle = sessions.recv() => match handle {
                    Some(handle) => {
                        self.handle = Some(handle);
                        self.flush();
                    }
                    None => return,
                },
                command = next_command(&mut self.handle) => match command {
                    Some(command) => self.execute(command).await,
                    None => self.handle = None,
                },
                changed = self.feedback.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    self.confirm();
                }
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => self.time_out(),
            }
        }
    }

    fn report(&mut self, result: CommandResult) {
        self.unsent.push_back(result);
        while self.unsent.len() > UNSENT_RESULTS_KEPT {
            self.unsent.pop_front();
        }
        self.flush();
    }

    fn flush(&mut self) {
        let Some(handle) = &self.handle else { return };
        let mut refused = Vec::new();
        while let Some(result) = self.unsent.pop_front() {
            match handle.send_result(result) {
                Err(ResultError::SessionEnded(result) | ResultError::Closed(result)) => {
                    self.unsent.push_front(result);
                    break;
                }
                Err(ResultError::NotOutstanding(result)) => refused.push((result, "not outstanding")),
                Err(ResultError::StateNotAllowed(result)) => refused.push((result, "state not allowed")),
                Ok(()) => {}
            }
        }
        for (result, why) in refused {
            if let Some(admitted) = self.refusals.admit(&why, std::time::Instant::now()) {
                log::warn!(
                    "command result refused by the transport id={} state={} why={}{}",
                    quoted(&result.id),
                    result.state.name(),
                    quoted(why),
                    if admitted.suppressed > 0 { format!(" suppressed={}", admitted.suppressed) } else { String::new() }
                );
            }
        }
    }

    fn result(&self, id: &str, state: CommandState, reason: Option<&str>, observed: Option<Value>) -> CommandResult {
        CommandResult { id: id.to_string(), state, observed, reason: reason.map(str::to_string), ts: self.clock.now() }
    }

    fn remember(&mut self, command: &Command, now: Timestamp) {
        while self.forget.front().is_some_and(|(until, _)| *until < now) {
            if let Some((_, id)) = self.forget.pop_front() {
                self.seen.remove(&id);
            }
        }
        let longest = self.commands.values().map(|p| p.def.ttl).max().unwrap_or(Millis::ZERO).max(command.ttl);
        self.seen.insert(command.id.clone());
        self.forget.push_back((command.issued_at.saturating_add(longest.saturating_mul(SEEN_IDS_KEPT_FOR_TTLS)), command.id.clone()));
    }

    async fn execute(&mut self, command: Command) {
        let now = self.clock.now();
        let offset = self.handle.as_ref().and_then(EdgeCommands::clock_offset);
        let server_now = offset.map(|o| now.saturating_add(o));
        let started = self.started_at.saturating_add(offset.unwrap_or(Millis::ZERO));
        let seen = self.seen.contains(&command.id);
        let def = self.commands.get(&command.command).map(|p| &p.def);
        let check = iron_domain::command::EdgeCheck { server_now, config_hash: &self.config_hash, started_at: started };
        let admitted = admit(&command, &check, seen, def);
        if !seen {
            self.remember(&command, server_now.unwrap_or(now));
        }
        let value = match admitted {
            Ok(value) => value,
            Err(refused) => {
                let result = self.result(&command.id, refused.state, Some(&refused.reason), None);
                self.report(result);
                return;
            }
        };
        let delivered = self.result(&command.id, CommandState::Delivered, None, None);
        self.report(delivered);
        let Some(prepared) = self.commands.get(&command.command) else { return };
        let execution = write(prepared, value).await;
        let feedback_timeout = prepared.def.feedback_timeout;
        let state = execution.state(command.awaits_feedback);
        let result = execution.result(&command.id, self.clock.now(), command.awaits_feedback);
        self.report(result);
        if state != CommandState::Executed || !command.awaits_feedback {
            return;
        }
        let timeout = feedback_timeout.to_duration();
        let unverified = execution == Execution::ReadBackFailed;
        self.awaiting.push(Awaiting {
            id: command.id,
            command: command.command,
            written: value,
            until: Instant::now() + timeout,
            unverified,
        });
        self.confirm();
    }

    fn observed(&self, command: &CommandPath) -> Option<Sample> {
        let tag = self.commands.get(command)?.def.feedback_tag.as_ref()?;
        self.feedback.borrow().get(tag).copied().flatten()
    }

    fn confirm(&mut self) {
        let mut reached = Vec::new();
        self.awaiting.retain(|a| {
            let Some(prepared) = self.commands.get(&a.command) else { return true };
            let sample = prepared.def.feedback_tag.as_ref().and_then(|tag| self.feedback.borrow().get(tag).copied().flatten());
            if prepared.def.feedback_reached(a.written, sample) {
                reached.push((a.id.clone(), sample.map(|s| s.value)));
                false
            } else {
                true
            }
        });
        for (id, observed) in reached {
            let result = self.result(&id, CommandState::Confirmed, None, observed);
            self.report(result);
        }
    }

    fn time_out(&mut self) {
        self.confirm();
        let now = Instant::now();
        let (late, waiting): (Vec<Awaiting>, Vec<Awaiting>) = std::mem::take(&mut self.awaiting).into_iter().partition(|a| a.until <= now);
        self.awaiting = waiting;
        for a in late {
            let observed = self.observed(&a.command).map(|s| s.value);
            let reason = if a.unverified { READBACK_FAILED } else { "feedback_timeout" };
            let result = self.result(&a.id, CommandState::Failed, Some(reason), observed);
            self.report(result);
        }
    }
}

async fn write(prepared: &Prepared, value: Value) -> Execution {
    match &prepared.destination {
        Destination::Sim { actuator, point, motion } => {
            if !actuator.alive() {
                return Execution::Down;
            }
            if let Some(point) = point {
                if !actuator.actuate(Actuation { point: *point, target: value, motion: *motion }) {
                    return Execution::Down;
                }
            }
            Execution::ReadBack { observed: value, matches: true }
        }
        Destination::Modbus { writer, address, encoding } => {
            let data = match (encoding, value) {
                (Encoding::Coil, Value::Bool(on)) => WriteData::Coil(on),
                (Encoding::Registers { ty, order }, v) => match encode(*ty, *order, v) {
                    Ok(words) => WriteData::Registers(words),
                    Err(_) => return Execution::Unencodable,
                },
                (Encoding::Coil, Value::Number(_)) => return Execution::Unencodable,
            };
            let written = data.clone();
            match writer.write(*address, data).await {
                WriteOutcome::ReadBack(Reply::Bits(bits)) => match (written, bits.first()) {
                    (WriteData::Coil(on), Some(got)) => Execution::ReadBack { observed: Value::Bool(*got), matches: on == *got },
                    _ => Execution::ReadBackFailed,
                },
                WriteOutcome::ReadBack(Reply::Registers(words)) => match (written, encoding) {
                    (WriteData::Registers(sent), Encoding::Registers { ty, order }) => registers_observed(*ty, *order, &words, &sent),
                    _ => Execution::ReadBackFailed,
                },
                WriteOutcome::ReadBack(Reply::Exception(_)) | WriteOutcome::ReadBackFailed => Execution::ReadBackFailed,
                WriteOutcome::Exception(code) => Execution::Exception(code),
                WriteOutcome::Down => Execution::Down,
                WriteOutcome::Unknown => Execution::Unknown,
            }
        }
    }
}
