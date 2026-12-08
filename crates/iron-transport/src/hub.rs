use crate::Clock;
use iron_domain::transport::{
    heartbeat_dead, negotiate, Command, CommandResult, CommandState, DataMessage, HeartbeatExchange, Hello, UnsupportedVersion, Welcome,
    DEFAULT_HEARTBEAT_INTERVAL_MS, PROTOCOL_VERSION, SYSTEM_AREA,
};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub site: String,
    pub config_hash: String,
    pub ownership: Vec<(String, Vec<String>)>,
    pub protocol_version: u32,
    pub heartbeat_interval_ms: i64,
    pub live_capacity: usize,
    pub replay_capacity: usize,
    pub command_capacity: usize,
    pub outstanding_capacity: usize,
    pub result_retention_ms: i64,
    pub longest_command_window_ms: i64,
}

impl Config {
    #[must_use]
    pub fn new(site: &str, config_hash: &str, ownership: Vec<(String, Vec<String>)>) -> Config {
        Config {
            site: site.to_string(),
            config_hash: config_hash.to_string(),
            ownership,
            protocol_version: PROTOCOL_VERSION,
            heartbeat_interval_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            live_capacity: 4096,
            replay_capacity: 1024,
            command_capacity: 16,
            outstanding_capacity: 1024,
            result_retention_ms: 600_000,
            longest_command_window_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    EdgeListedTwice { edge: String },
    EdgeIdNotSegment { edge: String },
    AreaOwnedTwice { area: String, first: String, second: String },
    ReservedAreaOwned { edge: String },
    NonPositiveHeartbeatInterval { interval_ms: i64 },
    NegativeCommandWindow { window_ms: i64 },
    RetentionTooShort { retention_ms: i64, window_ms: i64 },
    ZeroCapacity,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::EdgeListedTwice { edge } => write!(f, "edge '{edge}' is listed twice; list each edge once with all its areas"),
            ConfigError::EdgeIdNotSegment { edge } => write!(
                f,
                "edge id '{edge}' is not a path segment; use a lowercase letter followed by lowercase letters, digits, or '_', such as edge_01"
            ),
            ConfigError::AreaOwnedTwice { area, first, second } => {
                write!(f, "area '{area}' is owned by both '{first}' and '{second}'; every area has exactly one owning edge")
            }
            ConfigError::ReservedAreaOwned { edge } => {
                write!(f, "edge '{edge}' lists the reserved area '{SYSTEM_AREA}'; every edge publishes its own system tags there")
            }
            ConfigError::NonPositiveHeartbeatInterval { interval_ms } => {
                write!(f, "heartbeat interval {interval_ms} ms is not a positive number of milliseconds")
            }
            ConfigError::NegativeCommandWindow { window_ms } => {
                write!(f, "the longest command window {window_ms} ms is negative")
            }
            ConfigError::RetentionTooShort { retention_ms, window_ms } => write!(
                f,
                "result retention {retention_ms} ms is shorter than the longest command window: TTL plus grace plus feedback_timeout ({window_ms} ms)"
            ),
            ConfigError::ZeroCapacity => write!(f, "channel capacities and the outstanding-command bound must be at least 1"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    Live,
    Replay,
}

#[derive(Debug)]
pub struct Delivery {
    pub edge: String,
    pub session: u64,
    pub seq: u64,
    pub lane: Lane,
    pub message: DataMessage,
    acks: mpsc::UnboundedSender<u64>,
}

impl Delivery {
    pub fn ack(&self) {
        let _ = self.acks.send(self.seq);
    }
}

#[derive(Debug, PartialEq)]
pub enum SendError {
    Full(DataMessage),
    NotOwned(DataMessage),
    SessionEnded(DataMessage),
    Closed(DataMessage),
}

impl SendError {
    #[must_use]
    pub fn into_message(self) -> DataMessage {
        match self {
            SendError::Full(m) | SendError::NotOwned(m) | SendError::SessionEnded(m) | SendError::Closed(m) => m,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum ResultError {
    SessionEnded(CommandResult),
    NotOutstanding(CommandResult),
    StateNotAllowed(CommandResult),
    Closed(CommandResult),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    UnknownEdge { edge: String },
    UnsupportedVersion { edge: String, version: UnsupportedVersion },
    Ended { edge: String },
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::UnknownEdge { edge } => {
                write!(f, "edge '{edge}' is not in this server's configuration; no area is assigned to it in config/deploy.yml")
            }
            SessionError::UnsupportedVersion { edge, version } => write!(f, "edge '{edge}': {version}"),
            SessionError::Ended { edge } => write!(f, "the session of edge '{edge}' has ended; open a new one with a hello"),
        }
    }
}

impl std::error::Error for SessionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndeliveredReason {
    NoOwner,
    EdgeOffline,
    ExecutorOffline,
    EdgeBusy,
    Ttl,
    ConfigMismatch,
}

impl UndeliveredReason {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            UndeliveredReason::NoOwner => "no_owner",
            UndeliveredReason::EdgeOffline => "edge_offline",
            UndeliveredReason::ExecutorOffline => "executor_offline",
            UndeliveredReason::EdgeBusy => "edge_busy",
            UndeliveredReason::Ttl => "ttl",
            UndeliveredReason::ConfigMismatch => "config_mismatch",
        }
    }

    #[must_use]
    pub fn state(self) -> CommandState {
        match self {
            UndeliveredReason::NoOwner | UndeliveredReason::ConfigMismatch => CommandState::Rejected,
            UndeliveredReason::EdgeOffline | UndeliveredReason::ExecutorOffline | UndeliveredReason::EdgeBusy | UndeliveredReason::Ttl => {
                CommandState::Expired
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Undelivered {
    pub command: Box<Command>,
    pub reason: UndeliveredReason,
}

impl Undelivered {
    #[must_use]
    pub fn result(&self, ts: i64) -> CommandResult {
        CommandResult {
            id: self.command.id.clone(),
            state: self.reason.state(),
            observed: None,
            reason: Some(self.reason.code().to_string()),
            ts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStatus {
    Unknown,
    Live { protocol_version: u32, config_matches: bool, accepts_commands: bool },
    Offline,
    Refused(String),
}

#[derive(Default)]
struct HandedOver {
    session_closed: bool,
    executor_closed: bool,
    unreceived: Vec<String>,
}

struct SessionCore {
    edge: String,
    id: u64,
    config_hash: String,
    areas: Vec<String>,
    protocol_version: u32,
    alive: AtomicBool,
    last_heartbeat: AtomicI64,
    offset: Mutex<Option<i64>>,
    next_seq: Mutex<u64>,
    handed: Mutex<HandedOver>,
}

enum Slot {
    Live { core: Arc<SessionCore>, inbox: mpsc::Sender<Command> },
    Ended,
    Refused(String),
}

struct Outstanding {
    issued_at: i64,
    awaits_feedback: bool,
    accepted: HashSet<CommandState>,
}

struct Hub {
    config: Config,
    clock: Arc<dyn Clock>,
    live: mpsc::Sender<Delivery>,
    replay: mpsc::Sender<Delivery>,
    results: mpsc::UnboundedSender<CommandResult>,
    slots: Mutex<HashMap<String, Slot>>,
    outstanding: Mutex<HashMap<String, HashMap<String, Outstanding>>>,
    next_session: AtomicU64,
    unknown_hellos: AtomicU64,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    fn now(&self) -> i64 {
        self.clock.now_ms()
    }

    fn areas_of(&self, edge: &str) -> Option<&[String]> {
        self.config.ownership.iter().find(|(e, _)| e == edge).map(|(_, a)| a.as_slice())
    }

    fn owner_of(&self, area: &str) -> Option<&str> {
        self.config.ownership.iter().find(|(_, areas)| areas.iter().any(|a| a == area)).map(|(e, _)| e.as_str())
    }

    fn dead(&self, core: &SessionCore, now: i64) -> bool {
        !core.alive.load(Ordering::SeqCst)
            || heartbeat_dead(core.last_heartbeat.load(Ordering::SeqCst), now, self.config.heartbeat_interval_ms)
    }

    fn close(&self, core: &SessionCore) {
        core.alive.store(false, Ordering::SeqCst);
        let mut handed = locked(&core.handed);
        if handed.session_closed {
            return;
        }
        handed.session_closed = true;
        self.expire(core, &mut handed, UndeliveredReason::EdgeOffline);
    }

    fn settle(&self, core: &SessionCore) {
        let mut handed = locked(&core.handed);
        if handed.executor_closed && !handed.session_closed {
            self.expire(core, &mut handed, UndeliveredReason::ExecutorOffline);
        }
    }

    fn expire(&self, core: &SessionCore, handed: &mut HandedOver, reason: UndeliveredReason) {
        let expired = std::mem::take(&mut handed.unreceived);
        if expired.is_empty() {
            return;
        }
        let mut outstanding = locked(&self.outstanding);
        let entries = outstanding.entry(core.edge.clone()).or_default();
        let ts = self.now();
        for id in expired {
            entries.remove(&id);
            let _ = self.results.send(CommandResult {
                id,
                state: CommandState::Expired,
                observed: None,
                reason: Some(reason.code().to_string()),
                ts,
            });
        }
    }

    fn refresh(&self, slots: &mut HashMap<String, Slot>, edge: &str, now: i64) {
        if let Some(Slot::Live { core, .. }) = slots.get(edge) {
            if self.dead(core, now) {
                self.close(core);
                slots.insert(edge.to_string(), Slot::Ended);
            } else {
                self.settle(core);
            }
        }
    }

    fn sweep(&self) {
        let now = self.now();
        let mut slots = locked(&self.slots);
        let edges: Vec<String> = slots.keys().cloned().collect();
        for edge in edges {
            self.refresh(&mut slots, &edge, now);
        }
    }

    fn end(&self, core: &SessionCore) {
        self.close(core);
        let mut slots = locked(&self.slots);
        if matches!(slots.get(&core.edge), Some(Slot::Live { core: c, .. }) if c.id == core.id) {
            slots.insert(core.edge.clone(), Slot::Ended);
        }
    }

    fn lane(&self, lane: Lane) -> &mpsc::Sender<Delivery> {
        match lane {
            Lane::Live => &self.live,
            Lane::Replay => &self.replay,
        }
    }
}

struct SessionGuard {
    hub: Arc<Hub>,
    core: Arc<SessionCore>,
}

impl SessionGuard {
    fn live(&self) -> bool {
        if !self.hub.dead(&self.core, self.hub.now()) {
            return true;
        }
        self.hub.end(&self.core);
        false
    }

    fn ended(&self) -> SessionError {
        SessionError::Ended { edge: self.core.edge.clone() }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.hub.end(&self.core);
    }
}

pub struct Bus {
    pub data: DataReceiver,
    pub commands: CommandSender,
    pub edges: EdgeConnector,
    pub sessions: Sessions,
}

fn check(config: &Config) -> Result<(), ConfigError> {
    if [config.live_capacity, config.replay_capacity, config.command_capacity, config.outstanding_capacity].contains(&0) {
        return Err(ConfigError::ZeroCapacity);
    }
    if config.heartbeat_interval_ms <= 0 {
        return Err(ConfigError::NonPositiveHeartbeatInterval { interval_ms: config.heartbeat_interval_ms });
    }
    if config.longest_command_window_ms < 0 {
        return Err(ConfigError::NegativeCommandWindow { window_ms: config.longest_command_window_ms });
    }
    if config.result_retention_ms < config.longest_command_window_ms {
        return Err(ConfigError::RetentionTooShort {
            retention_ms: config.result_retention_ms,
            window_ms: config.longest_command_window_ms,
        });
    }
    let mut edges = HashSet::new();
    let mut owners: HashMap<&str, &str> = HashMap::new();
    for (edge, areas) in &config.ownership {
        if !iron_domain::is_path_segment(edge) {
            return Err(ConfigError::EdgeIdNotSegment { edge: edge.clone() });
        }
        if !edges.insert(edge) {
            return Err(ConfigError::EdgeListedTwice { edge: edge.clone() });
        }
        for area in areas {
            if area == SYSTEM_AREA {
                return Err(ConfigError::ReservedAreaOwned { edge: edge.clone() });
            }
            if let Some(first) = owners.insert(area, edge) {
                return Err(ConfigError::AreaOwnedTwice { area: area.clone(), first: first.to_string(), second: edge.clone() });
            }
        }
    }
    Ok(())
}

pub fn in_process(config: Config, clock: Arc<dyn Clock>) -> Result<Bus, ConfigError> {
    check(&config)?;
    let (live_tx, live_rx) = mpsc::channel(config.live_capacity);
    let (replay_tx, replay_rx) = mpsc::channel(config.replay_capacity);
    let (results_tx, results_rx) = mpsc::unbounded_channel();
    let hub = Arc::new(Hub {
        config,
        clock,
        live: live_tx,
        replay: replay_tx,
        results: results_tx,
        slots: Mutex::new(HashMap::new()),
        outstanding: Mutex::new(HashMap::new()),
        next_session: AtomicU64::new(1),
        unknown_hellos: AtomicU64::new(0),
    });
    Ok(Bus {
        data: DataReceiver { live: live_rx, replay: replay_rx },
        commands: CommandSender { hub: hub.clone(), results: results_rx },
        edges: EdgeConnector { hub: hub.clone() },
        sessions: Sessions { hub },
    })
}

pub struct DataReceiver {
    live: mpsc::Receiver<Delivery>,
    replay: mpsc::Receiver<Delivery>,
}

impl DataReceiver {
    pub fn try_recv(&mut self) -> Option<Delivery> {
        self.live.try_recv().ok().or_else(|| self.replay.try_recv().ok())
    }

    pub async fn recv(&mut self) -> Option<Delivery> {
        poll_fn(|cx| {
            let live = self.live.poll_recv(cx);
            if let Poll::Ready(Some(d)) = live {
                return Poll::Ready(Some(d));
            }
            match self.replay.poll_recv(cx) {
                Poll::Ready(Some(d)) => Poll::Ready(Some(d)),
                Poll::Ready(None) if live.is_ready() => Poll::Ready(None),
                _ => Poll::Pending,
            }
        })
        .await
    }
}

pub struct CommandSender {
    hub: Arc<Hub>,
    results: mpsc::UnboundedReceiver<CommandResult>,
}

impl CommandSender {
    pub fn send(&self, command: Command) -> Result<(), Undelivered> {
        let hub = &self.hub;
        let now = hub.now();
        let fail = |command, reason| Err(Undelivered { command: Box::new(command), reason });
        let Some(owner) = hub.owner_of(command.area()) else {
            return fail(command, UndeliveredReason::NoOwner);
        };
        if command.expired_at(now) {
            return fail(command, UndeliveredReason::Ttl);
        }
        let mut slots = locked(&hub.slots);
        hub.refresh(&mut slots, owner, now);
        let Some(Slot::Live { core, inbox }) = slots.get(owner) else {
            return fail(command, UndeliveredReason::EdgeOffline);
        };
        if core.config_hash != command.config_hash {
            return fail(command, UndeliveredReason::ConfigMismatch);
        }
        let mut handed = locked(&core.handed);
        if handed.session_closed {
            return fail(command, UndeliveredReason::EdgeOffline);
        }
        if handed.executor_closed {
            return fail(command, UndeliveredReason::ExecutorOffline);
        }
        let mut outstanding = locked(&hub.outstanding);
        let entries = outstanding.entry(owner.to_string()).or_default();
        let retention = hub.config.result_retention_ms;
        entries.retain(|_, o| now.saturating_sub(o.issued_at) <= retention);
        if entries.len() >= hub.config.outstanding_capacity {
            return fail(command, UndeliveredReason::EdgeBusy);
        }
        let id = command.id.clone();
        let issued_at = command.issued_at;
        let awaits_feedback = command.awaits_feedback;
        match inbox.try_send(command) {
            Ok(()) => {
                handed.unreceived.push(id.clone());
                entries.insert(id, Outstanding { issued_at, awaits_feedback, accepted: HashSet::new() });
                Ok(())
            }
            Err(mpsc::error::TrySendError::Full(command)) => fail(command, UndeliveredReason::EdgeBusy),
            Err(mpsc::error::TrySendError::Closed(command)) => fail(command, UndeliveredReason::EdgeOffline),
        }
    }

    pub fn try_result(&mut self) -> Option<CommandResult> {
        self.hub.sweep();
        self.results.try_recv().ok()
    }

    pub async fn next_result(&mut self) -> Option<CommandResult> {
        self.hub.sweep();
        self.results.recv().await
    }
}

#[derive(Clone)]
pub struct EdgeConnector {
    hub: Arc<Hub>,
}

pub struct EdgeSession {
    pub welcome: Welcome,
    pub data: EdgeData,
    pub heartbeat: Heartbeat,
    pub commands: EdgeCommands,
}

impl EdgeConnector {
    pub fn connect(&self, hello: Hello) -> Result<EdgeSession, SessionError> {
        let hub = &self.hub;
        let Some(areas) = hub.areas_of(&hello.edge) else {
            hub.unknown_hellos.fetch_add(1, Ordering::SeqCst);
            return Err(SessionError::UnknownEdge { edge: hello.edge });
        };
        let protocol_version = match negotiate(hub.config.protocol_version, hello.protocol_version) {
            Ok(v) => v,
            Err(version) => {
                let error = SessionError::UnsupportedVersion { edge: hello.edge.clone(), version };
                let mut slots = locked(&hub.slots);
                hub.refresh(&mut slots, &hello.edge, hub.now());
                if !matches!(slots.get(&hello.edge), Some(Slot::Live { .. })) {
                    slots.insert(hello.edge, Slot::Refused(error.to_string()));
                }
                return Err(error);
            }
        };
        let now = hub.now();
        let core = Arc::new(SessionCore {
            edge: hello.edge.clone(),
            id: hub.next_session.fetch_add(1, Ordering::SeqCst),
            config_hash: hello.config_hash,
            areas: areas.to_vec(),
            protocol_version,
            alive: AtomicBool::new(true),
            last_heartbeat: AtomicI64::new(now),
            offset: Mutex::new(Some(HeartbeatExchange { t0: now, t1: now, t2: now, t3: now }.clock_offset_ms())),
            next_seq: Mutex::new(1),
            handed: Mutex::new(HandedOver::default()),
        });
        let (inbox_tx, inbox_rx) = mpsc::channel(hub.config.command_capacity);
        let (acks_tx, acks_rx) = mpsc::unbounded_channel();
        let previous = locked(&hub.slots).insert(hello.edge, Slot::Live { core: core.clone(), inbox: inbox_tx });
        if let Some(Slot::Live { core: previous, .. }) = previous {
            hub.close(&previous);
        }
        let guard = Arc::new(SessionGuard { hub: hub.clone(), core });
        Ok(EdgeSession {
            welcome: Welcome { site: hub.config.site.clone(), protocol_version, config_hash: hub.config.config_hash.clone() },
            data: EdgeData { guard: guard.clone(), acks: acks_rx, acks_tx },
            heartbeat: Heartbeat { guard: guard.clone() },
            commands: EdgeCommands { guard, inbox: inbox_rx },
        })
    }
}

pub struct EdgeData {
    guard: Arc<SessionGuard>,
    acks: mpsc::UnboundedReceiver<u64>,
    acks_tx: mpsc::UnboundedSender<u64>,
}

impl EdgeData {
    fn admit(&self, message: &DataMessage) -> Result<(), fn(DataMessage) -> SendError> {
        let core = &self.guard.core;
        if !message.sent_by_owner(&core.edge, &core.areas) {
            return Err(SendError::NotOwned);
        }
        if !self.guard.live() {
            return Err(SendError::SessionEnded);
        }
        self.guard.hub.settle(core);
        Ok(())
    }

    fn deliver(&self, permit: mpsc::Permit<'_, Delivery>, lane: Lane, message: DataMessage) -> u64 {
        let core = &self.guard.core;
        let mut next_seq = locked(&core.next_seq);
        let seq = *next_seq;
        *next_seq += 1;
        permit.send(Delivery { edge: core.edge.clone(), session: core.id, seq, lane, message, acks: self.acks_tx.clone() });
        seq
    }

    pub fn try_send(&self, lane: Lane, message: DataMessage) -> Result<u64, SendError> {
        if let Err(refusal) = self.admit(&message) {
            return Err(refusal(message));
        }
        match self.guard.hub.lane(lane).try_reserve() {
            Ok(permit) => Ok(self.deliver(permit, lane, message)),
            Err(mpsc::error::TrySendError::Full(())) => Err(SendError::Full(message)),
            Err(mpsc::error::TrySendError::Closed(())) => Err(SendError::Closed(message)),
        }
    }

    pub async fn send(&self, lane: Lane, message: DataMessage) -> Result<u64, SendError> {
        if let Err(refusal) = self.admit(&message) {
            return Err(refusal(message));
        }
        let Ok(permit) = self.guard.hub.lane(lane).reserve().await else {
            return Err(SendError::Closed(message));
        };
        if !self.guard.live() {
            return Err(SendError::SessionEnded(message));
        }
        Ok(self.deliver(permit, lane, message))
    }

    pub fn try_ack(&mut self) -> Option<u64> {
        self.acks.try_recv().ok()
    }

    pub async fn next_ack(&mut self) -> Option<u64> {
        self.acks.recv().await
    }

    #[must_use]
    pub fn edge(&self) -> &str {
        &self.guard.core.edge
    }

    #[must_use]
    pub fn areas(&self) -> &[String] {
        &self.guard.core.areas
    }
}

pub struct EdgeCommands {
    guard: Arc<SessionGuard>,
    inbox: mpsc::Receiver<Command>,
}

impl EdgeCommands {
    fn admit(&mut self, command: Command) -> Option<Command> {
        if self.guard.live() {
            let mut handed = locked(&self.guard.core.handed);
            if !handed.session_closed {
                handed.unreceived.retain(|id| *id != command.id);
                return Some(command);
            }
        }
        self.inbox.close();
        while self.inbox.try_recv().is_ok() {}
        None
    }

    pub fn try_recv(&mut self) -> Option<Command> {
        let command = self.inbox.try_recv().ok()?;
        self.admit(command)
    }

    pub async fn recv(&mut self) -> Option<Command> {
        let command = self.inbox.recv().await?;
        self.admit(command)
    }

    pub fn send_result(&self, result: CommandResult) -> Result<(), ResultError> {
        if !self.guard.live() {
            return Err(ResultError::SessionEnded(result));
        }
        let hub = &self.guard.hub;
        let now = hub.now();
        let handed = locked(&self.guard.core.handed);
        if handed.unreceived.contains(&result.id) {
            return Err(ResultError::NotOutstanding(result));
        }
        let mut outstanding = locked(&hub.outstanding);
        let Some(entries) = outstanding.get_mut(&self.guard.core.edge) else {
            return Err(ResultError::NotOutstanding(result));
        };
        let Some(entry) = entries.get_mut(&result.id) else {
            return Err(ResultError::NotOutstanding(result));
        };
        if now.saturating_sub(entry.issued_at) > hub.config.result_retention_ms {
            entries.remove(&result.id);
            return Err(ResultError::NotOutstanding(result));
        }
        if !result.state.allowed(entry.awaits_feedback) {
            return Err(ResultError::StateNotAllowed(result));
        }
        if !entry.accepted.insert(result.state) {
            return Ok(());
        }
        if result.state.is_final(entry.awaits_feedback) {
            entries.remove(&result.id);
        }
        drop(handed);
        hub.results.send(result).map_err(|e| ResultError::Closed(e.0))
    }

    #[must_use]
    pub fn clock_offset_ms(&self) -> Option<i64> {
        *locked(&self.guard.core.offset)
    }
}

impl Drop for EdgeCommands {
    fn drop(&mut self) {
        locked(&self.guard.core.handed).executor_closed = true;
    }
}

#[derive(Clone)]
pub struct Heartbeat {
    guard: Arc<SessionGuard>,
}

impl Heartbeat {
    pub fn beat(&self) -> Result<i64, SessionError> {
        let now = self.guard.hub.now();
        if !self.guard.live() {
            return Err(self.guard.ended());
        }
        self.guard.core.last_heartbeat.store(now, Ordering::SeqCst);
        self.guard.hub.settle(&self.guard.core);
        let offset = HeartbeatExchange { t0: now, t1: now, t2: now, t3: now }.clock_offset_ms();
        *locked(&self.guard.core.offset) = Some(offset);
        Ok(offset)
    }
}

#[derive(Clone)]
pub struct Sessions {
    hub: Arc<Hub>,
}

impl Sessions {
    #[must_use]
    pub fn status(&self, edge: &str) -> SessionStatus {
        let mut slots = locked(&self.hub.slots);
        self.hub.refresh(&mut slots, edge, self.hub.now());
        match slots.get(edge) {
            None => SessionStatus::Unknown,
            Some(Slot::Live { core, .. }) => SessionStatus::Live {
                protocol_version: core.protocol_version,
                config_matches: core.config_hash == self.hub.config.config_hash,
                accepts_commands: {
                    let handed = locked(&core.handed);
                    !handed.session_closed && !handed.executor_closed
                },
            },
            Some(Slot::Ended) => SessionStatus::Offline,
            Some(Slot::Refused(diagnostic)) => SessionStatus::Refused(diagnostic.clone()),
        }
    }

    #[must_use]
    pub fn unknown_hellos(&self) -> u64 {
        self.hub.unknown_hellos.load(Ordering::SeqCst)
    }
}
