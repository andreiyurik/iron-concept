use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_config::model::Project;
use iron_config::protocol::{Address, Protocol};
use iron_domain::command::{admit, CommandDef, Execution, READBACK_FAILED, SEEN_IDS_KEPT_FOR_TTLS};
use iron_domain::path::{Alias, CommandPath, TagPath};
use iron_domain::report::{quoted, Throttle, QUIET};
use iron_domain::time::Millis;
use iron_domain::time::Timestamp;
use iron_domain::transport::{Command, CommandResult, CommandState};
use iron_domain::{Sample, TagType, Value};
use iron_drivers::sim::{Actuation, Actuator, Motion};
use iron_drivers::{ReadAgain, Target, WriteHandle};
use iron_transport::{Clock, EdgeCommands, ResultError};
use tokio::sync::{mpsc, watch, Notify};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::config::EdgeConfig;
use crate::plan::Plan;

pub const UNSENT_RESULTS_KEPT: usize = 1024;
pub const SIMULATED_STEP_AT_MOST: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub sample: Sample,
    pub at: Instant,
}

pub type Feedback = BTreeMap<TagPath, Option<Reading>>;

#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub def: CommandDef,
    pub target: Option<Address>,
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
            .map(|(path, c)| (path.clone(), CommandSpec { def: c.def.clone(), target: c.target.device().cloned() }))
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

enum Destination {
    Device { device: String, address: Address, target: Box<dyn Target> },
    Sim { actuator: Actuator, point: Option<usize>, motion: Motion },
}

struct Prepared {
    def: CommandDef,
    read_feedback_again: Vec<ReadAgain>,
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
    pub writers: HashMap<Alias, Box<dyn WriteHandle>>,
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
                errors.push(fail(&format!("only {} targets can be written", Protocol::schemes())));
                continue;
            };
            let (alias, connection) = project.connection_of(target);
            if !plan.connections.iter().any(|c| c.alias == alias) {
                errors.push(fail(&format!("connection '{alias}' has no polled tag on this edge, so it is not open")));
                continue;
            }
            let Some(writer) = wiring.writers.get(&alias) else {
                errors.push(fail(&format!("connection '{alias}' has no write handle")));
                continue;
            };
            let feedback = spec.def.feedback_tag.as_ref().map(|tag| project.addresses_behind(tag.as_str())).unwrap_or_default();
            match writer.target_confirmed_by(target, spec.def.ty, &feedback) {
                Ok(writes) => Destination::Device { device: connection.settings.device(), address: target.clone(), target: writes },
                Err(reason) => {
                    errors.push(fail(&reason));
                    continue;
                }
            }
        };
        let sources = spec.def.feedback_tag.as_ref().map(|tag| project.addresses_behind(tag.as_str())).unwrap_or_default();
        let read_again = |source: &&Address| wiring.writers.get(&project.connection_of(source).0)?.read_again(source);
        let read_feedback_again = sources.iter().filter_map(read_again).collect();
        prepared.insert(path.clone(), Prepared { def: spec.def.clone(), read_feedback_again, destination });
    }
    if errors.is_empty() {
        Ok(prepared)
    } else {
        Err(errors)
    }
}

struct Job {
    command: Command,
    value: Value,
    until: Instant,
}

struct Written {
    command: Command,
    value: Value,
    execution: Execution,
    at: Instant,
}

type Prepareds = Arc<BTreeMap<CommandPath, Prepared>>;

impl Prepared {
    fn address(&self) -> Option<&Address> {
        match &self.destination {
            Destination::Device { address, .. } => Some(address),
            Destination::Sim { .. } => None,
        }
    }
}

#[derive(Default)]
struct Lane {
    waiting: Mutex<VecDeque<Job>>,
    added: Notify,
}

impl Lane {
    fn add(&self, job: Job) {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).push_back(job);
        self.added.notify_one();
    }

    fn add_stop(&self, stop: Job, same_target: impl Fn(&Job) -> bool) -> Vec<Job> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let command = stop.command.command.clone();
        let is_start = |job: &Job| job.command.command == command && job.value == Value::Bool(true);
        let another = |job: &Job| job.command.command != command && same_target(job);
        let after_another = waiting.iter().rposition(another).map_or(0, |i| i + 1);
        let place = waiting.iter().skip(after_another).position(is_start).map(|i| i + after_another);
        let (mut stop, mut superseded) = (Some(stop), Vec::new());
        for (i, job) in std::mem::take(&mut *waiting).into_iter().enumerate() {
            if place == Some(i) {
                waiting.extend(stop.take());
            }
            if is_start(&job) {
                superseded.push(job);
            } else {
                waiting.push_back(job);
            }
        }
        waiting.extend(stop);
        self.added.notify_one();
        superseded
    }

    async fn next(&self) -> Job {
        loop {
            let next = self.waiting.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
            match next {
                Some(job) => return job,
                None => self.added.notified().await,
            }
        }
    }
}

