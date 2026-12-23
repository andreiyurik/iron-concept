use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use iron_config::model::Project;
use iron_domain::path::{Alias, AreaName, Leaf, TagPath};
use iron_domain::poll::Outcome;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{DataMessage, GapMarker, Hello, PROTOCOL_VERSION};
use iron_domain::{TagValue, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::health::{system_tags, Health};
use iron_drivers::sim::Actuations;
use iron_drivers::{sim, Connection, Event};
use iron_transport::{Clock, EdgeCommands, EdgeConnector, EdgeData, EdgeSession, Heartbeat, Lane, SendError, SessionError};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::buffer::{Buffer, Flight, Key};
use crate::config::{EdgeConfig, ARRIVAL_AFTER_STOP, LONGEST_ARRIVAL, SYNC_PERIODS_UNTIL_BEHIND, SYSTEM_PERIOD};
use crate::executor::{plan_executor, CommandError, Commands, Feedback, Reading, Wiring};

const LINK_ONLINE: Leaf = Leaf::new("link.online");
const LINK_REFUSED: Leaf = Leaf::new("link.refused");
const LINK_AREAS_MATCH: Leaf = Leaf::new("link.areas_match");
const BUFFER_PENDING: Leaf = Leaf::new("buffer.pending");
const BUFFER_DROPPED: Leaf = Leaf::new("buffer.dropped");
const BUFFER_PERSISTENT: Leaf = Leaf::new("buffer.persistent");
const BUFFER_QUARANTINED: Leaf = Leaf::new("buffer.quarantined");
const BUFFER_UNAVAILABLE: Leaf = Leaf::new("buffer.unavailable");
const CLOCK_TRUSTED: Leaf = Leaf::new("clock.trusted");
use crate::pipeline::Pipeline;
use crate::plan::{ConnectionPlan, Plan};
use crate::report::Report;
use crate::store::{Batch, Recovered, Store, StoreError};

pub trait Uplink: Send + Sync + 'static {
    fn connect(&self, hello: Hello) -> Result<EdgeSession, SessionError>;
}

impl Uplink for EdgeConnector {
    fn connect(&self, hello: Hello) -> Result<EdgeSession, SessionError> {
        EdgeConnector::connect(self, hello)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StartError {
    Connection { connection: Alias, reason: String },
    Sim { errors: Vec<sim::ZeroScanRate> },
    Commands { errors: Vec<CommandError> },
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Connection { connection, reason } => write!(f, "connection '{connection}' cannot start: {reason}"),
            StartError::Sim { errors } => write!(f, "the simulator cannot start: {errors:?}"),
            StartError::Commands { errors } => {
                write!(f, "the command executor cannot start: {}", errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
            }
        }
    }
}

impl std::error::Error for StartError {}

type Start = Box<dyn Fn(mpsc::Sender<Event>) -> Result<Connection, StartError> + Send>;

struct Driver {
    alias: Option<Alias>,
    tags: Vec<usize>,
    start: Start,
    connection: Connection,
    restarts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BufferStore {
    Memory,
    Opened,
    Quarantined(std::path::PathBuf),
    Unavailable(String),
}

struct Task(Option<JoinHandle<()>>);

impl Task {
    async fn ended(&mut self) -> Result<(), tokio::task::JoinError> {
        let Some(handle) = &mut self.0 else { return std::future::pending().await };
        let ended = handle.await;
        self.0 = None;
        ended
    }

    fn abort(&self) {
        if let Some(handle) = &self.0 {
            handle.abort();
        }
    }

    async fn cancel(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
            let _ = handle.await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    Drained,
    CutOff,
    Ended(String),
}

pub struct Running {
    task: Task,
    shutdown: mpsc::Sender<()>,
    buffer_store: BufferStore,
    executor: Task,
    _actuations: Option<Actuations>,
}

impl Running {
    #[must_use]
    pub fn buffer_store(&self) -> &BufferStore {
        &self.buffer_store
    }

    async fn ended(&mut self) -> String {
        tokio::select! {
            ended = self.task.ended() => ending("the edge agent", ended),
            ended = self.executor.ended() => ending("the command executor", ended),
        }
    }

