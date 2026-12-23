use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_domain::auth::Actor;
use iron_domain::command::{check, hold_value, CommandDef, Recorded, Request, Tracker, OUTCOME_UNKNOWN};
use iron_domain::path::CommandPath;
use iron_domain::report::quoted;
use iron_domain::rule::{NamedRule, RulePath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Command, CommandResult, CommandState, Issuer};
use iron_domain::{Sample, Value};
use iron_transport::{Clock, CommandSender, Mark, MARK_LIFETIME};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::journal::{Entry, Event, Journal, JournalError, ManualChange, NewCommand};
use crate::request::{ManualRequest, SubmitRequest};

pub const TICK: Duration = Duration::from_millis(100);
pub const RECENT: usize = 50;
pub const SUBMISSION_QUEUE: usize = 32;
pub const MANUAL: &str = "manual";
pub const DEADLINE_DETAIL: &str = "no final result by the deadline (TTL plus the grace window, plus feedback_timeout when the command awaits feedback); the write may or may not have happened — check the process before issuing it again";
pub const CORRECTION_DETAIL: &str = "this result arrived after the outcome was recorded; it corrects the record — check the process";

#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub def: CommandDef,
    pub grace: Millis,
    pub unit: Option<String>,
    pub description: Option<String>,
    pub protection: Option<String>,
    pub rules: Vec<NamedRule>,
}

impl Definition {
    #[must_use]
    pub fn new(def: CommandDef, grace: Millis) -> Definition {
        Definition { def, grace, unit: None, description: None, protection: None, rules: Vec::new() }
    }
}