async fn write_in_order(commands: Prepareds, lane: Arc<Lane>, written: mpsc::UnboundedSender<Written>) {
    loop {
        let Job { command, value, until } = lane.next().await;
        let Some(prepared) = commands.get(&command.command) else { continue };
        let execution = write(prepared, value, until).await;
        let _ = written.send(Written { command, value, execution, at: Instant::now() });
        prepared.read_feedback_again.iter().for_each(|read_again| read_again());
    }
}

struct Writers {
    commands: Prepareds,
    lanes: HashMap<Option<String>, Arc<Lane>>,
    tasks: JoinSet<()>,
    done: mpsc::UnboundedSender<Written>,
}

impl Writers {
    fn write(&mut self, job: Job) {
        let prepared = |command: &Command| self.commands.get(&command.command);
        let device = match prepared(&job.command).map(|p| &p.destination) {
            Some(Destination::Device { device, .. }) => Some(device.clone()),
            Some(Destination::Sim { .. }) | None => None,
        };
        let lane = self.lanes.entry(device).or_insert_with(|| {
            let lane = Arc::new(Lane::default());
            self.tasks.spawn(write_in_order(Arc::clone(&self.commands), Arc::clone(&lane), self.done.clone()));
            lane
        });
        let target = prepared(&job.command).and_then(Prepared::address);
        let same_target = |waiting: &Job| target.is_some() && prepared(&waiting.command).and_then(Prepared::address) == target;
        if job.value != Value::Bool(false) {
            return lane.add(job);
        }
        for Job { command, value, .. } in lane.add_stop(job, same_target) {
            let _ = self.done.send(Written { command, value, execution: Execution::Superseded, at: Instant::now() });
        }
    }

    async fn a_writer_ended(&mut self) {
        if self.tasks.join_next().await.is_none() {
            std::future::pending::<()>().await;
        }
    }
}

struct Awaiting {
    id: String,
    command: CommandPath,
    written: Value,
    written_at: Instant,
    until: Instant,
    unverified: bool,
}

pub(crate) struct Executor {
    clock: Arc<dyn Clock>,
    config_hash: String,
    started_at: Timestamp,
    commands: Prepareds,
    writers: Writers,
    written: mpsc::UnboundedReceiver<Written>,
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
    let prepared = Arc::new(prepare(commands, project, plan, wiring)?);
    let (done, written) = mpsc::unbounded_channel();
    let writers = Writers { commands: Arc::clone(&prepared), lanes: HashMap::new(), tasks: JoinSet::new(), done };
    let started_at = clock.now();
    Ok(Executor {
        clock,
        config_hash: config.config_hash.clone(),
        started_at,
        commands: prepared,
        writers,
        written,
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
                () = self.writers.a_writer_ended() => return,
                Some(written) = self.written.recv() => self.finish(written),
                command = next_command(&mut self.handle) => match command {
                    Some(command) => self.execute(command),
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

    fn execute(&mut self, command: Command) {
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
        let left = server_now.map_or(Millis::ZERO, |server_now| command.time_left(server_now));
        self.writers.write(Job { command, value, until: Instant::now() + left.to_duration() });
    }

    fn finish(&mut self, Written { command, value, execution, at }: Written) {
        let Some(feedback_timeout) = self.commands.get(&command.command).map(|p| p.def.feedback_timeout) else { return };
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
            written_at: at,
            until: at + timeout,
            unverified,
        });
        self.confirm();
    }

    fn observed(&self, command: &CommandPath) -> Option<Sample> {
        let tag = self.commands.get(command)?.def.feedback_tag.as_ref()?;
        self.feedback.borrow().get(tag).copied().flatten().map(|reading| reading.sample)
    }

    fn confirm(&mut self) {
        let mut reached = Vec::new();
        self.awaiting.retain(|a| {
            let Some(prepared) = self.commands.get(&a.command) else { return true };
            let reading = prepared.def.feedback_tag.as_ref().and_then(|tag| self.feedback.borrow().get(tag).copied().flatten());
            let sample = reading.filter(|reading| reading.at >= a.written_at).map(|reading| reading.sample);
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

async fn write(prepared: &Prepared, value: Value, until: Instant) -> Execution {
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
        Destination::Device { target, .. } => target.write(value, until).await,
    }
}
