use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_config::protocol::s7::{Area, Item};
use iron_domain::poll::{Isolation, Outcome};
use iron_domain::report::quoted;
use iron_domain::TagType;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::client::{Client, Rejected};
use super::frame::{Items, Range, Reply};
use super::plan::{blocks, requests, Block, Wanted};
use super::refusal::{of_item, of_job, Refusal};
use super::value::decode;
use super::write::{serve_write, WriteRequest};
use crate::schedule::{Group, Schedule};
use crate::supervise::{End, Link, Session};
use crate::tcp::{Connector, Tcp};
use crate::writes::{refuse_queued, refuse_while_down};

pub const CONNECTION_REFUSED: &str = "s7 connection refused";
pub const ADDRESS_REFUSED: &str = "s7 address refused";

const CHECK_PLACE: &str = "Check `cpu`, `rack`, and `slot` of the connection: slot 1 for an S7-1200 or S7-1500, slot 2 for an S7-300, and the slot in the hardware configuration for an S7-400.";
const CHECK_SESSIONS: &str =
    "The rack and slot answered but gave no S7 session: the CPU may have no free connection, or PUT/GET is not permitted.";

pub(super) struct S7Point {
    pub item: Item,
    pub ty: TagType,
}

impl S7Point {
    fn range(&self) -> Range {
        Range { area: self.item.area, start: self.item.byte, len: self.item.size.bytes() }
    }
}

pub(super) struct S7Session {
    pub link: Link<WriteRequest>,
    pub tcp: Tcp,
    pub place: (u8, u8),
    pub timeout: Duration,
    pub retries: u32,
    pub points: Vec<S7Point>,
    pub groups: Vec<Group>,
    pub isolation: Mutex<Vec<Isolation>>,
}

impl Session for S7Session {
    type Write = WriteRequest;
    const HOLDS_VALUES: bool = false;

    fn link(&self) -> &Link<WriteRequest> {
        &self.link
    }

    async fn run(self: Arc<Self>) -> End {
        self.serve().await
    }
}

struct Refused {
    first: usize,
    points: usize,
    code: String,
    hint: &'static str,
}

type Answered = Reply<Items>;

impl S7Session {
    fn isolation(&self) -> std::sync::MutexGuard<'_, Vec<Isolation>> {
        self.isolation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn requests(&self, group: &Group, pdu: u16) -> VecDeque<Vec<Block>> {
        let isolation = self.isolation();
        let wanted: Vec<(usize, Wanted)> =
            group.members.iter().map(|&i| (i, Wanted { range: self.points[i].range(), alone: isolation[i].alone() })).collect();
        requests(blocks(&wanted, pdu), pdu).into()
    }

    async fn connect(&self) -> Option<Client<TcpStream>> {
        let Ok(Ok(stream)) = tokio::time::timeout(self.timeout, self.tcp.connect()).await else { return None };
        let (error, hint) = match Client::open(stream, self.place, self.timeout, self.retries).await {
            Ok(client) => return Some(client),
            Err(Rejected::Place(e)) => (e, CHECK_PLACE),
            Err(Rejected::Session(e)) => (e, CHECK_SESSIONS),
        };
        let (rack, slot) = self.place;
        let detail = format!("rack={rack} slot={slot} error={} hint={}", quoted(&error.to_string()), quoted(hint));
        self.link.notice(CONNECTION_REFUSED, detail).await;
        None
    }

    async fn serve(&self) -> End {
        let mut inbox = self.link.writes.requests.lock().await;
        refuse_queued(&mut inbox);
        let mut client = tokio::select! {
            connected = self.connect() => match connected {
                Some(client) => client,
                None => return End::ConnectFailed,
            },
            () = refuse_while_down(&mut inbox) => return End::ConnectFailed,
        };
        let mut schedule = Schedule::starting_now(&self.groups);
        let mut read = vec![false; self.points.len()];
        while let Some((group, due)) = schedule.next() {
            if !self.write_until(due, &mut client, &mut inbox).await {
                return End::Failed;
            }
            let mut queue = self.requests(group, client.pdu());
            while let Some(request) = queue.pop_front() {
                while let Ok(write) = inbox.try_recv() {
                    if !serve_write(&mut client, write).await {
                        return End::Failed;
                    }
                }
                let ranges: Vec<Range> = request.iter().map(|b| b.range).collect();
                let Ok(reply) = client.read(&ranges).await else {
                    return self.cut_off(&mut read, queue.iter().flatten().chain(&request)).await;
                };
                self.link.health.answered();
                let again = self.isolate_refused(&request, &reply);
                let settled: Vec<(usize, Outcome)> = self.outcomes(&request, &reply);
                for (point, _) in &settled {
                    read[*point] = true;
                }
                if !self.publish(Instant::now(), &request, &reply, settled).await {
                    return End::Closed;
                }
                for request in requests(again, client.pdu()).into_iter().rev() {
                    queue.push_front(request);
                }
            }
            schedule.finished(group, &self.link.health);
        }
        End::Closed
    }