    pub async fn run_until<F: Future<Output = ()>>(mut self, stop: F, drain_bound: Duration) -> Stopped {
        tokio::select! {
            () = stop => {}
            reason = self.ended() => {
                self.kill().await;
                return Stopped::Ended(reason);
            }
        }
        if self.shutdown_within(drain_bound).await {
            Stopped::Drained
        } else {
            Stopped::CutOff
        }
    }

    async fn drain(&mut self) {
        if self.shutdown.send(()).await.is_ok() {
            let _ = self.task.ended().await;
        }
    }

    pub async fn shutdown(mut self) {
        self.executor.cancel().await;
        self.drain().await;
    }

    async fn shutdown_within(mut self, bound: Duration) -> bool {
        self.executor.cancel().await;
        let drained = tokio::time::timeout(bound, self.drain()).await.is_ok();
        self.task.cancel().await;
        drained
    }

    pub async fn kill(mut self) {
        self.executor.cancel().await;
        self.task.cancel().await;
    }
}

fn ending(what: &str, ended: Result<(), tokio::task::JoinError>) -> String {
    match ended {
        Ok(()) => format!("{what} ended"),
        Err(e) => format!("{what} ended: {e}"),
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.executor.abort();
        self.task.abort();
    }
}

fn device_start(alias: Alias, driver: Box<dyn iron_drivers::Driver>) -> Start {
    Box::new(move |events| driver.start(events).map_err(|reason| StartError::Connection { connection: alias.clone(), reason }))
}

fn sim_start(points: Vec<sim::SimPoint>, actuations: Option<Actuations>) -> Start {
    Box::new(move |events| {
        let started = match &actuations {
            Some(actuations) => sim::spawn_actuated(points.clone(), events, actuations.clone()),
            None => sim::spawn(points.clone(), events),
        };
        started.map_err(|errors| StartError::Sim { errors })
    })
}

struct Hooks {
    actuations: Option<Actuations>,
    feedback: Option<Watched>,
}

struct Watched {
    tags: Vec<FeedbackTag>,
    sampled: HashMap<usize, (Outcome, Instant)>,
    sender: watch::Sender<Feedback>,
}

struct FeedbackTag {
    index: usize,
    path: TagPath,
    read_from: Vec<usize>,
}

impl Watched {
    fn oldest_sample(&self, tag: &FeedbackTag) -> Option<Instant> {
        tag.read_from.iter().map(|input| self.sampled.get(input).map(|(_, at)| *at)).min().flatten()
    }
}

pub fn start_commanding<D, U>(
    plan: Plan,
    config: EdgeConfig,
    project: &Project,
    commands: &Commands,
    clock: Arc<dyn Clock>,
    dial: D,
    uplink: U,
) -> Result<Running, StartError>
where
    D: Fn(&ConnectionPlan) -> Box<dyn iron_drivers::Driver>,
    U: Uplink,
{
    let devices: Vec<_> = plan.connections.iter().map(&dial).collect();
    let mut writers = HashMap::new();
    if !commands.simulated {
        for (connection, device) in plan.connections.iter().zip(&devices) {
            writers.insert(connection.alias.clone(), device.write_handle());
        }
    }
    let (actuator, actuations) = if commands.simulated {
        let (actuator, actuations) = sim::actuator();
        (Some(actuator), Some(actuations))
    } else {
        (None, None)
    };
    let watched = |path: TagPath| {
        let index = *plan.index.get(&path)?;
        Some(FeedbackTag { index, path, read_from: plan.acquired_behind(index) })
    };
    let tags: Vec<FeedbackTag> = commands.feedback_tags().into_iter().filter_map(watched).collect();
    let (sender, feedback) = watch::channel(tags.iter().map(|tag| (tag.path.clone(), None)).collect::<Feedback>());
    let wiring = Wiring { writers, actuator };
    let executor = plan_executor(commands, project, &plan, &wiring, &config, clock.clone(), feedback)
        .map_err(|errors| StartError::Commands { errors })?;
    let (sink, sessions) = mpsc::unbounded_channel();
    let hooks = Hooks { actuations: actuations.clone(), feedback: Some(Watched { tags, sampled: HashMap::new(), sender }) };
    let mut running = launch(plan, config, clock, devices, uplink, Some(sink), hooks)?;
    running.executor = Task(Some(tokio::spawn(executor.run(sessions))));
    running._actuations = actuations;
    Ok(running)
}

pub fn start<D, U>(
    plan: Plan,
    config: EdgeConfig,
    clock: Arc<dyn Clock>,
    dial: D,
    uplink: U,
    commands: Option<mpsc::UnboundedSender<EdgeCommands>>,
) -> Result<Running, StartError>
where
    D: Fn(&ConnectionPlan) -> Box<dyn iron_drivers::Driver>,
    U: Uplink,
{
    let devices = plan.connections.iter().map(dial).collect();
    launch(plan, config, clock, devices, uplink, commands, Hooks { actuations: None, feedback: None })
}

fn launch<U>(
    plan: Plan,
    config: EdgeConfig,
    clock: Arc<dyn Clock>,
    devices: Vec<Box<dyn iron_drivers::Driver>>,
    uplink: U,
    commands: Option<mpsc::UnboundedSender<EdgeCommands>>,
    mut hooks: Hooks,
) -> Result<Running, StartError>
where
    U: Uplink,
{
    let (buffer, persistence, buffer_store) = open_buffer(&config, clock.as_ref());
    let (events_tx, events) = mpsc::channel(config.event_capacity.max(1));
    let mut drivers = Vec::new();
    for (planned, device) in plan.connections.iter().zip(devices) {
        let start = device_start(planned.alias.clone(), device);
        let connection = start(events_tx.clone())?;
        drivers.push(Driver { alias: Some(planned.alias.clone()), tags: planned.tags.clone(), start, connection, restarts: 0 });
    }
    if !plan.sim.is_empty() {
        let start = sim_start(plan.sim.clone(), hooks.actuations.take());
        let connection = start(events_tx.clone())?;
        drivers.push(Driver { alias: None, tags: plan.sim_tags.clone(), start, connection, restarts: 0 });
    }
    let (shutdown, shutdown_rx) = mpsc::channel(1);
    let report = Report::new(&plan.connections);
    let agent = Agent {
        buffer,
        persistence,
        quarantined: matches!(buffer_store, BufferStore::Quarantined(_)),
        unavailable: matches!(buffer_store, BufferStore::Unavailable(_)),
        pipeline: Pipeline::new(plan, config.publish_heartbeat).journaled(&config.journaled_alarms),
        backoff: Backoff::new(config.reconnect_initial, config.reconnect_cap, iron_domain::sim::seed(config.edge.as_str())),
        config,
        clock,
        uplink: Box::new(uplink),
        commands,
        feedback: hooks.feedback,
        drivers,
        events_tx,
        live: None,
        sessions: 0,
        refused: 0,
        areas_match: None,
        high_water: None,
        stepped_back: false,
        report,
    };
    Ok(Running {
        task: Task(Some(tokio::spawn(agent.run(events, shutdown_rx)))),
        shutdown,
        buffer_store,
        executor: Task(None),
        _actuations: None,
    })
}

fn downtime(config: &EdgeConfig, recovered: &Recovered, now: Timestamp) -> Option<GapMarker> {
    let covered = recovered.covered_until?;
    let from = covered.saturating_add(Millis::ONE);
    (from <= now && !config.areas.is_empty()).then(|| GapMarker {
        edge: config.edge.clone(),
        areas: config.areas.clone(),
        from,
        to: now,
        alarm_events_lost: !recovered.clean,
    })
}

fn open_buffer(config: &EdgeConfig, clock: &dyn Clock) -> (Buffer, Option<Persistence>, BufferStore) {
    let memory = || Buffer::new(&config.edge, config.buffer_capacity);
    let Some(path) = &config.buffer_path else { return (memory(), None, BufferStore::Memory) };
    let now = clock.now();
    let opened = match Store::open(path, now) {
        Ok(opened) => opened,
        Err(e) => return (memory(), None, BufferStore::Unavailable(e.to_string())),
    };
    let status = opened.quarantined.clone().map_or(BufferStore::Opened, BufferStore::Quarantined);
    let gap = downtime(config, &opened.recovered, now);
    let mut buffer = Buffer::recover(&config.edge, config.buffer_capacity, opened.recovered.image, gap);
    let mut store = opened.store;
    let batch = Batch { changes: buffer.take_changes(), pending_gap: buffer.pending_gap().cloned(), covered_until: now, clean: false };
    let result = store.write(&batch);
    let healthy = result.is_ok();
    if !healthy {
        buffer.restore_changes(batch.changes);
    }
    let period = config.buffer_sync.max(Millis::ONE);
    let persistence = Persistence { store: Some(store), writing: None, last_cut: now, committed_cut: now, healthy, period };
    (buffer, Some(persistence), status)
}

struct Written {
    store: Store,
    batch: Batch,
    result: Result<(), StoreError>,
}

struct Persistence {
    store: Option<Store>,
    writing: Option<JoinHandle<Written>>,
    last_cut: Timestamp,
    committed_cut: Timestamp,
    healthy: bool,
    period: Millis,
}

impl Persistence {
    fn persistent(&self, now: Timestamp) -> bool {
        self.healthy && now.saturating_since(self.committed_cut) <= self.period.saturating_mul(SYNC_PERIODS_UNTIL_BEHIND)
    }
}

fn write_off_loop(mut store: Store, batch: Batch) -> JoinHandle<Written> {
    tokio::task::spawn_blocking(move || {
        let result = store.write(&batch);
        Written { store, batch, result }
    })
}

async fn written_now(persistence: &mut Option<Persistence>) -> Option<Result<Written, tokio::task::JoinError>> {
    let handle = persistence.as_mut()?.writing.as_mut()?;
    Some(handle.await)
}

async fn written(persistence: &mut Option<Persistence>) -> Result<Written, tokio::task::JoinError> {
    match written_now(persistence).await {
        Some(done) => done,
        None => std::future::pending().await,
    }
}

async fn shutdown_requested(shutdown: &mut mpsc::Receiver<()>) {
    if shutdown.recv().await.is_none() {
        std::future::pending::<()>().await;
    }
}

struct Live {
    id: u64,
    data: EdgeData,
    heartbeat: Heartbeat,
}

struct Agent {
    config: EdgeConfig,
    clock: Arc<dyn Clock>,
    uplink: Box<dyn Uplink>,
    commands: Option<mpsc::UnboundedSender<EdgeCommands>>,
    feedback: Option<Watched>,
    pipeline: Pipeline,
    buffer: Buffer,
    persistence: Option<Persistence>,
    quarantined: bool,
    unavailable: bool,
    backoff: Backoff,
    drivers: Vec<Driver>,
    events_tx: mpsc::Sender<Event>,
    live: Option<Live>,
    sessions: u64,
    refused: u64,
    areas_match: Option<bool>,
    high_water: Option<Timestamp>,
    stepped_back: bool,
    report: Report,
}

fn period(span: Millis) -> Duration {
    span.max(Millis::ONE).to_duration()
}

fn following(due: Instant, period: Duration, now: Instant) -> Instant {
    let next = due + period;
    if next > now {
        return next;
    }
    let behind = (now - next).as_nanos() / period.as_nanos().max(1) + 1;
    next + Duration::from_nanos(u64::try_from(period.as_nanos().saturating_mul(behind)).unwrap_or(u64::MAX))
}

async fn next_ack(live: &mut Option<Live>) -> Option<u64> {
    match live {
        Some(l) => l.data.next_ack().await,
        None => std::future::pending().await,
    }
}

impl Agent {
    fn now(&mut self) -> Timestamp {
        let now = self.clock.now();
        match self.high_water {
            Some(high) if now < high => self.stepped_back = true,
            Some(high) if now == high => {}
            _ => {
                self.high_water = Some(now);
                self.stepped_back = false;
            }
        }
        now
    }

