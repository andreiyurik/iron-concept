mod dial;
mod identity;
mod session;
mod subscription;
mod value;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use iron_config::model::Connection as Declared;
use iron_config::protocol::opcua::{password_variable, Settings};
use iron_config::protocol::Address;
use iron_domain::command::Execution;
use iron_domain::path::Alias;
use iron_domain::{TagType, Value};
use opcua_types::{NodeId, Variant};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio::time::Instant;

pub use identity::{load_or_create, Identity, CERTIFICATE_FILE, DIRECTORY, KEY_FILE};

use crate::backoff::Backoff;
use crate::driver::{Connection, Driver, Event, Executing, Point, ReadAgain, Site, Target, WriteHandle};
use crate::health::Health;
use crate::supervise::{supervise, Link};
use crate::writes::{self, NotWritten, Refusable, Requests};

pub const CONNECTION_REFUSED: &str = "opc ua connection refused";
pub const CONNECTION_LOST: &str = "opc ua connection lost";
pub const SERVER_NOT_TRUSTED: &str = "server certificate not trusted";
pub const NO_ENDPOINT: &str = "opc ua server offers no matching endpoint";
pub const NODE_STATUS: &str = "opc ua node status";
pub const WRITE_STATUS: &str = "opc ua write status";
pub const NOTIFICATION_LOST: &str = "opc ua notification lost";
pub const SUBSCRIPTION_DEAD: &str = "opc ua subscription is dead";

const ASK_AGAIN_FOR_ABSENT_NODES: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct Monitored {
    node: NodeId,
    ty: TagType,
    scan_rate: Duration,
}

#[derive(Clone, Default)]
struct Again {
    feedback: Arc<Mutex<BTreeSet<usize>>>,
    waiting: Arc<Mutex<BTreeSet<usize>>>,
    asked: Arc<Notify>,
}

fn locked(points: &Mutex<BTreeSet<usize>>) -> MutexGuard<'_, BTreeSet<usize>> {
    points.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Again {
    fn ask(&self, points: &[usize]) {
        locked(&self.waiting).extend(points);
        self.asked.notify_one();
    }

    fn changed(&self, point: usize) {
        if locked(&self.feedback).contains(&point) {
            self.ask(&[point]);
        }
    }

    async fn next(&self) -> Vec<usize> {
        loop {
            let points = std::mem::take(&mut *locked(&self.waiting));
            if !points.is_empty() {
                return points.into_iter().collect();
            }
            self.asked.notified().await;
        }
    }
}

struct WriteRequest {
    node: NodeId,
    ty: TagType,
    value: Variant,
    answer: oneshot::Sender<Execution>,
}

impl Refusable for WriteRequest {
    fn refuse(self, why: NotWritten) {
        let _ = self.answer.send(why.into());
    }
}

pub struct OpcuaDriver {
    alias: Alias,
    connection: Declared,
    settings: Settings,
    points: Vec<Point>,
    site: Site,
    backoff: Backoff,
    ask_again: Duration,
    again: Again,
    requests: Requests<WriteRequest>,
    writes: writes::Writes<WriteRequest>,
}

impl OpcuaDriver {
    #[must_use]
    pub fn new(alias: &Alias, connection: &Declared, settings: &Settings, points: &[Point], site: &Site) -> OpcuaDriver {
        let (requests, writes) = writes::queue();
        OpcuaDriver {
            alias: alias.clone(),
            connection: connection.clone(),
            settings: settings.clone(),
            points: points.to_vec(),
            site: site.clone(),
            backoff: Backoff::for_connection(alias),
            ask_again: ASK_AGAIN_FOR_ABSENT_NODES,
            again: Again::default(),
            requests,
            writes,
        }
    }

    #[must_use]
    pub fn with_backoff(self, backoff: Backoff) -> OpcuaDriver {
        OpcuaDriver { backoff, ..self }
    }

    #[must_use]
    pub fn asking_again_every(self, ask_again: Duration) -> OpcuaDriver {
        OpcuaDriver { ask_again, ..self }
    }
}

fn node(address: &Address) -> Result<NodeId, String> {
    let node = &address.opcua().ok_or("not an opcua:// address")?.node;
    node.parse().map_err(|_| format!("'{node}' is not a node id"))
}

impl Driver for OpcuaDriver {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String> {
        let points = self
            .points
            .iter()
            .map(|p| Ok(Monitored { node: node(&p.address)?, ty: p.ty, scan_rate: p.scan_rate }))
            .collect::<Result<Vec<_>, String>>()?;
        let health = Arc::new(Health::default());
        let link = Link { alias: Arc::from(self.alias.as_str()), points: points.len(), health: Arc::clone(&health), events };
        let login = self.site.login(self.settings.user.as_deref(), &password_variable(self.alias.as_str()))?;
        let session = session::OpcuaSession::new(link, &self.connection, &self.settings, points, login, &self.site)?
            .asking_again_every(self.ask_again)
            .reading_again_when(self.again.clone());
        let task = tokio::spawn(supervise(Arc::new(session), self.writes.clone(), self.backoff.clone()));
        Ok(Connection::new(health, task))
    }

    fn write_handle(&self) -> Box<dyn WriteHandle> {
        Box::new(OpcuaWrites { requests: self.requests.clone(), points: self.points.clone(), again: self.again.clone() })
    }
}

struct OpcuaWrites {
    requests: Requests<WriteRequest>,
    points: Vec<Point>,
    again: Again,
}

impl WriteHandle for OpcuaWrites {
    fn target(&self, address: &Address, ty: TagType) -> Result<Box<dyn Target>, String> {
        Ok(Box::new(OpcuaTarget { requests: self.requests.clone(), node: node(address)?, ty }))
    }

    fn read_again(&self, feedback: &Address) -> Option<ReadAgain> {
        let points: Vec<usize> = (0..self.points.len()).filter(|&i| self.points[i].address == *feedback).collect();
        let again = self.again.clone();
        locked(&again.feedback).extend(&points);
        Some(Arc::new(move || again.ask(&points)))
    }
}

struct OpcuaTarget {
    requests: Requests<WriteRequest>,
    node: NodeId,
    ty: TagType,
}

impl Target for OpcuaTarget {
    fn write(&self, value: Value, until: Instant) -> Executing<'_> {
        Box::pin(async move {
            let Some(value) = value::encode(self.ty, value) else { return Execution::Unencodable };
            let (answer, answered) = oneshot::channel();
            let request = WriteRequest { node: self.node.clone(), ty: self.ty, value, answer };
            if let Err(why) = self.requests.send(request, until) {
                return why.into();
            }
            answered.await.unwrap_or(Execution::Unknown)
        })
    }
}
