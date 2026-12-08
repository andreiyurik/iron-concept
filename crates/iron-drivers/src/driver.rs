use std::sync::Arc;

use iron_domain::poll::Outcome;
use iron_domain::source::Table;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::health::Health;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Reading { connection: Arc<str>, at: Instant, outcomes: Vec<(usize, Outcome)> },
    Exception { connection: Arc<str>, table: Table, start: u16, count: u16, code: u8 },
    Undecodable { connection: Arc<str>, point: usize },
    UnitMismatch { connection: Arc<str>, requested: u8, answered: u8 },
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