    fn suspect(&self) -> bool {
        self.stepped_back || self.clock.trusted() == Some(false)
    }

    fn wall(&mut self, at: Instant) -> Timestamp {
        let age = Millis::from_duration(Instant::now().saturating_duration_since(at));
        self.now().saturating_sub(age)
    }

    async fn run(mut self, mut events: mpsc::Receiver<Event>, mut shutdown: mpsc::Receiver<()>) {
        let names: HashMap<String, usize> = self
            .drivers
            .iter()
            .enumerate()
            .map(|(i, d)| (d.alias.as_ref().map_or(sim::CONNECTION, Alias::as_str).to_string(), i))
            .collect();
        let origin = Instant::now();
        let system_period = period(SYSTEM_PERIOD);
        let heartbeat_period = period(self.config.session_heartbeat);
        let mut next_system = origin;
        let sync_period = self.persistence.as_ref().map_or(Duration::from_secs(86_400), |p| period(p.period));
        let mut next_sync = origin + sync_period;
        let mut next_heartbeat = origin + heartbeat_period;
        let mut reconnect_at = Some(origin);
        loop {
            if reconnect_at.is_some_and(|at| at <= Instant::now()) {
                reconnect_at = self.connect();
                next_heartbeat = Instant::now() + heartbeat_period;
            }
            self.replay();
            if self.live.is_none() && reconnect_at.is_none() {
                reconnect_at = Some(Instant::now() + self.backoff.next_delay());
            }
            let reconnect = reconnect_at.unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
            tokio::select! {
                biased;
                event = events.recv() => match event {
                    Some(event) => self.event(event, &names),
                    None => return,
                },
                Some(seq) = next_ack(&mut self.live) => {
                    let session = self.live.as_ref().map_or(0, |l| l.id);
                    self.buffer.ack(Flight { session, seq });
                }
                () = tokio::time::sleep_until(next_heartbeat), if self.live.is_some() => {
                    next_heartbeat = following(next_heartbeat, heartbeat_period, Instant::now());
                    if let Some(live) = &self.live {
                        if live.heartbeat.beat().is_err() {
                            self.end_session();
                        }
                    }
                }
                () = tokio::time::sleep_until(next_system) => {
                    next_system = following(next_system, system_period, Instant::now());
                    self.system_tick();
                }
                () = tokio::time::sleep_until(reconnect), if reconnect_at.is_some() => {}
                () = tokio::time::sleep_until(next_sync), if self.persistence.is_some() => {
                    next_sync = following(next_sync, sync_period, Instant::now());
                    self.sync(None);
                }
                done = written(&mut self.persistence) => self.written(done),
                () = shutdown_requested(&mut shutdown) => {
                    self.report.shutdown();
                    self.flush(&mut events, &names).await;
                    return;
                }
            }
        }
    }