pub type FeedbackSource = Arc<dyn Fn(&str) -> Option<Sample> + Send + Sync>;
pub type CorrectionNotice = Arc<dyn Fn(&Entry) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub config_hash: String,
    pub retention: Millis,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Submitted {
    Issued(Entry),
    Duplicate(Entry),
    Refused { code: String, message: String, entry: Entry },
    Unknown(Entry),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManualError {
    UnknownScope,
    Late,
    Journal(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SubmitError {
    RequestReused(Box<Entry>),
    Late,
    Superseded { restarted: bool },
    Journal(String),
    OutcomeUnknown { request_id: String, id: Option<String> },
    Stopped,
}

struct Submission {
    request: SubmitRequest,
    actor: Actor,
    answer: oneshot::Sender<Result<Submitted, SubmitError>>,
}

pub type Shared = Arc<Mutex<Journal>>;
pub type InManual = Arc<Mutex<BTreeMap<String, ManualChange>>>;

#[derive(Clone)]
pub struct Commander {
    submissions: mpsc::Sender<Submission>,
    journal: Shared,
    definitions: Arc<BTreeMap<CommandPath, Definition>>,
    in_manual: InManual,
    clock: Arc<dyn Clock>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn late(mark: Option<&String>, clock: &dyn Clock) -> bool {
    mark.is_some_and(|heard| !Mark::now(clock).accepts(heard))
}

#[must_use]
pub fn why_late() -> String {
    format!(
        "it carries the server's time as the sender last heard it, and that is more than {} s old, or the server or its clock was restarted or set since",
        MARK_LIFETIME.as_ms() / 1000
    )
}

fn held_by(in_manual: &InManual, rule: &RulePath) -> Option<String> {
    let in_manual = locked(in_manual);
    rule.held_by(&|scope| in_manual.contains_key(scope))
}

async fn blocking<T: Send + 'static>(journal: &Shared, f: impl FnOnce(&mut Journal) -> T + Send + 'static) -> Result<T, String> {
    let journal = journal.clone();
    tokio::task::spawn_blocking(move || f(&mut locked(&journal))).await.map_err(|e| format!("the command journal task failed: {e}"))
}

impl Commander {
    pub async fn submit(&self, request: SubmitRequest, actor: Actor) -> Result<Submitted, SubmitError> {
        let (answer, answered) = oneshot::channel();
        let request_id = request.request_id.clone();
        self.submissions.send(Submission { request, actor, answer }).await.map_err(|_| SubmitError::Stopped)?;
        answered.await.unwrap_or(Err(SubmitError::OutcomeUnknown { request_id, id: None }))
    }

    pub async fn recent(&self, limit: usize) -> Result<Vec<Entry>, String> {
        blocking(&self.journal, move |j| j.recent(limit).map_err(|e| e.to_string())).await?
    }

    pub async fn entry(&self, id: &str) -> Result<Option<Entry>, String> {
        let id = id.to_string();
        blocking(&self.journal, move |j| j.entry(&id).map_err(|e| e.to_string())).await?
    }

    pub async fn requested(&self, request_id: &str) -> Result<Option<Entry>, String> {
        let request_id = request_id.to_string();
        blocking(&self.journal, move |j| j.by_request(&request_id).map_err(|e| e.to_string())).await?
    }

    #[must_use]
    pub fn mark(&self) -> String {
        Mark::now(&*self.clock).to_string()
    }

    pub async fn latest_since_manual(&self, rule: RulePath) -> Result<Option<Entry>, String> {
        blocking(&self.journal, move |j| j.latest_since_manual(&rule).map_err(|e| e.to_string())).await?
    }

    #[must_use]
    pub fn definitions(&self) -> &BTreeMap<CommandPath, Definition> {
        &self.definitions
    }

    #[must_use]
    pub fn rules(&self) -> Vec<(RulePath, &NamedRule)> {
        self.definitions.iter().flat_map(|(path, d)| d.rules.iter().map(move |r| (RulePath::new(path, &r.name), r))).collect()
    }

    #[must_use]
    pub fn held_by(&self, rule: &RulePath) -> Option<String> {
        held_by(&self.in_manual, rule)
    }

    #[must_use]
    pub fn in_manual(&self) -> Vec<ManualChange> {
        locked(&self.in_manual).values().cloned().collect()
    }

    fn may_change(&self, request: &ManualRequest) -> bool {
        let declared = self.rules().iter().any(|(rule, _)| rule.scopes().contains(&request.scope));
        declared || (!request.manual && locked(&self.in_manual).contains_key(&request.scope))
    }

    pub async fn change_manual(&self, request: ManualRequest, actor: &Actor) -> Result<Vec<ManualChange>, ManualError> {
        if late(request.mark.as_ref(), &*self.clock) {
            return Err(ManualError::Late);
        }
        if !self.may_change(&request) {
            return Err(ManualError::UnknownScope);
        }
        let change = ManualChange {
            scope: request.scope,
            manual: request.manual,
            identity: actor.identity.clone(),
            role: actor.role.name().to_string(),
            reason: request.reason,
            ts: self.clock.now(),
        };
        let in_manual = self.in_manual.clone();
        let changed = blocking(&self.journal, move |j| {
            j.change_manual(&change)?;
            let mut in_manual = locked(&in_manual);
            if change.manual {
                in_manual.insert(change.scope.clone(), change);
            } else {
                in_manual.remove(&change.scope);
            }
            Ok::<_, JournalError>(in_manual.values().cloned().collect())
        });
        changed.await.map_err(ManualError::Journal)?.map_err(|e| ManualError::Journal(e.to_string()))
    }
}

pub struct Running {
    pub commander: Commander,
    pub recovered: Vec<String>,
    pub task: JoinHandle<()>,
}

pub fn start(
    definitions: BTreeMap<CommandPath, Definition>,
    mut journal: Journal,
    sender: CommandSender,
    clock: Arc<dyn Clock>,
    feedback: FeedbackSource,
    notice: CorrectionNotice,
    settings: Settings,
) -> Result<Running, JournalError> {
    let recovered = journal.recover(clock.now())?;
    let in_manual: InManual = Arc::new(Mutex::new(journal.in_manual()?.into_iter().map(|c| (c.scope.clone(), c)).collect()));
    let journal = Arc::new(Mutex::new(journal));
    let definitions = Arc::new(definitions);
    let (submissions, inbox) = mpsc::channel(SUBMISSION_QUEUE);
    let service = Service {
        definitions: definitions.clone(),
        journal: journal.clone(),
        sender,
        clock: clock.clone(),
        feedback,
        notice,
        settings,
        in_manual: in_manual.clone(),
        trackers: HashMap::new(),
        started: Mark::now(&*clock),
        last_issue: HashMap::new(),
    };
    let task = tokio::spawn(service.run(inbox));
    Ok(Running { commander: Commander { submissions, journal, definitions, in_manual, clock }, recovered, task })
}

struct Service {
    definitions: Arc<BTreeMap<CommandPath, Definition>>,
    journal: Shared,
    sender: CommandSender,
    clock: Arc<dyn Clock>,
    feedback: FeedbackSource,
    notice: CorrectionNotice,
    settings: Settings,
    in_manual: InManual,
    trackers: HashMap<String, Tracker>,
    started: Mark,
    last_issue: HashMap<CommandPath, Mark>,
}

fn event(state: &str, kind: Recorded, reason: Option<String>, observed: Option<Value>, detail: Option<&str>, ts: Timestamp) -> Event {
    Event { state: state.to_string(), kind: kind.name().to_string(), reason, observed, detail: detail.map(str::to_string), ts }
}

fn unjournaled(id: &str, what: &str, error: &str) {
    log::error!(
        "command event not journaled id={} event={what} error={}; the record stays open and is closed as outcome unknown at the next start",
        quoted(id),
        quoted(error)
    );
}

fn same(a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => false,
    }
}

impl Service {
    async fn run(mut self, mut inbox: mpsc::Receiver<Submission>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                submission = inbox.recv() => match submission {
                    Some(Submission { request, actor, answer }) => {
                        let outcome = self.submit(request, &actor).await;
                        let _ = answer.send(outcome);
                    }
                    None => return,
                },
                result = self.sender.next_result() => match result {
                    Some(result) => self.result(result).await,
                    None => return,
                },
                _ = tick.tick() => self.lapse().await,
            }
        }
    }

    async fn journal<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Journal) -> Result<T, JournalError> + Send + 'static,
    ) -> Result<T, String> {
        blocking(&self.journal, move |j| f(j).map_err(|e| e.to_string())).await?
    }

    async fn fetch(&self, id: String) -> Result<Entry, SubmitError> {
        match self.journal(move |j| j.entry(&id)).await {
            Ok(Some(entry)) => Ok(entry),
            Ok(None) => Err(SubmitError::Journal("a journaled command could not be read back".to_string())),
            Err(e) => Err(SubmitError::Journal(e)),
        }
    }

    fn new_command(&self, request: &SubmitRequest, actor: &Actor, now: Timestamp) -> NewCommand {
        NewCommand {
            request_id: request.request_id.clone(),
            command: request.command.clone(),
            value: request.value,
            previous: None,
            issued_at: now,
            ttl: Millis::ZERO,
            deadline: now,
            awaits_feedback: false,
            config_hash: self.settings.config_hash.clone(),
            identity: actor.identity.clone(),
            role: actor.role.name().to_string(),
            confirmed: request.confirmed,
        }
    }

    async fn refuse(&self, new: NewCommand, code: &str, message: &str) -> Result<Entry, SubmitError> {
        let (code, message) = (code.to_string(), message.to_string());
        let id = self.journal(move |j| j.refuse(&new, &code, &message)).await.map_err(SubmitError::Journal)?;
        self.fetch(id).await
    }

    fn last_issue_of(&self, command: &str) -> Option<&Mark> {
        self.last_issue.iter().find(|(path, _)| path.as_str() == command).map(|(_, mark)| mark)
    }

    fn superseded(&self, request: &SubmitRequest) -> bool {
        let last = self.last_issue_of(&request.command).unwrap_or(&self.started);
        let stop = request.value == Value::Bool(false);
        !stop && request.mark.as_ref().is_some_and(|heard| !last.precedes(heard))
    }

    async fn submit(&mut self, request: SubmitRequest, actor: &Actor) -> Result<Submitted, SubmitError> {
        let request_id = request.request_id.clone();
        let used = self.journal(move |j| j.by_request(&request_id)).await.map_err(|e| {
            log::error!(
                "the journal cannot tell whether a request was used request_id={} error={}",
                quoted(&request.request_id),
                quoted(&e)
            );
            SubmitError::OutcomeUnknown { request_id: request.request_id.clone(), id: None }
        })?;
        if let Some(entry) = used {
            let held = self.definitions.get(request.command.as_str()).and_then(|d| hold_value(d.def.ty, request.value).ok());
            if entry.request.command == request.command && same(entry.request.value, held.unwrap_or(request.value)) {
                return Ok(Submitted::Duplicate(entry));
            }
            return Err(SubmitError::RequestReused(Box::new(entry)));
        }
        if late(request.mark.as_ref(), &*self.clock) {
            log::warn!("late request refused, nothing sent request_id={}", quoted(&request.request_id));
            return Err(SubmitError::Late);
        }
        if self.superseded(&request) {
            log::warn!("request older than the last issue of its command refused, nothing sent request_id={}", quoted(&request.request_id));
            return Err(SubmitError::Superseded { restarted: self.last_issue_of(&request.command).is_none() });
        }
        let now = self.clock.now();
        let mut new = self.new_command(&request, actor, now);
        let found = self.definitions.get_key_value(request.command.as_str()).map(|(path, d)| (path.clone(), d.clone()));
        let Some((path, definition)) = found else {
            let message = format!("the command {} does not exist in the running configuration", request.command);
            let entry = self.refuse(new, "unknown_command", &message).await?;
            return Ok(Submitted::Unknown(entry));
        };
        if let Some((rule, scope)) = RulePath::of_identity(&actor.identity).and_then(|r| held_by(&self.in_manual, &r).map(|s| (r, s))) {
            let message = format!("the rule {rule} sends nothing while {scope} is in manual");
            let entry = self.refuse(new, MANUAL, &message).await?;
            return Ok(Submitted::Refused { code: MANUAL.to_string(), message, entry });
        }
        let def = &definition.def;
        let name = request.command.clone();
        let cooldown_since = self.journal(move |j| j.cooldown_since(&name)).await.map_err(SubmitError::Journal)?;
        let feedback = def.feedback_tag.as_ref().and_then(|tag| (self.feedback)(tag.as_str()));
        new.previous = feedback.map(|s| s.value);
        let checked =
            check(def, &Request { value: request.value, role: actor.role, confirmed: request.confirmed, feedback, cooldown_since, now });
        let value = match checked {
            Ok(value) => value,
            Err(refusal) => {
                let (code, message) = (refusal.code().to_string(), refusal.to_string());
                let entry = self.refuse(new, &code, &message).await?;
                return Ok(Submitted::Refused { code, message, entry });
            }
        };
        new.value = value;
        new.ttl = def.ttl;
        new.awaits_feedback = def.awaits_feedback();
        new.deadline = now.saturating_add(def.window(definition.grace));
        let issued = new.clone();
        let id = self.journal(move |j| j.issue(&issued)).await.map_err(SubmitError::Journal)?;
        self.last_issue.insert(path.clone(), Mark::now(&*self.clock));
        let envelope = Command {
            id: id.clone(),
            command: path,
            value,
            issued_at: now,
            ttl: def.ttl,
            config_hash: self.settings.config_hash.clone(),
            issuer: Issuer { identity: actor.identity.clone(), role: actor.role.name().to_string() },
            awaits_feedback: def.awaits_feedback(),
        };
        let mut tracker = Tracker::new(def.awaits_feedback(), new.deadline);
        if let Err(undelivered) = self.sender.send(envelope) {
            let result = undelivered.result(self.clock.now());
            self.record(&mut tracker, &id, &result).await;
        }
        self.trackers.insert(id.clone(), tracker);
        match self.fetch(id.clone()).await {
            Ok(entry) => Ok(Submitted::Issued(entry)),
            Err(e) => {
                log::error!("a command was sent and its record cannot be read id={} error={e:?}", quoted(&id));
                Err(SubmitError::OutcomeUnknown { request_id: request.request_id, id: Some(id) })
            }
        }
    }

    async fn record(&self, tracker: &mut Tracker, id: &str, result: &CommandResult) {
        let kind = tracker.record(result.state, result.reason.as_deref());
        self.append(id, result, kind).await;
    }

    async fn append(&self, id: &str, result: &CommandResult, kind: Recorded) {
        let detail = (kind == Recorded::Correction).then_some(CORRECTION_DETAIL);
        let entry = event(result.state.name(), kind, result.reason.clone(), result.observed, detail, self.clock.now());
        let key = id.to_string();
        match self.journal(move |j| j.append(&key, &entry).and_then(|()| j.entry(&key))).await {
            Ok(Some(entry)) if kind == Recorded::Correction => (self.notice)(&entry),
            Ok(_) => {}
            Err(e) => unjournaled(id, result.state.name(), &e),
        }
    }

    async fn result(&mut self, result: CommandResult) {
        if let Some(mut tracker) = self.trackers.remove(&result.id) {
            self.record(&mut tracker, &result.id.clone(), &result).await;
            self.trackers.insert(result.id, tracker);
            return;
        }
        let id = result.id.clone();
        let Ok(Some(entry)) = self.journal(move |j| j.entry(&id)).await else { return };
        let expired = entry.final_event().is_some_and(|e| e.state == CommandState::Expired.name());
        let contradicts = entry.outcome_unknown() || (expired && result.state != CommandState::Expired);
        let kind = if contradicts { Recorded::Correction } else { Recorded::Ignored };
        self.append(&result.id, &result, kind).await;
    }

    async fn lapse(&mut self) {
        let now = self.clock.now();
        let lapsed: Vec<String> = self.trackers.iter_mut().filter_map(|(id, t)| t.lapse(now).then(|| id.clone())).collect();
        for id in lapsed {
            let unknown =
                event(CommandState::Failed.name(), Recorded::Final, Some(OUTCOME_UNKNOWN.to_string()), None, Some(DEADLINE_DETAIL), now);
            let key = id.clone();
            if let Err(e) = self.journal(move |j| j.append(&key, &unknown)).await {
                unjournaled(&id, OUTCOME_UNKNOWN, &e);
            }
        }
        let retention = self.settings.retention;
        self.trackers.retain(|_, t| t.outcome().is_none() || now <= t.deadline().saturating_add(retention));
    }
}
