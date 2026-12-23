mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{connect_in_memory, device, encode, listen, writes, Shared};
use iron_domain::decode::ByteOrder;
use iron_domain::link::Link;
use iron_domain::probe::{best, candidates, rank, Answer, Cell, Job, Range, Request, Target, MAX_REQUESTS, READ_FUNCTIONS};
use iron_domain::source::Table;
use iron_domain::time::Millis;
use iron_domain::TagType;
use iron_drivers::modbus::client::{Mbap, Medium};
use iron_drivers::modbus::Tcp;
use iron_drivers::probe::{probe, scan};
use tokio::net::TcpStream;

const READING: f64 = 23.5;

fn target(address: SocketAddr) -> Target {
    assert!(address.ip().is_loopback());
    Target {
        link: Link::Tcp { host: address.ip().to_string(), port: address.port() },
        unit: 1,
        interval: Millis::ZERO,
        timeout: Millis::from_secs(1),
    }
}

fn in_memory() -> Target {
    Target { link: Link::Tcp { host: "memory".into(), port: 502 }, unit: 1, interval: Millis::ZERO, timeout: Millis::from_secs(1) }
}

async fn connected(target: &Target) -> Mbap<TcpStream> {
    let Link::Tcp { host, port } = target.link.clone() else { panic!("{:?}", target.link) };
    Tcp { host, port }.open(target.unit, target.timeout.to_duration()).await.expect("the device listens")
}

fn seeded() -> Shared {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        for (i, order) in ByteOrder::ALL.into_iter().enumerate() {
            let at = 10 * i;
            d.holding[at..at + 2].copy_from_slice(&encode(TagType::Float32, order, READING));
        }
        d.holding[40..42].copy_from_slice(&encode(TagType::Int32, ByteOrder::Cdab, -1234.0));
        d.coils[3] = true;
        d.exceptions.push((Table::Holding, 25));
    }
    dev
}

fn functions(dev: &Shared) -> Vec<u8> {
    dev.lock().unwrap().requests.iter().map(|r| r.function).collect()
}

#[tokio::test]
async fn req_fld_004_the_probe_finds_the_order_each_pair_was_seeded_with() {
    let dev = seeded();
    let address = listen(dev.clone()).await;
    let target = target(address);
    for (i, order) in ByteOrder::ALL.into_iter().enumerate() {
        let at = Request { table: Table::Holding, start: u16::try_from(10 * i).unwrap(), count: 2 };
        let stream = connected(&target).await;
        let result = scan(stream, &target, Job { ranges: Vec::new(), at: Some(at) }).await;
        let Some((_, Answer::Registers(words))) = result.at else { panic!("no pair: {result:?}") };
        let found = best(&rank(&candidates(&words, None), READING)).expect("a match");
        assert_eq!((found.candidate.ty, found.candidate.order), (TagType::Float32, order), "pair at {}", 10 * i);
    }
    let at = Request { table: Table::Holding, start: 40, count: 2 };
    let result = scan(connected(&target).await, &target, Job { ranges: Vec::new(), at: Some(at) }).await;
    let Some((_, Answer::Registers(words))) = result.at else { panic!("no pair") };
    let found = best(&rank(&candidates(&words, None), -1234.0)).unwrap();
    assert_eq!((found.candidate.ty, found.candidate.order), (TagType::Int32, ByteOrder::Cdab));
}

#[tokio::test]
async fn req_fld_001_003_a_scan_sends_read_functions_only_and_pins_exceptions() {
    let dev = seeded();
    let address = listen(dev.clone()).await;
    let target = target(address);
    let job = Job {
        ranges: vec![
            Range { table: Table::Holding, first: 0, last: 31 },
            Range { table: Table::Input, first: 0, last: 3 },
            Range { table: Table::Coil, first: 0, last: 7 },
            Range { table: Table::Discrete, first: 0, last: 7 },
        ],
        at: Some(Request { table: Table::Holding, start: 0, count: 2 }),
    };
    let result = scan(connected(&target).await, &target, job).await;
    assert_eq!(result.stopped, None);
    let sent = functions(&dev);
    assert!(!sent.is_empty());
    assert!(sent.iter().all(|f| READ_FUNCTIONS.contains(f)), "{sent:?}");
    assert!(writes(&dev).is_empty());
    assert_eq!(sent.len(), result.requests.len());
    let holding = &result.ranges[0].cells;
    assert_eq!(holding[25], (25, Cell::Exception(2)));
    assert!(holding.iter().filter(|(a, _)| *a != 25).all(|(_, c)| matches!(c, Cell::Register(_))));
    assert_eq!(result.ranges[2].cells[3], (3, Cell::Bit(true)));
    assert_eq!(dev.lock().unwrap().connects.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn req_fld_002_requests_are_spaced_by_at_least_the_minimum_interval() {
    let dev = seeded();
    let target = Target { interval: Millis::ONE, ..in_memory() };
    let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 63 }], at: None };
    let line = Mbap::new(connect_in_memory(&dev).await.unwrap(), 1, Duration::from_secs(1));
    scan(line, &target, job).await;
    let at: Vec<_> = dev.lock().unwrap().requests.iter().map(|r| r.at).collect();
    assert!(at.len() >= 4, "{}", at.len());
    for pair in at.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= Duration::from_millis(100), "requests {gap:?} apart");
    }
}

#[tokio::test(start_paused = true)]
async fn req_fld_002_a_device_that_refuses_everything_gets_no_more_than_the_cap() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.exceptions = (0..256).map(|a| (Table::Holding, a)).collect();
    }
    let stream = connect_in_memory(&dev).await.unwrap();
    let target = in_memory();
    let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 255 }], at: None };
    let line = Mbap::new(stream, 1, Duration::from_secs(1));
    let result = scan(line, &target, job).await;
    assert!(result.capped);
    assert_eq!(functions(&dev).len(), MAX_REQUESTS);
    assert!(result.ranges[0].cells.iter().any(|(_, c)| *c == Cell::NotScanned));
}

#[tokio::test]
async fn a_device_that_does_not_answer_stops_the_scan_after_one_timeout() {
    let dev = seeded();
    dev.lock().unwrap().hang = true;
    let address = listen(dev.clone()).await;
    let mut target = target(address);
    target.timeout = Millis::from_ms(200);
    let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 63 }], at: None };
    let result = scan(connected(&target).await, &target, job).await;
    assert_eq!(result.requests.len(), 1);
    assert!(result.stopped.is_some());
    assert_eq!(functions(&dev).len(), 1);
}

#[tokio::test]
async fn a_device_that_refuses_the_connection_is_reported_with_nothing_scanned() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 3 }], at: None };
    let result = probe(&target(address), job).await;
    assert!(result.requests.is_empty());
    assert!(result.stopped.as_deref().is_some_and(|why| why.starts_with("cannot connect to 127.0.0.1:")), "{:?}", result.stopped);
    assert!(result.ranges[0].cells.iter().all(|(_, c)| *c == Cell::NotScanned));
}