    fn sync(&mut self, stopped_at: Option<Timestamp>) {
        let now = self.clock.now();
        let Some(persistence) = &mut self.persistence else { return };
        let Some(store) = persistence.store.take() else { return };
        persistence.last_cut = now;
        let batch = Batch {
            changes: self.buffer.take_changes(),
            pending_gap: self.buffer.pending_gap().cloned(),
            covered_until: stopped_at.unwrap_or_else(|| now.saturating_sub(LONGEST_ARRIVAL)),
            clean: stopped_at.is_some(),
        };
        persistence.writing = Some(write_off_loop(store, batch));
    }

    fn written(&mut self, done: Result<Written, tokio::task::JoinError>) {
        let Some(persistence) = &mut self.persistence else { return };
        persistence.writing = None;
        let Ok(Written { store, batch, result }) = done else {
            self.report.buffer_lost();
            self.persistence = None;
            self.unavailable = true;
            self.buffer.stop_tracking();
            return;
        };
        persistence.store = Some(store);
        self.report.buffer_written(&result, std::time::Instant::now());
        persistence.healthy = result.is_ok();
        if persistence.healthy {
            persistence.committed_cut = persistence.last_cut;
        } else {
            self.buffer.restore_changes(batch.changes);
        }
    }

    async fn flush(&mut self, events: &mut mpsc::Receiver<Event>, names: &HashMap<String, usize>) {
        let stopped_at = self.clock.now();
        let last_arrival = Instant::now() + ARRIVAL_AFTER_STOP;
        loop {
            let writing = self.persistence.as_ref().is_some_and(|p| p.writing.is_some());
            tokio::select! {
                biased;
                () = tokio::time::sleep_until(last_arrival), if !writing => break,
                done = written(&mut self.persistence), if writing => self.written(done),
                Some(event) = events.recv() => self.event(event, names),
            }
        }
        for _ in 0..events.len() {
            let Ok(event) = events.try_recv() else { break };
            self.event(event, names);
        }
        self.sync(Some(stopped_at));
        if let Some(done) = written_now(&mut self.persistence).await {
            self.written(done);
        }
    }

