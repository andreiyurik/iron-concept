use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_domain::decode::{decode, ByteOrder};
use iron_domain::path::Alias;
use iron_domain::poll::{exception_effect, plan, Block, Isolation, Limits, Outcome, PlanError, Point};
use iron_domain::report::quoted;
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::client::{Client, Late, Line, Medium, OpenError, ReadError};
use super::pdu::Reply;
use super::write::{serve_write, Served, WriteRequest, Writes};
use crate::backoff::Backoff;
use crate::driver::{Connection, Event};
use crate::health::Health;
use crate::schedule::{groups_by_rate, Group, Schedule};
use crate::supervise::{supervise, End, Link, Session};
use crate::writes::Inbox;

pub const DEVICE_EXCEPTION: &str = "device exception";
pub const UNIT_MISMATCH: &str = "unit id mismatch";
pub const PORT_NOT_OPENED: &str = "serial port not opened";
pub const UNREADABLE_ANSWER: &str = "unreadable answer";
pub const ANSWER_AFTER_THE_TIMEOUT: &str = "answer after the timeout";
pub const NOISE_BEFORE_EVERY_ANSWER: &str = "noise before every answer";
const LATE_HINT: &str = "The device answers slower than `timeout`, so its answers are not used. Raise `timeout` to `answered_within`.";
const NOISE_HINT: &str = "IRON cannot tell whether the adapter echoes, so commands to this line are refused as line_noisy. Check the bias and termination resistors, the wiring, and the adapter's switching of the direction.";
const UNREADABLE_HINT: &str = "Check baud, parity, and stop_bits against the device, that no other device has this unit id, then the A and B wires and the termination.";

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

struct Shared<M> {
    link: Link,
    medium: M,
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    groups: Vec<Group>,
    isolation: Mutex<Vec<Isolation>>,
    unit_reported: AtomicBool,
}

pub fn spawn<M: Medium>(
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    medium: M,
    events: mpsc::Sender<Event>,
    backoff: Backoff,
) -> Result<Connection, Vec<ConfigError>> {
    spawn_writable(config, points, medium, events, backoff, Writes::none())
}

pub fn spawn_writable<M: Medium>(
    config: ConnectionConfig,
    points: Vec<PointConfig>,
    medium: M,
    events: mpsc::Sender<Event>,
    backoff: Backoff,
    writes: Writes,
) -> Result<Connection, Vec<ConfigError>> {
    let groups = check(&config, &points)?;
    let health = Arc::new(Health::default());
    let link = Link { alias: Arc::from(config.alias.as_str()), points: points.len(), health: Arc::clone(&health), events };
    let shared = Shared {
        link,
        medium,
        isolation: Mutex::new(vec![Isolation::default(); points.len()]),
        unit_reported: AtomicBool::new(false),
        config,
        points,
        groups,
    };
    let task = tokio::spawn(supervise(Arc::new(shared), writes, backoff));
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
    Ok(groups_by_rate(points.iter().map(|p| p.scan_rate)))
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

impl<M: Medium> Shared<M> {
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
            let detail = format!("table={} start={} count={} code={code}", block.table.name(), block.start, block.count);
            return self.link.notice(DEVICE_EXCEPTION, detail).await;
        }
        for (point, _) in outcomes.iter().filter(|(_, o)| *o == Outcome::Undecodable) {
            if !self.link.emit(Event::Undecodable { connection: Arc::clone(&self.link.alias), point: *point }).await {
                return false;
            }
        }
        true
    }
}

impl<M: Medium> Session for Shared<M> {
    type Write = WriteRequest;
    type Open = M::Line;
    const HOLDS_VALUES: bool = false;

    fn link(&self) -> &Link {
        &self.link
    }

    async fn connect(&self) -> Option<M::Line> {
        match self.medium.open(self.config.unit, self.config.timeout).await {
            Ok(line) => Some(line),
            Err(OpenError(reason)) => {
                if let Some(detail) = reason {
                    self.link.notice(PORT_NOT_OPENED, detail).await;
                }
                None
            }
        }
    }

    async fn serve(&self, line: M::Line, writes: &mut Inbox<WriteRequest>) -> End {
        session(self, line, writes).await
    }
}

enum Interrupted {
    ByAWrite,
    ByTheRead(ReadError),
}

fn enough_for(answered_after: Duration, timeout: Duration) -> Duration {
    let mut enough = timeout.max(Duration::from_millis(1));
    while enough < answered_after {
        enough *= 2;
    }
    enough
}

