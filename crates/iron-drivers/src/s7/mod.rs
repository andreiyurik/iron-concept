pub mod client;
pub mod frame;
pub mod plan;
mod refusal;
mod session;
pub mod value;
mod write;

use std::sync::{Arc, Mutex};

use iron_config::model::Connection as Declared;
use iron_config::protocol::s7::Settings;
use iron_domain::path::Alias;
use iron_domain::poll::Isolation;
use tokio::sync::mpsc;

use crate::backoff::Backoff;
use crate::driver::{Connection, Driver, Event, Point, WriteHandle};
use crate::health::Health;
use crate::schedule::groups_by_rate;
use crate::supervise::{supervise, Link};
use crate::tcp::Tcp;
use crate::writes::{self, Writes};
use session::{S7Point, S7Session};
use write::{S7Writes, WriteRequest};

pub use session::{ADDRESS_REFUSED, CONNECTION_REFUSED};

pub struct S7Driver {
    alias: Alias,
    connection: Declared,
    settings: Settings,
    points: Vec<Point>,
    requests: mpsc::Sender<WriteRequest>,
    writes: Writes<WriteRequest>,
}

impl S7Driver {
    #[must_use]
    pub fn new(alias: &Alias, connection: &Declared, settings: &Settings, points: &[Point]) -> S7Driver {
        let (requests, writes) = writes::queue();
        S7Driver {
            alias: alias.clone(),
            connection: connection.clone(),
            settings: settings.clone(),
            points: points.to_vec(),
            requests,
            writes,
        }
    }
}

fn point(p: &Point) -> Result<S7Point, String> {
    let item = p.address.s7().ok_or_else(|| format!("{:?} is not an s7:// address", p.address))?.item;
    if !item.size.types().contains(&p.ty) {
        return Err(format!("{item} does not hold a {}", p.ty.name()));
    }
    if p.scan_rate.is_zero() {
        return Err(format!("{item} has a scan rate of zero"));
    }
    Ok(S7Point { item, ty: p.ty })
}

impl Driver for S7Driver {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String> {
        let points = self.points.iter().map(point).collect::<Result<Vec<_>, _>>()?;
        let timeout = self.connection.timeout.to_duration();
        if timeout.is_zero() {
            return Err("the timeout is zero".to_string());
        }
        let health = Arc::new(Health::default());
        let session = S7Session {
            link: Link {
                alias: Arc::from(self.alias.as_str()),
                points: points.len(),
                health: Arc::clone(&health),
                events,
                writes: self.writes.clone(),
            },
            tcp: Tcp { host: self.settings.host.clone(), port: self.settings.port },
            place: (self.settings.rack, self.settings.slot),
            timeout,
            retries: self.connection.retries,
            isolation: Mutex::new(vec![Isolation::default(); points.len()]),
            groups: groups_by_rate(self.points.iter().map(|p| p.scan_rate)),
            points,
        };
        let task = tokio::spawn(supervise(Arc::new(session), Backoff::for_connection(&self.alias)));
        Ok(Connection::new(health, task))
    }

    fn write_handle(&self) -> Box<dyn WriteHandle> {
        Box::new(S7Writes(self.requests.clone()))
    }
}
