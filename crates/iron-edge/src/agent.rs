use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::transport::{DataMessage, GapMarker, Hello, PROTOCOL_VERSION};
use iron_domain::Value;
use iron_drivers::backoff::Backoff;
use iron_drivers::health::{system_tags, Health};
use iron_drivers::modbus::{self, Connector};
use iron_drivers::{sim, Connection, Event};
use iron_transport::{Clock, EdgeCommands, EdgeConnector, EdgeData, EdgeSession, Heartbeat, Lane, SendError, SessionError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::buffer::{Buffer, Flight, Key};
use crate::config::{EdgeConfig, SYNC_PERIODS_UNTIL_BEHIND, SYSTEM_PERIOD_MS};
use crate::pipeline::Pipeline;
use crate::plan::{ModbusPlan, Plan};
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
    Modbus { connection: String, errors: Vec<modbus::ConfigError> },
    Sim { errors: Vec<sim::ZeroScanRate> },
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Modbus { connection, errors } => write!(f, "connection '{connection}' cannot start: {errors:?}"),
            StartError::Sim { errors } => write!(f, "the simulator cannot start: {errors:?}"),
        }
    }
}

impl std::error::Error for StartError {}

type Start = Box<dyn Fn(mpsc::Sender<Event>) -> Result<Connection, StartError> + Send>;