async fn serve_or_say_why<L: Line>(link: &Link, client: &mut Client<L>, request: WriteRequest) -> Served {
    let served = serve_write(client, request).await;
    if served == Served::HeldBackByNoise {
        link.notice(NOISE_BEFORE_EVERY_ANSWER, format!("hint={}", quoted(NOISE_HINT))).await;
    }
    served
}

fn trouble(error: &ReadError) -> Option<(&'static str, &'static str)> {
    match error.cause() {
        ReadError::Unreadable | ReadError::NeverSilent => Some((UNREADABLE_ANSWER, UNREADABLE_HINT)),
        ReadError::EchoUnknown => Some((NOISE_BEFORE_EVERY_ANSWER, NOISE_HINT)),
        _ => None,
    }
}

async fn read_between_writes<L: Line>(
    link: &Link,
    client: &mut Client<L>,
    inbox: &mut Inbox<WriteRequest>,
    block: &Block,
) -> Result<(Instant, Reply), Interrupted> {
    let mut attempt = 0;
    loop {
        let mut place = client.place_among_polls();
        let place = loop {
            tokio::select! {
                biased;
                place = &mut place => break place,
                Some(request) = inbox.next() => {
                    if serve_or_say_why(link, client, request).await == Served::Unanswered {
                        return Err(Interrupted::ByAWrite);
                    }
                }
            }
        };
        let turn = client.turn(Some(place)).await;
        let sent = Instant::now();
        match client.read_once(turn, block.table, block.start, block.count).await {
            Err(ReadError::AskAgain) => {}
            Err(e) if e.may_be_asked_again() && attempt < client.retries() => attempt += 1,
            result => return result.map(|reply| (sent, reply)).map_err(Interrupted::ByTheRead),
        }
    }
}

async fn session<M: Medium>(shared: &Shared<M>, line: M::Line, inbox: &mut Inbox<WriteRequest>) -> End {
    let config = &shared.config;
    let mut client = Client::new(line, config.retries);
    let mut schedule = Schedule::starting_now(&shared.groups);
    let mut read = vec![false; shared.points.len()];
    loop {
        let Some((group, due)) = schedule.next() else { return End::Closed };
        while let Some(request) = inbox.before(due).await {
            match serve_or_say_why(&shared.link, &mut client, request).await {
                Served::Answered => shared.link.health.answered(),
                Served::NotSent | Served::HeldBackByNoise => {}
                Served::Unanswered => return End::Failed,
            }
        }
        let mut queue: VecDeque<Block> = shared.plan(group).into();
        while let Some(block) = queue.pop_front() {
            while let Some(request) = inbox.ahead_of_a_due_read() {
                if serve_or_say_why(&shared.link, &mut client, request).await == Served::Unanswered {
                    return End::Failed;
                }
            }
            let block = &block;
            let (sent, reply) = match read_between_writes(&shared.link, &mut client, inbox, block).await {
                Ok(answered) => answered,
                Err(Interrupted::ByAWrite) => return End::Failed,
                Err(Interrupted::ByTheRead(error)) => {
                    if let Some((what, hint)) = trouble(&error) {
                        let detail = format!("unit={} hint={}", config.unit, quoted(hint));
                        if !shared.link.notice(what, detail).await {
                            return End::Closed;
                        }
                    }
                    if let Some(Late { after, timeout }) = client.take_late() {
                        let (after, timeout) = (enough_for(after, timeout).as_millis(), timeout.as_millis());
                        let detail =
                            format!("unit={} answered_within={after}ms timeout={timeout}ms hint={}", config.unit, quoted(LATE_HINT));
                        if !shared.link.notice(ANSWER_AFTER_THE_TIMEOUT, detail).await {
                            return End::Closed;
                        }
                    }
                    for unread in queue.iter().chain(std::iter::once(block)) {
                        for &i in &unread.points {
                            read[i] = false;
                        }
                    }
                    let outcomes = (0..read.len()).filter(|&i| !read[i]).map(|i| (i, Outcome::Timeout)).collect();
                    if !shared.link.reading(Instant::now(), outcomes).await {
                        return End::Closed;
                    }
                    return End::Failed;
                }
            };
            let at = Instant::now();
            shared.link.health.answered();
            if let Some(answered) = client.take_unit_mismatch() {
                if !shared.unit_reported.swap(true, Ordering::SeqCst) {
                    let detail = format!("requested={} answered={answered}", config.unit);
                    if !shared.link.notice(UNIT_MISMATCH, detail).await {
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
            if !shared.report(block, &reply, &outcomes).await || !shared.link.sampled(at, Some(sent), outcomes).await {
                return End::Closed;
            }
        }
        schedule.finished(group, &shared.link.health);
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
