use std::future::Future;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use iron_domain::decode::{decode, ByteOrder};
use iron_domain::poll::{next_due, plan, Block, Limits, Outcome, PlanError, Point};
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::client::Client;
use super::frame::Reply;
use crate::backoff::Backoff;
use crate::health::Health;

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionConfig {
    pub alias: String,
    pub unit: u8,
    pub order: ByteOrder,
    pub timeout: Duration,
    pub retries: u32,
    pub limits: Limits,
}

impl ConnectionConfig {
    #[must_use]
    pub fn new(alias: &str) -> ConnectionConfig {
        ConnectionConfig {
            alias: alias.to_string(),
            unit: 1,
            order: ByteOrder::Abcd,
            timeout: Duration::from_secs(1),
            retries: 1,
            limits: Limits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PointConfig {
    pub table: Table,
    pub address: u16,
    pub bit: Option<u8>,
    pub ty: TagType,
    pub order: Option<ByteOrder>,
    pub scan_rate: Duration,
}

impl PointConfig {
    fn bits(&self) -> bool {
        matches!(self.table, Table::Coil | Table::Discrete)
    }

    fn width(&self) -> u16 {
        if self.bits() {
            1
        } else {
            u16::try_from(self.ty.register_count()).unwrap_or(u16::MAX)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigError {
    Plan(PlanError),
    BitTableNeedsBool { point: usize },
    BitNeedsBool { point: usize },
    ZeroScanRate { point: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Reading { connection: Arc<str>, at: SystemTime, outcomes: Vec<(usize, Outcome)> },
    Exception { connection: Arc<str>, table: Table, start: u16, count: u16, code: u8 },
}

pub trait Connector: Send + Sync + 'static {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    fn connect(&self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tcp {
    pub host: String,
    pub port: u16,
}

impl Connector for Tcp {
    type Stream = TcpStream;

    fn connect(&self) -> impl Future<Output = io::Result<TcpStream>> + Send {
        let target = (self.host.clone(), self.port);
        async move {
            let stream = TcpStream::connect(target).await?;
            stream.set_nodelay(true)?;
            Ok(stream)
        }
    }
}

pub struct Connection {
    health: Arc<Health>,
    task: JoinHandle<()>,
}

impl Connection {
    #[must_use]
    pub fn health(&self) -> Arc<Health> {
        Arc::clone(&self.health)
    }

    pub fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Group {
    period: Duration,
    members: Vec<usize>,
}

struct Shared {
    alias: Arc<str>,
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    groups: Vec<Group>,
    alone: Mutex<Vec<bool>>,
    health: Arc<Health>,
    events: mpsc::Sender<Event>,
}

enum End {
    ConnectFailed,
    Failed,
    Closed,
}

pub fn spawn<C: Connector>(
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    connector: C,
    events: mpsc::Sender<Event>,
    backoff: Backoff,
) -> Result<Connection, Vec<ConfigError>> {
    let groups = check(&config, &points)?;
    let health = Arc::new(Health::default());
    let shared = Arc::new(Shared {
        alias: Arc::from(config.alias.as_str()),
        alone: Mutex::new(vec![false; points.len()]),
        config,
        points,
        groups,
        health: Arc::clone(&health),
        events,
    });
    let task = tokio::spawn(supervise(shared, Arc::new(connector), backoff));
    Ok(Connection { health, task })
}

fn check(config: &ConnectionConfig, points: &[PointConfig]) -> Result<Vec<Group>, Vec<ConfigError>> {
    let mut errors = Vec::new();
    for (i, p) in points.iter().enumerate() {
        if p.bits() && p.ty != TagType::Bool {
            errors.push(ConfigError::BitTableNeedsBool { point: i });
        }
        if p.bit.is_some() && p.ty != TagType::Bool {
            errors.push(ConfigError::BitNeedsBool { point: i });
        }
        if p.scan_rate.is_zero() {
            errors.push(ConfigError::ZeroScanRate { point: i });
        }
    }
    let as_points: Vec<Point> =
        points.iter().map(|p| Point { table: p.table, address: p.address, width: p.width(), alone: false }).collect();
    if let Err(plan_errors) = plan(&as_points, config.limits) {
        errors.extend(plan_errors.into_iter().map(ConfigError::Plan));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut groups: Vec<Group> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        match groups.iter_mut().find(|g| g.period == p.scan_rate) {
            Some(g) => g.members.push(i),
            None => groups.push(Group { period: p.scan_rate, members: vec![i] }),
        }
    }
    groups.sort_by_key(|g| g.period);
    Ok(groups)
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn supervise<C: Connector>(shared: Arc<Shared>, connector: Arc<C>, mut backoff: Backoff) {
    let mut outage_reported = false;
    loop {
        let session = tokio::spawn(session(Arc::clone(&shared), Arc::clone(&connector)));
        let guard = AbortOnDrop(session.abort_handle());
        let end = session.await;
        drop(guard);
        if shared.health.went_down() {
            backoff.reset();
            outage_reported = false;
        }
        match end {
            Ok(End::Closed) => return,
            Ok(End::ConnectFailed) if !outage_reported => {
                outage_reported = true;
                let outcomes = (0..shared.points.len()).map(|i| (i, Outcome::Unreachable)).collect();
                if !shared.emit_reading(SystemTime::now(), outcomes).await {
                    return;
                }
            }
            Ok(End::ConnectFailed | End::Failed) => {}
            Err(e) if e.is_panic() => shared.health.restarted(),
            Err(_) => return,
        }
        tokio::time::sleep(backoff.next_delay()).await;
    }
}

impl Shared {
    async fn emit_reading(&self, at: SystemTime, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.events.send(Event::Reading { connection: Arc::clone(&self.alias), at, outcomes }).await.is_ok()
    }

    fn plan(&self, group: &Group) -> Vec<Block> {
        let alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        let points: Vec<Point> = group
            .members
            .iter()
            .map(|&i| {
                let p = &self.points[i];
                Point { table: p.table, address: p.address, width: p.width(), alone: alone[i] }
            })
            .collect();
        let mut blocks = plan(&points, self.config.limits).unwrap_or_default();
        for block in &mut blocks {
            for point in &mut block.points {
                *point = group.members[*point];
            }
        }
        blocks
    }

    fn isolate(&self, members: &[usize]) {
        let mut alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        for &i in members {
            alone[i] = true;
        }
    }

    fn decode(&self, block: &Block, reply: &Reply) -> Vec<(usize, Outcome)> {
        block
            .points
            .iter()
            .map(|&i| {
                let p = &self.points[i];
                let offset = usize::from(p.address - block.start);
                let value = match reply {
                    Reply::Bits(bits) => bits.get(offset).map(|b| Value::Bool(*b)),
                    Reply::Registers(words) => words
                        .get(offset..offset + usize::from(p.width()))
                        .and_then(|w| decode(p.ty, p.order.unwrap_or(self.config.order), w, p.bit).ok()),
                    Reply::Exception(_) => None,
                };
                (i, value.map_or(Outcome::Timeout, Outcome::Value))
            })
            .collect()
    }
}

async fn session<C: Connector>(shared: Arc<Shared>, connector: Arc<C>) -> End {
    let config = &shared.config;
    let stream = match tokio::time::timeout(config.timeout, connector.connect()).await {
        Ok(Ok(stream)) => stream,
        _ => return End::ConnectFailed,
    };
    let mut client = Client::new(stream, config.unit, config.timeout, config.retries);
    let origin = Instant::now();
    let mut due = vec![Duration::ZERO; shared.groups.len()];
    loop {
        let Some(g) = (0..due.len()).min_by_key(|&g| due[g]) else { return End::Closed };
        let group = &shared.groups[g];
        tokio::time::sleep_until(origin + due[g]).await;
        let blocks = shared.plan(group);
        for (b, block) in blocks.iter().enumerate() {
            match client.read(block.table, block.start, block.count).await {
                Ok(reply) => {
                    let at = SystemTime::now();
                    shared.health.answered();
                    if let Reply::Exception(code) = reply {
                        let exception = Event::Exception {
                            connection: Arc::clone(&shared.alias),
                            table: block.table,
                            start: block.start,
                            count: block.count,
                            code,
                        };
                        if shared.events.send(exception).await.is_err() {
                            return End::Closed;
                        }
                        if block.points.len() > 1 {
                            shared.isolate(&block.points);
                        }
                        let outcomes = block.points.iter().map(|&i| (i, Outcome::Exception(code))).collect();
                        if !shared.emit_reading(at, outcomes).await {
                            return End::Closed;
                        }
                    } else if !shared.emit_reading(at, shared.decode(block, &reply)).await {
                        return End::Closed;
                    }
                }
                Err(_) => {
                    let outcomes = blocks[b..].iter().flat_map(|k| k.points.iter().map(|&i| (i, Outcome::Timeout))).collect();
                    if !shared.emit_reading(SystemTime::now(), outcomes).await {
                        return End::Closed;
                    }
                    return End::Failed;
                }
            }
        }
        let next = next_due(due[g], group.period, Instant::now() - origin);
        if next.skipped > 0 {
            shared.health.overran(next.skipped);
        }
        due[g] = next.due;
    }
}
