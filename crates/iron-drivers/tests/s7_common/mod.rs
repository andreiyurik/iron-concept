#![allow(dead_code)]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_config::model::Connection as Declared;
use iron_config::protocol::{s7, Address, Protocol, Settings};
use iron_domain::command::Execution;
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use iron_drivers::{open, Connection, Driver, Event, Point, Site};
use tokio::sync::mpsc;
use tokio::time::Instant;

async fn next_event(events: &mut mpsc::Receiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(60), events.recv()).await.expect("no event within 60s").expect("the driver ended")
}

pub fn address(text: &str) -> Address {
    Protocol::of_scheme("s7").unwrap().parse(&format!("s7://plc/{text}")).unwrap()
}

pub fn item(text: &str) -> s7::Item {
    address(text).s7().unwrap().item
}

fn polled(points: &[(&str, TagType)]) -> Vec<Point> {
    points.iter().map(|(text, ty)| Point { address: address(text), ty: *ty, scan_rate: Duration::from_millis(50) }).collect()
}

fn driver(at: SocketAddr, points: &[(&str, TagType)]) -> Box<dyn Driver> {
    let settings = s7::Settings { host: at.ip().to_string(), port: at.port(), rack: 0, slot: 1 };
    let declared = Declared { timeout: Millis::parse("300ms").unwrap(), retries: 1, settings: Settings::S7(settings) };
    open(&Alias::parse("plc").unwrap(), &declared, &polled(points), &Site { data_dir: PathBuf::new(), secret: |_| None })
}

pub struct Running {
    pub driver: Box<dyn Driver>,
    pub connection: Connection,
    events: mpsc::Receiver<Event>,
}

pub fn start(at: SocketAddr, points: &[(&str, TagType)]) -> Running {
    let driver = driver(at, points);
    let (tx, events) = mpsc::channel(256);
    let connection = driver.start(tx).unwrap();
    Running { driver, connection, events }
}

impl Running {
    pub async fn latest(&mut self, points: usize) -> BTreeMap<usize, Outcome> {
        let mut seen = BTreeMap::new();
        while seen.len() < points {
            if let Event::Reading { outcomes, .. } = next_event(&mut self.events).await {
                seen.extend(outcomes);
            }
        }
        seen
    }

    pub async fn lag_of_the_next_reading(&mut self) -> Duration {
        loop {
            if let Event::Reading { at, sampled: Some(sampled), .. } = next_event(&mut self.events).await {
                return at - sampled;
            }
        }
    }

    pub async fn polls_go_on_under_nonstop_commands(&mut self) {
        let handle = self.driver.write_handle();
        let written = Arc::new(AtomicUsize::new(0));
        let mut writers = tokio::task::JoinSet::new();
        for i in 1..=8 {
            let target = handle.target(&address(&format!("DB10.DBW{}", 2 * i)), TagType::Int16).unwrap();
            let written = Arc::clone(&written);
            writers.spawn(async move {
                while target.write(Value::Number(1.0), Instant::now() + Duration::from_secs(60)).await != Execution::Down {
                    written.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
        let mut polls = 0;
        while polls < 3 || written.load(Ordering::SeqCst) < 100 {
            polls += 1;
            tokio::time::timeout(Duration::from_secs(5), self.latest(1)).await.expect("commands stopped the polling");
        }
    }

    pub async fn notice(&mut self) -> (&'static str, String) {
        loop {
            if let Event::Notice { what, detail, .. } = next_event(&mut self.events).await {
                return (what, detail);
            }
        }
    }

    pub async fn write(&self, text: &str, ty: TagType, value: Value) -> Execution {
        self.driver.write_handle().target(&address(text), ty).unwrap().write(value, Instant::now() + Duration::from_secs(60)).await
    }
}

pub fn good(n: f64) -> Outcome {
    Outcome::Value(Value::Number(n))
}
