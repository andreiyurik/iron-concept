use std::fmt::Debug;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use iron_config::model::Connection as Declared;
use iron_config::protocol::{Address, Settings};
use iron_domain::command::Execution;
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::{TagType, Value};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::health::Health;
use crate::modbus::{ModbusDriver, Tcp};
use crate::opcua::OpcuaDriver;
use crate::s7::S7Driver;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Reading { connection: Arc<str>, at: Instant, outcomes: Vec<(usize, Outcome)> },
    Undecodable { connection: Arc<str>, point: usize },
    Notice { connection: Arc<str>, what: &'static str, detail: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub address: Address,
    pub ty: TagType,
    pub scan_rate: Duration,
}

#[derive(Debug, Clone)]
pub struct Site {
    pub data_dir: PathBuf,
    pub secret: fn(&str) -> Option<String>,
}

pub trait Driver: Send {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String>;
    fn write_handle(&self) -> Box<dyn WriteHandle>;
}

pub trait WriteHandle: Send + Sync {
    fn target(&self, address: &Address, ty: TagType) -> Result<Box<dyn Target>, String>;
}

pub type Executing<'a> = Pin<Box<dyn Future<Output = Execution> + Send + 'a>>;

pub trait Target: Send + Sync {
    fn write(&self, value: Value, until: Instant) -> Executing<'_>;
}

#[must_use]
pub fn open(alias: &Alias, connection: &Declared, points: &[Point], site: &Site) -> Box<dyn Driver> {
    match &connection.settings {
        Settings::Modbus(settings) => {
            let tcp = Tcp { host: settings.host.clone(), port: settings.port };
            Box::new(ModbusDriver::new(alias, connection, settings, points, tcp))
        }
        Settings::S7(settings) => Box::new(S7Driver::new(alias, connection, settings, points)),
        Settings::Opcua(settings) => Box::new(OpcuaDriver::new(alias, connection, settings, points, site)),
    }
}

pub(crate) fn refusal<E: Debug>(errors: Vec<E>) -> String {
    format!("{errors:?}")
}

pub struct Connection {
    health: Arc<Health>,
    task: JoinHandle<()>,
}

impl Connection {
    #[must_use]
    pub fn new(health: Arc<Health>, task: JoinHandle<()>) -> Connection {
        Connection { health, task }
    }

    #[must_use]
    pub fn health(&self) -> Arc<Health> {
        Arc::clone(&self.health)
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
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
