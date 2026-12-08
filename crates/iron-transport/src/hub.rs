use crate::Clock;
use iron_domain::transport::{
    heartbeat_dead, negotiate, Command, CommandResult, CommandState, DataMessage, HeartbeatExchange, Hello, UnsupportedVersion, Welcome,
    DEFAULT_HEARTBEAT_INTERVAL_MS, PROTOCOL_VERSION,
};
use std::collections::HashMap;
use std::fmt;
use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    AreaOwnedTwice { area: String, first: String, second: String },
    ZeroCapacity,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::AreaOwnedTwice { area, first, second } => {
                write!(f, "area '{area}' is owned by both '{first}' and '{second}'; every area has exactly one owning edge")
            }
            ConfigError::ZeroCapacity => write!(f, "channel capacities must be at least 1"),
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
            UndeliveredReason::EdgeBusy => "edge_busy",
            UndeliveredReason::Ttl => "ttl",
            UndeliveredReason::ConfigMismatch => "config_mismatch",
        }
    }

    #[must_use]
    pub fn state(self) -> CommandState {
        match self {
            UndeliveredReason::NoOwner | UndeliveredReason::ConfigMismatch => CommandState::Rejected,
            UndeliveredReason::EdgeOffline | UndeliveredReason::EdgeBusy | UndeliveredReason::Ttl => CommandState::Expired,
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
    Live { protocol_version: u32, config_matches: bool },
    Offline,
    Refused(String),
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
    next_seq: AtomicU64,
}

enum Slot {
    Live { core: Arc<SessionCore>, inbox: mpsc::Sender<Command> },
    Ended,
    Refused(String),
}

struct Hub {
    config: Config,
    clock: Arc<dyn Clock>,
    live: mpsc::Sender<Delivery>,
    replay: mpsc::Sender<Delivery>,
    results: mpsc::UnboundedSender<CommandResult>,
    slots: Mutex<HashMap<String, Slot>>,
    next_session: AtomicU64,
}

impl Hub {
    fn now(&self) -> i64 {
        self.clock.now_ms()
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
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

    fn refresh(&self, slots: &mut HashMap<String, Slot>, edge: &str, now: i64) {
        if let Some(Slot::Live { core, .. }) = slots.get(edge) {
            if self.dead(core, now) {
                core.alive.store(false, Ordering::SeqCst);
                slots.insert(edge.to_string(), Slot::Ended);
            }
        }
    }

    fn end(&self, core: &SessionCore) {
        core.alive.store(false, Ordering::SeqCst);
        let mut slots = self.slots();
        if matches!(slots.get(&core.edge), Some(Slot::Live { core: c, .. }) if c.id == core.id) {
            slots.insert(core.edge.clone(), Slot::Ended);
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

pub fn in_process(config: Config, clock: Arc<dyn Clock>) -> Result<Bus, ConfigError> {
    if config.live_capacity == 0 || config.replay_capacity == 0 || config.command_capacity == 0 {
        return Err(ConfigError::ZeroCapacity);
    }
    let mut owners: HashMap<&str, &str> = HashMap::new();
    for (edge, areas) in &config.ownership {
        for area in areas {
            if let Some(first) = owners.insert(area, edge) {
                return Err(ConfigError::AreaOwnedTwice { area: area.clone(), first: first.to_string(), second: edge.clone() });
            }
        }
    }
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
        next_session: AtomicU64::new(1),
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
        let mut slots = hub.slots();
        hub.refresh(&mut slots, owner, now);
        let Some(Slot::Live { core, inbox }) = slots.get(owner) else {
            return fail(command, UndeliveredReason::EdgeOffline);
        };
        if core.config_hash != command.config_hash {
            return fail(command, UndeliveredReason::ConfigMismatch);
        }
        match inbox.try_send(command) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(command)) => fail(command, UndeliveredReason::EdgeBusy),
            Err(mpsc::error::TrySendError::Closed(command)) => fail(command, UndeliveredReason::EdgeOffline),
        }
    }

    pub fn try_result(&mut self) -> Option<CommandResult> {
        self.results.try_recv().ok()
    }

    pub async fn next_result(&mut self) -> Option<CommandResult> {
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
    pub commands: EdgeCommands,
    pub heartbeat: Heartbeat,
}

impl EdgeConnector {
    pub fn connect(&self, hello: Hello) -> Result<EdgeSession, SessionError> {
        let hub = &self.hub;
        let refuse = |error: SessionError| {
            let mut slots = hub.slots();
            hub.refresh(&mut slots, &hello.edge, hub.now());
            if !matches!(slots.get(&hello.edge), Some(Slot::Live { .. })) {
                slots.insert(hello.edge.clone(), Slot::Refused(error.to_string()));
            }
            Err(error)
        };
        let Some(areas) = hub.areas_of(&hello.edge) else {
            return refuse(SessionError::UnknownEdge { edge: hello.edge.clone() });
        };
        let protocol_version = match negotiate(hub.config.protocol_version, hello.protocol_version) {
            Ok(v) => v,
            Err(version) => return refuse(SessionError::UnsupportedVersion { edge: hello.edge.clone(), version }),
        };
        let core = Arc::new(SessionCore {
            edge: hello.edge.clone(),
            id: hub.next_session.fetch_add(1, Ordering::SeqCst),
            config_hash: hello.config_hash,
            areas: areas.to_vec(),
            protocol_version,
            alive: AtomicBool::new(true),
            last_heartbeat: AtomicI64::new(hub.now()),
            offset: Mutex::new(None),
            next_seq: AtomicU64::new(1),
        });
        let (inbox_tx, inbox_rx) = mpsc::channel(hub.config.command_capacity);
        let (acks_tx, acks_rx) = mpsc::unbounded_channel();
        if let Some(Slot::Live { core: previous, .. }) = hub.slots().insert(hello.edge, Slot::Live { core: core.clone(), inbox: inbox_tx })
        {
            previous.alive.store(false, Ordering::SeqCst);
        }
        let guard = Arc::new(SessionGuard { hub: hub.clone(), core });
        Ok(EdgeSession {
            welcome: Welcome { site: hub.config.site.clone(), protocol_version, config_hash: hub.config.config_hash.clone() },
            data: EdgeData { guard: guard.clone(), acks: acks_rx, acks_tx },
            commands: EdgeCommands { guard: guard.clone(), inbox: inbox_rx },
            heartbeat: Heartbeat { guard },
        })
    }
}

pub struct EdgeData {
    guard: Arc<SessionGuard>,
    acks: mpsc::UnboundedReceiver<u64>,
    acks_tx: mpsc::UnboundedSender<u64>,
}

impl EdgeData {
    fn admit(&self, lane: Lane, message: DataMessage) -> Result<(&mpsc::Sender<Delivery>, Delivery), SendError> {
        let core = &self.guard.core;
        if !message.sent_by_owner(&core.edge, &core.areas) {
            return Err(SendError::NotOwned(message));
        }
        if !self.guard.live() {
            return Err(SendError::SessionEnded(message));
        }
        let hub = &self.guard.hub;
        let channel = match lane {
            Lane::Live => &hub.live,
            Lane::Replay => &hub.replay,
        };
        let delivery = Delivery {
            edge: core.edge.clone(),
            session: core.id,
            seq: core.next_seq.fetch_add(1, Ordering::SeqCst),
            lane,
            message,
            acks: self.acks_tx.clone(),
        };
        Ok((channel, delivery))
    }

    pub fn try_send(&self, lane: Lane, message: DataMessage) -> Result<u64, SendError> {
        let (channel, delivery) = self.admit(lane, message)?;
        let seq = delivery.seq;
        match channel.try_send(delivery) {
            Ok(()) => Ok(seq),
            Err(mpsc::error::TrySendError::Full(d)) => Err(SendError::Full(d.message)),
            Err(mpsc::error::TrySendError::Closed(d)) => Err(SendError::Closed(d.message)),
        }
    }

    pub async fn send(&self, lane: Lane, message: DataMessage) -> Result<u64, SendError> {
        let (channel, delivery) = self.admit(lane, message)?;
        let seq = delivery.seq;
        channel.send(delivery).await.map(|()| seq).map_err(|e| SendError::Closed(e.0.message))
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
}

pub struct EdgeCommands {
    guard: Arc<SessionGuard>,
    inbox: mpsc::Receiver<Command>,
}

impl EdgeCommands {
    fn admit(&mut self, command: Command) -> Option<Command> {
        if self.guard.live() {
            return Some(command);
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
        self.guard.hub.results.send(result).map_err(|e| ResultError::Closed(e.0))
    }

    #[must_use]
    pub fn clock_offset_ms(&self) -> Option<i64> {
        *self.guard.core.offset.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub struct Heartbeat {
    guard: Arc<SessionGuard>,
}

impl Heartbeat {
    pub fn beat(&self) -> Result<i64, SessionError> {
        let clock = &self.guard.hub.clock;
        let t0 = clock.now_ms();
        if !self.guard.live() {
            return Err(self.guard.ended());
        }
        let t1 = clock.now_ms();
        self.guard.core.last_heartbeat.store(t1, Ordering::SeqCst);
        let t2 = clock.now_ms();
        let t3 = clock.now_ms();
        let offset = HeartbeatExchange { t0, t1, t2, t3 }.clock_offset_ms();
        *self.guard.core.offset.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(offset);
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
        let mut slots = self.hub.slots();
        self.hub.refresh(&mut slots, edge, self.hub.now());
        match slots.get(edge) {
            None => SessionStatus::Unknown,
            Some(Slot::Live { core, .. }) => SessionStatus::Live {
                protocol_version: core.protocol_version,
                config_matches: core.config_hash == self.hub.config.config_hash,
            },
            Some(Slot::Ended) => SessionStatus::Offline,
            Some(Slot::Refused(diagnostic)) => SessionStatus::Refused(diagnostic.clone()),
        }
    }
}