struct Driver {
    alias: Option<String>,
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

pub struct Running {
    task: JoinHandle<()>,
    shutdown: mpsc::Sender<()>,
    buffer_store: BufferStore,
}

impl Running {
    #[must_use]
    pub fn buffer_store(&self) -> &BufferStore {
        &self.buffer_store
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub fn stop(&self) {
        self.task.abort();
    }

    pub async fn shutdown(mut self) {
        if self.shutdown.send(()).await.is_ok() {
            let _ = (&mut self.task).await;
        }
    }

    pub async fn kill(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn modbus_start<C: Connector + Clone>(plan: &ModbusPlan, connector: C) -> Start {
    let config = plan.config.clone();
    let points = plan.points.clone();
    Box::new(move |events| {
        let backoff = Backoff::for_connection(&config.alias);
        modbus::spawn(config.clone(), points.clone(), connector.clone(), events, backoff)
            .map_err(|errors| StartError::Modbus { connection: config.alias.clone(), errors })
    })
}

fn sim_start(points: Vec<sim::SimPoint>) -> Start {
    Box::new(move |events| sim::spawn(points.clone(), events).map_err(|errors| StartError::Sim { errors }))
}

pub fn start<C, D, U>(
    plan: Plan,
    config: EdgeConfig,
    clock: Arc<dyn Clock>,
    dial: D,
    uplink: U,
    commands: Option<mpsc::UnboundedSender<EdgeCommands>>,
) -> Result<Running, StartError>
where
    C: Connector + Clone,
    D: Fn(&ModbusPlan) -> C,
    U: Uplink,
{
    let (buffer, persistence, buffer_store) = open_buffer(&config, clock.as_ref());
    let (events_tx, events) = mpsc::channel(config.event_capacity.max(1));
    let mut drivers = Vec::new();
    for m in &plan.modbus {
        let start = modbus_start(m, dial(m));
        let connection = start(events_tx.clone())?;
        drivers.push(Driver { alias: Some(m.config.alias.clone()), tags: m.tags.clone(), start, connection, restarts: 0 });
    }
    if !plan.sim.is_empty() {
        let start = sim_start(plan.sim.clone());
        let connection = start(events_tx.clone())?;
        drivers.push(Driver { alias: None, tags: plan.sim_tags.clone(), start, connection, restarts: 0 });
    }
    let (shutdown, shutdown_rx) = mpsc::channel(1);
    let agent = Agent {
        buffer,
        persistence,
        quarantined: matches!(buffer_store, BufferStore::Quarantined(_)),
        unavailable: matches!(buffer_store, BufferStore::Unavailable(_)),
        pipeline: Pipeline::new(plan, config.publish_heartbeat_ms, config.clock_suspect).standing(&config.standing_alarms),
        backoff: Backoff::new(config.reconnect_initial, config.reconnect_cap, iron_domain::sim::seed(&config.edge)),
        config,
        clock,
        uplink: Box::new(uplink),
        commands,
        drivers,
        events_tx,
        live: None,
        sessions: 0,
        refused: 0,
        areas_match: None,
        high_water: None,
        stepped_back: false,
    };
    Ok(Running { task: tokio::spawn(agent.run(events, shutdown_rx)), shutdown, buffer_store })
}

fn downtime(config: &EdgeConfig, recovered: &Recovered, now: i64) -> Option<GapMarker> {
    let covered = recovered.covered_until?;
    let from = covered.saturating_add(1);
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
    let now = clock.now_ms();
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
    let persistence = Persistence { store: Some(store), writing: None, covered: now, healthy, period_ms: config.buffer_sync_ms.max(1) };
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
    covered: i64,
    healthy: bool,
    period_ms: i64,
}

impl Persistence {
    fn persistent(&self, now: i64) -> bool {
        self.healthy && now.saturating_sub(self.covered) <= SYNC_PERIODS_UNTIL_BEHIND.saturating_mul(self.period_ms)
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
    high_water: Option<i64>,
    stepped_back: bool,
}

fn millis(ms: i64) -> Duration {
    Duration::from_millis(u64::try_from(ms).unwrap_or(0).max(1))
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
    fn now_ms(&mut self) -> i64 {
        let now = self.clock.now_ms();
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

    fn wall(&mut self, at: Instant) -> i64 {
        let age = i64::try_from(Instant::now().saturating_duration_since(at).as_millis()).unwrap_or(i64::MAX);
        self.now_ms().saturating_sub(age)
    }

    async fn run(mut self, mut events: mpsc::Receiver<Event>, mut shutdown: mpsc::Receiver<()>) {
        let names: HashMap<String, usize> =
            self.drivers.iter().enumerate().map(|(i, d)| (d.alias.clone().unwrap_or_else(|| sim::CONNECTION.to_string()), i)).collect();
        let origin = Instant::now();
        let system_period = millis(SYSTEM_PERIOD_MS);
        let heartbeat_period = millis(self.config.session_heartbeat_ms);
        let mut next_system = origin;
        let sync_period = self.persistence.as_ref().map_or(Duration::from_secs(86_400), |p| millis(p.period_ms));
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
                    self.sync(false);
                }
                done = written(&mut self.persistence) => self.written(done),
                () = shutdown_requested(&mut shutdown) => {
                    self.flush().await;
                    return;
                }
            }
        }
    }

    fn sync(&mut self, clean: bool) {
        let now = self.clock.now_ms();
        let Some(persistence) = &mut self.persistence else { return };
        let Some(store) = persistence.store.take() else { return };
        let batch =
            Batch { changes: self.buffer.take_changes(), pending_gap: self.buffer.pending_gap().cloned(), covered_until: now, clean };
        persistence.writing = Some(write_off_loop(store, batch));
    }

    fn written(&mut self, done: Result<Written, tokio::task::JoinError>) {
        let Some(persistence) = &mut self.persistence else { return };
        persistence.writing = None;
        let Ok(Written { store, batch, result }) = done else {
            self.persistence = None;
            self.unavailable = true;
            self.buffer.stop_tracking();
            return;
        };
        persistence.store = Some(store);
        persistence.healthy = result.is_ok();
        if persistence.healthy {
            persistence.covered = batch.covered_until;
        } else {
            self.buffer.restore_changes(batch.changes);
        }
    }

    async fn flush(&mut self) {
        if let Some(done) = written_now(&mut self.persistence).await {
            self.written(done);
        }
        self.sync(true);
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
                let assigned: BTreeSet<&String> = data.areas().iter().collect();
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
        let Event::Reading { connection, at, outcomes } = event else { return };
        let Some(&driver) = names.get(&*connection) else { return };
        let tags = &self.drivers[driver].tags;
        let outcomes: Vec<(usize, Outcome)> = outcomes.into_iter().filter_map(|(point, o)| Some((*tags.get(point)?, o))).collect();
        let ts = self.wall(at);
        let messages = self.pipeline.batch(ts, &outcomes, self.stepped_back);
        self.publish(messages);
    }

    fn system_tick(&mut self) {
        self.supervise();
        let edge = self.config.edge.clone();
        let mut values: Vec<(String, Value)> = Vec::new();
        for driver in &self.drivers {
            let Some(alias) = &driver.alias else { continue };
            let health: Arc<Health> = driver.connection.health();
            values.extend(system_tags(&edge, alias, &health).into_iter().map(|t| (t.path, t.value)));
        }
        let count = |n: usize| Value::Number(f64::from(u32::try_from(n).unwrap_or(u32::MAX)));
        values.push((format!("_iron.{edge}.link.online"), Value::Bool(self.live.is_some())));
        values.push((format!("_iron.{edge}.buffer.pending"), count(self.buffer.len())));
        values.push((format!("_iron.{edge}.buffer.dropped"), count(usize::try_from(self.buffer.dropped()).unwrap_or(usize::MAX))));
        values.push((format!("_iron.{edge}.link.refused"), count(usize::try_from(self.refused).unwrap_or(usize::MAX))));
        let now = self.clock.now_ms();
        values.push((format!("_iron.{edge}.buffer.persistent"), Value::Bool(self.persistence.as_ref().is_some_and(|p| p.persistent(now)))));
        values.push((format!("_iron.{edge}.buffer.quarantined"), Value::Bool(self.quarantined)));
        values.push((format!("_iron.{edge}.buffer.unavailable"), Value::Bool(self.unavailable)));
        if let Some(matches) = self.areas_match {
            values.push((format!("_iron.{edge}.link.areas_match"), Value::Bool(matches)));
        }
        let ts = self.now_ms();
        let messages = self.pipeline.system(ts, values, self.stepped_back);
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
        let persistence = |healthy, covered| Persistence { store: None, writing: None, covered, healthy, period_ms: 1_000 };
        assert!(persistence(true, 10_000).persistent(13_000));
        assert!(!persistence(true, 10_000).persistent(13_001));
        assert!(!persistence(false, 10_000).persistent(10_000));
    }
}