    fn connect(&mut self) -> Option<Instant> {
        let hello =
            Hello { edge: self.config.edge.clone(), protocol_version: PROTOCOL_VERSION, config_hash: self.config.config_hash.clone() };
        match self.uplink.connect(hello) {
            Ok(session) => {
                self.backoff.reset();
                self.sessions += 1;
                let EdgeSession { data, heartbeat, commands, .. } = session;
                let assigned: BTreeSet<&AreaName> = data.areas().iter().collect();
                self.areas_match = Some(assigned == self.config.areas.iter().collect());
                self.buffer.set_owned(data.areas().to_vec());
                if let Some(sink) = &self.commands {
                    let _ = sink.send(commands);
                }
                self.live = Some(Live { id: self.sessions, data, heartbeat });
                None
            }
            Err(_) => Some(Instant::now() + self.backoff.next_delay()),
        }
    }

    fn end_session(&mut self) {
        if let Some(live) = self.live.take() {
            self.buffer.session_ended(live.id);
        }
    }

    fn event(&mut self, event: Event, names: &HashMap<String, usize>) {
        let now = std::time::Instant::now();
        if let Event::Checkpoint(seen) = &event {
            seen.mark();
            return;
        }
        let Event::Reading { connection, at, sampled, outcomes } = event else {
            let tag = match &event {
                Event::Undecodable { connection, point } => {
                    names.get(&**connection).and_then(|&d| self.drivers[d].tags.get(*point)).map(|&t| &self.pipeline.plan().tags[t].path)
                }
                _ => None,
            };
            self.report.driver_event(&event, tag, now);
            return;
        };
        self.report.reading(&connection, &outcomes, now);
        let Some(&driver) = names.get(&*connection) else { return };
        let tags = &self.drivers[driver].tags;
        let outcomes: Vec<(usize, Outcome)> = outcomes.into_iter().filter_map(|(point, o)| Some((*tags.get(point)?, o))).collect();
        let ts = self.wall(at);
        let messages = self.pipeline.batch(ts, &outcomes, self.suspect());
        self.publish(messages);
        self.watch_feedback(&outcomes, sampled);
    }

