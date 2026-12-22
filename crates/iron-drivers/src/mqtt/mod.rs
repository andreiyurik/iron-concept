mod payload;
mod session;
mod tls;
mod watch;
mod wire;

use std::sync::Arc;

use iron_config::model::Connection as Declared;
use iron_config::protocol::mqtt::{password_variable, Address as MqttAddress, MaxAge, Settings};
use iron_config::protocol::Address;
use iron_domain::command::Execution;
use iron_domain::path::Alias;
use iron_domain::{TagType, Value};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

pub use crate::opcua::SERVER_NOT_TRUSTED;
pub use wire::LARGEST_PACKET;

use crate::backoff::Backoff;
use crate::driver::{Connection, Driver, Event, Executing, Point, Site, Target, WriteHandle};
use crate::health::Health;
use crate::supervise::{supervise, Link};
use crate::writes::{self, NotWritten, Refusable, Requests};
use watch::Reader;

pub const CONNECTION_REFUSED: &str = "mqtt connection refused";
pub const CONNECTION_LOST: &str = "mqtt connection lost";
pub const CLOSED_BY_BROKER: &str = "mqtt connection closed by the broker";
pub const SUBSCRIPTION_REFUSED: &str = "mqtt subscription refused";
pub const PAYLOAD_UNREADABLE: &str = "mqtt payload not understood";
pub const TOPIC_SILENT: &str = "mqtt topic silent";
pub const DEVICE_OFFLINE: &str = "mqtt device offline";
pub const AVAILABILITY_UNREADABLE: &str = "mqtt availability not understood";
pub const AVAILABILITY_UNSAID: &str = "mqtt availability topic has said nothing";

struct WriteRequest {
    topic: String,
    payload: String,
    confirmed_by: Vec<MqttAddress>,
    until: Instant,
    answer: oneshot::Sender<Execution>,
}

impl Refusable for WriteRequest {
    fn refuse(self, why: NotWritten) {
        let _ = self.answer.send(why.into());
    }
}

pub struct MqttDriver {
    alias: Alias,
    connection: Declared,
    settings: Settings,
    points: Vec<Point>,
    site: Site,
    backoff: Backoff,
    requests: Requests<WriteRequest>,
    writes: writes::Writes<WriteRequest>,
}

impl MqttDriver {
    #[must_use]
    pub fn new(alias: &Alias, connection: &Declared, settings: &Settings, points: &[Point], site: &Site) -> MqttDriver {
        let (requests, writes) = writes::queue();
        MqttDriver {
            alias: alias.clone(),
            connection: connection.clone(),
            settings: settings.clone(),
            points: points.to_vec(),
            site: site.clone(),
            backoff: Backoff::for_connection(alias),
            requests,
            writes,
        }
    }

    #[must_use]
    pub fn with_backoff(self, backoff: Backoff) -> MqttDriver {
        MqttDriver { backoff, ..self }
    }

    fn reader(&self, point: &Point) -> Result<Reader, String> {
        let address = mqtt(&point.address)?.clone();
        let limit = match address.max_age {
            Some(MaxAge::Unlimited) => None,
            Some(MaxAge::Limit(limit)) => Some(limit),
            None => Some(self.settings.max_age),
        };
        Ok(Reader { address, ty: point.ty, scan_rate: point.scan_rate, limit })
    }
}

fn mqtt(address: &Address) -> Result<&MqttAddress, String> {
    address.mqtt().ok_or_else(|| "not an mqtt:// address".to_string())
}

impl Driver for MqttDriver {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String> {
        let readers = self.points.iter().map(|p| self.reader(p)).collect::<Result<Vec<_>, String>>()?;
        let health = Arc::new(Health::default());
        let link = Link { alias: Arc::from(self.alias.as_str()), points: readers.len(), health: Arc::clone(&health), events };
        let login = self.site.login(self.settings.user.as_deref(), &password_variable(self.alias.as_str()))?;
        let session = session::MqttSession::new(link, self.connection.timeout.to_duration(), &self.settings, login, readers)?;
        let task = tokio::spawn(supervise(Arc::new(session), self.writes.clone(), self.backoff.clone()));
        Ok(Connection::new(health, task))
    }

    fn write_handle(&self) -> Box<dyn WriteHandle> {
        Box::new(MqttWrites { requests: self.requests.clone() })
    }
}

struct MqttWrites {
    requests: Requests<WriteRequest>,
}

impl WriteHandle for MqttWrites {
    fn target(&self, address: &Address, ty: TagType) -> Result<Box<dyn Target>, String> {
        self.target_confirmed_by(address, ty, &[])
    }

    fn target_confirmed_by(&self, address: &Address, ty: TagType, feedback: &[&Address]) -> Result<Box<dyn Target>, String> {
        let address = mqtt(address)?.clone();
        let confirmed_by = feedback.iter().filter_map(|a| a.mqtt()).filter(|a| a.host == address.host).cloned().collect();
        Ok(Box::new(MqttTarget { requests: self.requests.clone(), address, ty, confirmed_by }))
    }
}

struct MqttTarget {
    requests: Requests<WriteRequest>,
    address: MqttAddress,
    ty: TagType,
    confirmed_by: Vec<MqttAddress>,
}

impl Target for MqttTarget {
    fn write(&self, value: Value, until: Instant) -> Executing<'_> {
        Box::pin(async move {
            let Some(payload) = payload::write(&self.address, self.ty, value) else { return Execution::Unencodable };
            let (answer, answered) = oneshot::channel();
            let (topic, confirmed_by) = (self.address.topic.clone(), self.confirmed_by.clone());
            if let Err(why) = self.requests.send(WriteRequest { topic, payload, confirmed_by, until, answer }, until) {
                return why.into();
            }
            answered.await.unwrap_or(Execution::Unknown)
        })
    }
}