    async fn write_until(&self, due: Instant, client: &mut Client<TcpStream>, inbox: &mut mpsc::Receiver<WriteRequest>) -> bool {
        loop {
            tokio::select! {
                biased;
                Some(write) = inbox.recv() => {
                    if !serve_write(client, write).await {
                        return false;
                    }
                    self.link.health.answered();
                }
                () = tokio::time::sleep_until(due) => return true,
            }
        }
    }

    async fn cut_off(&self, read: &mut [bool], unread: impl Iterator<Item = &Block>) -> End {
        for &point in unread.flat_map(|b| &b.points) {
            read[point] = false;
        }
        let outcomes = (0..read.len()).filter(|&i| !read[i]).map(|i| (i, Outcome::Timeout)).collect();
        if self.link.reading(Instant::now(), outcomes).await {
            End::Failed
        } else {
            End::Closed
        }
    }

    fn isolate_refused(&self, request: &[Block], reply: &Answered) -> Vec<Block> {
        let Reply::Done(items) = reply else { return Vec::new() };
        let mut isolation = self.isolation();
        let mut again = Vec::new();
        for (block, item) in request.iter().zip(items) {
            if let [only] = block.points[..] {
                isolation[only].read_alone(item.is_ok());
            } else if item.is_err() {
                for &point in &block.points {
                    isolation[point].isolate();
                    again.push(Block::of_one(point, self.points[point].range()));
                }
            }
        }
        again
    }

    fn outcomes(&self, request: &[Block], reply: &Answered) -> Vec<(usize, Outcome)> {
        let mut outcomes = Vec::new();
        for (i, block) in request.iter().enumerate() {
            let item = match reply {
                Reply::Refused { class, .. } => Err(*class),
                Reply::Done(items) => items[i].as_deref().map_err(|code| *code),
            };
            if matches!(reply, Reply::Done(_)) && item.is_err() && block.points.len() > 1 {
                continue;
            }
            outcomes.extend(block.points.iter().map(|&point| {
                let outcome = item.map_or_else(Outcome::Exception, |bytes| self.value(point, block, bytes));
                (point, outcome)
            }));
        }
        outcomes
    }

    fn value(&self, point: usize, block: &Block, bytes: &[u8]) -> Outcome {
        let S7Point { item, ty } = &self.points[point];
        let start = usize::from(item.byte - block.range.start);
        let value = bytes.get(start..start + usize::from(item.size.bytes())).and_then(|b| decode(item.size, *ty, b));
        value.map_or(Outcome::Undecodable, Outcome::Value)
    }

    fn refused(&self, request: &[Block], reply: &Answered) -> Vec<Refused> {
        let hint = |refusal: Option<Refusal>| refusal.map_or("The CPU gives no documented reason.", |r| r.hint);
        let items = match reply {
            Reply::Refused { class, code } => {
                let points = request.iter().map(|b| b.points.len()).sum();
                return vec![Refused {
                    first: request[0].points[0],
                    points,
                    code: format!("0x{class:02X}{code:02X}"),
                    hint: hint(of_job(*class, *code)),
                }];
            }
            Reply::Done(items) => items,
        };
        let mut found: BTreeMap<(Area, u8), Refused> = BTreeMap::new();
        for (block, item) in request.iter().zip(items) {
            let (&[point], Err(code)) = (&block.points[..], item) else { continue };
            let new = Refused { first: point, points: 0, code: format!("0x{code:02X}"), hint: hint(of_item(*code)) };
            found.entry((block.range.area, *code)).or_insert(new).points += 1;
        }
        found.into_values().collect()
    }

    async fn publish(&self, at: Instant, request: &[Block], reply: &Answered, outcomes: Vec<(usize, Outcome)>) -> bool {
        for Refused { first, points, code, hint } in self.refused(request, reply) {
            let detail = format!("address={} code={code} points={points} hint={}", self.points[first].item, quoted(hint));
            if !self.link.notice(ADDRESS_REFUSED, detail).await {
                return false;
            }
        }
        outcomes.is_empty() || self.link.reading(at, outcomes).await
    }
}