    fn watch_feedback(&mut self, outcomes: &[(usize, Outcome)], sampled: Option<Instant>) {
        let Some(watched) = &mut self.feedback else { return };
        for (tag, outcome) in outcomes {
            match (sampled, outcome) {
                (Some(at), Outcome::Value(_) | Outcome::Uncertain(_)) => {
                    watched.sampled.insert(*tag, (*outcome, at));
                }
                _ if watched.sampled.get(tag).is_some_and(|(read, _)| read != outcome) => {
                    watched.sampled.remove(tag);
                }
                _ => {}
            }
        }
        let pipeline = &self.pipeline;
        watched.sender.send_if_modified(|feedback| {
            let mut changed = false;
            for tag in &watched.tags {
                let sample =
                    pipeline.current(tag.index).and_then(|r| r.value.map(|value| iron_domain::Sample { value, quality: r.quality }));
                let reading = sample.zip(watched.oldest_sample(tag)).map(|(sample, at)| Reading { sample, at });
                if feedback.get(&tag.path).copied().flatten() != reading {
                    feedback.insert(tag.path.clone(), reading);
                    changed = true;
                }
            }
            changed
        });
    }

    fn system_tick(&mut self) {
        self.supervise();
        self.report.tick(std::time::Instant::now());
        let edge = self.config.edge.clone();
        let mut values: Vec<TagValue> = Vec::new();
        for driver in &self.drivers {
            let Some(alias) = &driver.alias else { continue };
            let health: Arc<Health> = driver.connection.health();
            values.extend(system_tags(&edge, alias, &health).into_iter().map(|t| TagValue { tag: t.path, value: t.value }));
        }
        let system = TagPath::system(&edge);
        let mut push = |leaf: Leaf, value: Value| values.push(TagValue { tag: system.leaf(leaf), value });
        let count = |n: usize| Value::Number(f64::from(u32::try_from(n).unwrap_or(u32::MAX)));
        push(LINK_ONLINE, Value::Bool(self.live.is_some()));
        push(BUFFER_PENDING, count(self.buffer.len()));
        push(BUFFER_DROPPED, count(usize::try_from(self.buffer.dropped()).unwrap_or(usize::MAX)));
        push(LINK_REFUSED, count(usize::try_from(self.refused).unwrap_or(usize::MAX)));
        let now = self.clock.now();
        push(BUFFER_PERSISTENT, Value::Bool(self.persistence.as_ref().is_some_and(|p| p.persistent(now))));
        push(BUFFER_QUARANTINED, Value::Bool(self.quarantined));
        push(BUFFER_UNAVAILABLE, Value::Bool(self.unavailable));
        if let Some(matches) = self.areas_match {
            push(LINK_AREAS_MATCH, Value::Bool(matches));
        }
        if let Some(trusted) = self.clock.trusted() {
            push(CLOCK_TRUSTED, Value::Bool(trusted));
        }
        let ts = self.now();
        let messages = self.pipeline.system(ts, values, self.suspect());
        self.publish(messages);
    }

