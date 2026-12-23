#![allow(dead_code)]

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use iron_drivers::modbus::{Connector, Event, PointConfig};
use iron_drivers::Site;
pub use iron_testkit::modbus::*;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub struct InMemory(pub Shared);

impl Connector for InMemory {
    type Stream = DuplexStream;

    async fn connect(&self) -> io::Result<DuplexStream> {
        connect_in_memory(&self.0).await
    }
}

pub fn nowhere() -> Site {
    Site { data_dir: PathBuf::new(), secret: |_| None }
}

pub fn point(table: Table, address: u16, ty: TagType) -> PointConfig {
    PointConfig { table, address, bit: None, ty, order: None, scan_rate: Duration::from_secs(1) }
}

pub async fn next_reading(events: &mut mpsc::Receiver<Event>) -> (Instant, Vec<(usize, Outcome)>) {
    loop {
        match tokio::time::timeout(Duration::from_secs(300), events.recv()).await.expect("no event within 300s").expect("channel closed") {
            Event::Reading { at, outcomes, .. } => return (at, outcomes),
            Event::Unchanged { .. } | Event::Undecodable { .. } | Event::Notice { .. } | Event::Checkpoint(_) => {}
        }
    }
}

pub async fn next_event(events: &mut mpsc::Receiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(300), events.recv()).await.expect("no event within 300s").expect("channel closed")
}

pub fn number(outcome: &Outcome) -> f64 {
    match outcome {
        Outcome::Value(Value::Number(n)) => *n,
        other => panic!("expected a number, got {other:?}"),
    }
}

pub fn drain(mut events: mpsc::Receiver<Event>) -> Arc<Mutex<Vec<Event>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Some(e) = events.recv().await {
            sink.lock().unwrap().push(e);
        }
    });
    seen
}

pub fn soon() -> tokio::time::Instant {
    tokio::time::Instant::now() + std::time::Duration::from_secs(60)
}
