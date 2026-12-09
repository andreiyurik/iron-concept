use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_domain::decode::{decode, ByteOrder};
use iron_domain::path::Alias;
use iron_domain::poll::{exception_effect, next_due, plan, Block, Isolation, Limits, Outcome, PlanError, Point};
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::client::Client;
use super::frame::Reply;
use super::write::{refuse_queued, refuse_while_down, serve_write, Writes};
use crate::backoff::Backoff;
use crate::driver::{Connection, Event};
use crate::health::Health;

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionConfig {
    pub alias: Alias,
    pub unit: u8,
    pub order: ByteOrder,
    pub timeout: Duration,
    pub retries: u32,
    pub limits: Limits,
}

impl ConnectionConfig {
    #[must_use]
    pub fn new(alias: &Alias) -> ConnectionConfig {
        ConnectionConfig {
            alias: alias.clone(),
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
    BitOnBitTable { point: usize },
    BitOutOfRange { point: usize, bit: u8 },
    ZeroScanRate { point: usize },
    ZeroTimeout,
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

struct Group {
    period: Duration,
    members: Vec<usize>,
}

struct Shared {
    alias: Arc<str>,
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    groups: Vec<Group>,
    isolation: Mutex<Vec<Isolation>>,
    unit_reported: AtomicBool,
    health: Arc<Health>,
    events: mpsc::Sender<Event>,
    writes: Writes,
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
    spawn_writable(config, points, connector, events, backoff, Writes::none())
}

pub fn spawn_writable<C: Connector>(
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    connector: C,
    events: mpsc::Sender<Event>,
    backoff: Backoff,
    writes: Writes,
) -> Result<Connection, Vec<ConfigError>> {
    let groups = check(&config, &points)?;
    let health = Arc::new(Health::default());
    let shared = Arc::new(Shared {
        alias: Arc::from(config.alias.as_str()),
        isolation: Mutex::new(vec![Isolation::default(); points.len()]),
        unit_reported: AtomicBool::new(false),
        config,
        points,
        groups,
        health: Arc::clone(&health),
        events,
        writes,
    });
    let task = tokio::spawn(supervise(shared, Arc::new(connector), backoff));
    Ok(Connection::new(health, task))
}

fn check(config: &ConnectionConfig, points: &[PointConfig]) -> Result<Vec<Group>, Vec<ConfigError>> {
    let mut errors = Vec::new();
    if config.timeout.is_zero() {
        errors.push(ConfigError::ZeroTimeout);
    }
    for (i, p) in points.iter().enumerate() {
        if p.bits() && p.ty != TagType::Bool {
            errors.push(ConfigError::BitTableNeedsBool { point: i });
        }
        match p.bit {
            Some(_) if p.ty != TagType::Bool => errors.push(ConfigError::BitNeedsBool { point: i }),
            Some(_) if p.bits() => errors.push(ConfigError::BitOnBitTable { point: i }),
            Some(bit) if bit > 15 => errors.push(ConfigError::BitOutOfRange { point: i, bit }),
            _ => {}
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
    while !shared.events.is_closed() {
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
                if !shared.emit_reading(Instant::now(), outcomes).await {
                    return;
                }
            }
            Ok(End::ConnectFailed | End::Failed) => {}
            Err(e) if e.is_panic() => shared.health.restarted(),
            Err(_) => return,
        }
        let mut inbox = shared.writes.requests.lock().await;
        refuse_queued(&mut inbox);
        tokio::select! {
            () = shared.events.closed() => return,
            () = tokio::time::sleep(backoff.next_delay()) => {}
            () = refuse_while_down(&mut inbox) => {}
        }
    }
}

#[must_use]
pub fn point_outcome(point: &PointConfig, order: ByteOrder, start: u16, reply: &Reply) -> Outcome {
    let offset = usize::from(point.address.wrapping_sub(start));
    let value = match reply {
        Reply::Bits(bits) => bits.get(offset).map(|b| Value::Bool(*b)),
        Reply::Registers(words) => words
            .get(offset..offset + usize::from(point.width()))
            .and_then(|w| decode(point.ty, point.order.unwrap_or(order), w, point.bit).ok()),
        Reply::Exception(code) => return exception_effect(*code).outcome,
    };
    value.map_or(Outcome::Undecodable, Outcome::Value)
}

impl Shared {
    async fn emit(&self, event: Event) -> bool {
        self.events.send(event).await.is_ok()
    }

    async fn emit_reading(&self, at: Instant, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.emit(Event::Reading { connection: Arc::clone(&self.alias), at, outcomes }).await
    }

    fn isolation(&self) -> std::sync::MutexGuard<'_, Vec<Isolation>> {
        self.isolation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn plan(&self, group: &Group) -> Vec<Block> {
        let isolation = self.isolation();
        let points: Vec<Point> = group
            .members
            .iter()
            .map(|&i| {
                let p = &self.points[i];
                Point { table: p.table, address: p.address, width: p.width(), alone: isolation[i].alone() }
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

    fn track_isolation(&self, block: &Block, reply: &Reply, outcomes: &[(usize, Outcome)]) -> bool {
        let mut isolation = self.isolation();
        if let Reply::Exception(code) = reply {
            if exception_effect(*code).isolate && block.points.len() > 1 {
                let rejoin_attempt = block.points.iter().any(|&i| isolation[i].ever_isolated());
                for &i in &block.points {
                    isolation[i].isolate();
                }
                return rejoin_attempt;
            }
        }
        for (i, outcome) in outcomes {
            isolation[*i].read_alone(matches!(outcome, Outcome::Value(_)));
        }
        false
    }

    fn alone_blocks(&self, block: &Block) -> Vec<Block> {
        block
            .points
            .iter()
            .map(|&i| {
                let p = &self.points[i];
                Block { table: p.table, start: p.address, count: p.width(), points: vec![i] }
            })
            .collect()
    }

    async fn report(&self, block: &Block, reply: &Reply, outcomes: &[(usize, Outcome)]) -> bool {
        if let Reply::Exception(code) = reply {
            let exception = Event::Exception {
                connection: Arc::clone(&self.alias),
                table: block.table,
                start: block.start,
                count: block.count,
                code: *code,
            };
            return self.emit(exception).await;
        }
        for (point, _) in outcomes.iter().filter(|(_, o)| *o == Outcome::Undecodable) {
            if !self.emit(Event::Undecodable { connection: Arc::clone(&self.alias), point: *point }).await {
                return false;
            }
        }
        true
    }
}

async fn session<C: Connector>(shared: Arc<Shared>, connector: Arc<C>) -> End {
    let config = &shared.config;
    let mut inbox = shared.writes.requests.lock().await;
    refuse_queued(&mut inbox);
    let stream = tokio::select! {
        connected = tokio::time::timeout(config.timeout, connector.connect()) => match connected {
            Ok(Ok(stream)) => stream,
            _ => return End::ConnectFailed,
        },
        () = refuse_while_down(&mut inbox) => return End::ConnectFailed,
    };
    let mut client = Client::new(stream, config.unit, config.timeout, config.retries);
    let origin = Instant::now();
    let mut due = vec![Duration::ZERO; shared.groups.len()];
    let mut read = vec![false; shared.points.len()];
    loop {
        let Some(g) = (0..due.len()).min_by_key(|&g| due[g]) else { return End::Closed };
        let group = &shared.groups[g];
        loop {
            tokio::select! {
                biased;
                Some(request) = inbox.recv() => {
                    if !serve_write(&mut client, request).await {
                        return End::Failed;
                    }
                    shared.health.answered();
                }
                () = tokio::time::sleep_until(origin + due[g]) => break,
            }
        }
        let mut queue: VecDeque<Block> = shared.plan(group).into();
        while let Some(block) = queue.pop_front() {
            while let Ok(request) = inbox.try_recv() {
                if !serve_write(&mut client, request).await {
                    return End::Failed;
                }
            }
            let block = &block;
            let Ok(reply) = client.read(block.table, block.start, block.count).await else {
                for unread in queue.iter().chain(std::iter::once(block)) {
                    for &i in &unread.points {
                        read[i] = false;
                    }
                }
                let outcomes = (0..read.len()).filter(|&i| !read[i]).map(|i| (i, Outcome::Timeout)).collect();
                if !shared.emit_reading(Instant::now(), outcomes).await {
                    return End::Closed;
                }
                return End::Failed;
            };
            let at = Instant::now();
            shared.health.answered();
            if let Some(answered) = client.take_unit_mismatch() {
                if !shared.unit_reported.swap(true, Ordering::SeqCst) {
                    let mismatch = Event::UnitMismatch { connection: Arc::clone(&shared.alias), requested: config.unit, answered };
                    if !shared.emit(mismatch).await {
                        return End::Closed;
                    }
                }
            }
            let outcomes: Vec<(usize, Outcome)> =
                block.points.iter().map(|&i| (i, point_outcome(&shared.points[i], config.order, block.start, &reply))).collect();
            if shared.track_isolation(block, &reply, &outcomes) {
                for alone in shared.alone_blocks(block).into_iter().rev() {
                    queue.push_front(alone);
                }
                if !shared.report(block, &reply, &outcomes).await {
                    return End::Closed;
                }
                continue;
            }
            for (i, _) in &outcomes {
                read[*i] = true;
            }
            if !shared.report(block, &reply, &outcomes).await || !shared.emit_reading(at, outcomes).await {
                return End::Closed;
            }
        }
        let next = next_due(due[g], group.period, Instant::now() - origin);
        if next.skipped > 0 {
            shared.health.overran(next.skipped);
        }
        due[g] = next.due;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bool_point(bit: Option<u8>) -> PointConfig {
        PointConfig { table: Table::Holding, address: 10, bit, ty: TagType::Bool, order: None, scan_rate: Duration::from_secs(1) }
    }

    #[test]
    fn an_answer_that_cannot_be_decoded_is_undecodable_not_a_timeout() {
        let reply = Reply::Registers(vec![0x0008]);
        assert_eq!(point_outcome(&bool_point(Some(3)), ByteOrder::Abcd, 10, &reply), Outcome::Value(Value::Bool(true)));
        assert_eq!(point_outcome(&bool_point(Some(16)), ByteOrder::Abcd, 10, &reply), Outcome::Undecodable);
        assert_eq!(point_outcome(&bool_point(None), ByteOrder::Abcd, 9, &reply), Outcome::Undecodable);
    }

    #[test]
    fn req_drv_022_an_exception_reply_maps_through_its_code() {
        let point = bool_point(None);
        assert_eq!(point_outcome(&point, ByteOrder::Abcd, 10, &Reply::Exception(0x02)), Outcome::Exception(0x02));
        assert_eq!(point_outcome(&point, ByteOrder::Abcd, 10, &Reply::Exception(0x06)), Outcome::Timeout);
        assert_eq!(point_outcome(&point, ByteOrder::Abcd, 10, &Reply::Exception(0x0A)), Outcome::Unreachable);
    }
}