    fn supervise(&mut self) {
        for driver in &mut self.drivers {
            if !driver.connection.is_finished() {
                continue;
            }
            if let Ok(connection) = (driver.start)(self.events_tx.clone()) {
                driver.connection = connection;
                driver.restarts = driver.restarts.saturating_add(1);
                let alias = driver.alias.as_ref().map_or(sim::CONNECTION, Alias::as_str);
                self.report.restarted(alias, driver.restarts, std::time::Instant::now());
            }
        }
    }

    fn publish(&mut self, messages: Vec<DataMessage>) {
        for message in messages {
            let Some(id) = self.buffer.push(message) else { continue };
            self.hand_over(Key::Entry(id), Lane::Live);
        }
    }

    fn hand_over(&mut self, key: Key, lane: Lane) -> bool {
        let Some(live) = &self.live else { return false };
        let Some(message) = self.buffer.get(key) else { return false };
        match live.data.try_send(lane, message) {
            Ok(seq) => {
                let session = live.id;
                self.buffer.sent(key, Flight { session, seq });
                true
            }
            Err(SendError::Full(_)) => false,
            Err(SendError::NotOwned(_)) => {
                self.buffer.refuse(key);
                self.refused = self.refused.saturating_add(1);
                true
            }
            Err(SendError::SessionEnded(_) | SendError::Closed(_)) => {
                self.end_session();
                false
            }
        }
    }

    fn replay(&mut self) {
        while self.live.is_some() {
            let Some((key, _)) = self.buffer.next_waiting() else { return };
            if !self.hand_over(key, Lane::Replay) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_edg_024_a_late_tick_skips_to_the_next_future_deadline_instead_of_bursting() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        assert_eq!(following(start, second, start + Duration::from_millis(500)), start + second);
        assert_eq!(following(start, second, start + Duration::from_millis(3500)), start + 4 * second);
        assert_eq!(following(start, second, start + 3 * second), start + 4 * second);
    }

    #[test]
    fn req_edg_030_the_buffer_stops_counting_as_persistent_when_its_store_falls_three_intervals_behind_or_fails() {
        let at = Timestamp::from_epoch_ms;
        let persistence = |healthy, committed_cut| Persistence {
            store: None,
            writing: None,
            last_cut: committed_cut,
            committed_cut,
            healthy,
            period: Millis::from_secs(1),
        };
        assert!(persistence(true, at(10_000)).persistent(at(13_000)));
        assert!(!persistence(true, at(10_000)).persistent(at(13_001)));
        assert!(!persistence(false, at(10_000)).persistent(at(10_000)));
    }

    #[tokio::test]
    async fn req_dep_019_an_executor_that_ends_unasked_is_reported_at_once_without_waiting_for_the_drain() {
        let (shutdown, never_read) = mpsc::channel(1);
        let running = Running {
            task: Task(Some(tokio::spawn(std::future::pending()))),
            shutdown,
            buffer_store: BufferStore::Unavailable("not opened".to_string()),
            executor: Task(Some(tokio::spawn(async {}))),
            _actuations: None,
        };
        let stopped = tokio::time::timeout(Duration::from_secs(1), running.run_until(std::future::pending(), Duration::from_secs(20)))
            .await
            .expect("an unasked end is reported before the drain bound");
        assert_eq!(stopped, Stopped::Ended("the command executor ended".to_string()));
        drop(never_read);
    }
}
