mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::{device, encode, listen, next_event, next_reading, number, point, requests, InMemory, ILLEGAL_DATA_ADDRESS};
use iron_domain::decode::ByteOrder;
use iron_domain::path::{Alias, EdgeId};
use iron_domain::poll::{Limits, Outcome, PlanError};
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::health::system_tags;
use iron_drivers::modbus::{spawn, ConfigError, ConnectionConfig, Event, PointConfig, Tcp, DEVICE_EXCEPTION, UNIT_MISMATCH};
use tokio::sync::mpsc;
use tokio::time::Instant;

fn alias(name: &str) -> Alias {
    Alias::parse(name).unwrap()
}

fn edge(name: &str) -> EdgeId {
    EdgeId::parse(name).unwrap()
}

fn quick() -> Backoff {
    Backoff::new(Duration::from_millis(10), Duration::from_millis(40), 7)
}

fn config() -> ConnectionConfig {
    let mut config = ConnectionConfig::new(&alias("plc_01"));
    config.timeout = Duration::from_millis(500);
    config
}

fn tcp(address: std::net::SocketAddr) -> Tcp {
    assert!(address.ip().is_loopback());
    Tcp { host: address.ip().to_string(), port: address.port() }
}

#[tokio::test]
async fn req_drv_003_adjacent_points_share_one_request_per_table() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.holding[0] = 0xFFFF;
        d.holding[1] = 7;
        d.holding[2..4].copy_from_slice(&encode(TagType::Float32, ByteOrder::Abcd, 21.5));
        d.holding[10] = 0b1000;
        d.input[0] = 300;
        d.coils[0] = true;
        d.coils[2] = true;
        d.discrete[5] = true;
    }
    let address = listen(dev.clone()).await;
    let mut status_bit = point(Table::Holding, 10, TagType::Bool);
    status_bit.bit = Some(3);
    let points = vec![
        point(Table::Holding, 0, TagType::Int16),
        point(Table::Holding, 1, TagType::Uint16),
        point(Table::Holding, 2, TagType::Float32),
        status_bit,
        point(Table::Input, 0, TagType::Int16),
        point(Table::Coil, 0, TagType::Bool),
        point(Table::Coil, 1, TagType::Bool),
        point(Table::Coil, 2, TagType::Bool),
        point(Table::Discrete, 5, TagType::Bool),
    ];
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), points, tcp(address), tx, quick()).unwrap();
    let mut outcomes = Vec::new();
    for _ in 0..5 {
        outcomes.extend(next_reading(&mut rx).await.1);
    }
    connection.stop();
    assert_eq!(requests(&dev)[..5], [(1, 0, 3), (2, 5, 1), (3, 0, 4), (3, 10, 1), (4, 0, 1)]);
    outcomes.sort_by_key(|(i, _)| *i);
    let want = [
        Value::Number(-1.0),
        Value::Number(7.0),
        Value::Number(21.5),
        Value::Bool(true),
        Value::Number(300.0),
        Value::Bool(true),
        Value::Bool(false),
        Value::Bool(true),
        Value::Bool(true),
    ];
    let got: Vec<Outcome> = outcomes.iter().map(|(_, o)| *o).collect();
    assert_eq!(got, want.map(Outcome::Value));
}

#[tokio::test]
async fn req_drv_003_a_block_stops_at_max_block() {
    let dev = device();
    let address = listen(dev.clone()).await;
    let points: Vec<PointConfig> = (0..130).map(|a| point(Table::Holding, a, TagType::Int16)).collect();
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), points, tcp(address), tx, quick()).unwrap();
    let first = next_reading(&mut rx).await.1;
    let second = next_reading(&mut rx).await.1;
    connection.stop();
    assert_eq!(requests(&dev)[..2], [(3, 0, 125), (3, 125, 5)]);
    assert_eq!((first.len(), second.len()), (125, 5));
}

#[tokio::test]
async fn req_drv_002_a_value_at_the_block_boundary_is_read_whole() {
    let dev = device();
    dev.lock().unwrap().holding[124..126].copy_from_slice(&encode(TagType::Float32, ByteOrder::Abcd, -3.25));
    let address = listen(dev.clone()).await;
    let mut points: Vec<PointConfig> = (0..124).map(|a| point(Table::Holding, a, TagType::Int16)).collect();
    points.push(point(Table::Holding, 124, TagType::Float32));
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), points, tcp(address), tx, quick()).unwrap();
    next_reading(&mut rx).await;
    let (_, outcomes) = next_reading(&mut rx).await;
    connection.stop();
    assert_eq!(requests(&dev)[..2], [(3, 0, 124), (3, 124, 2)]);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(number(&outcomes[0].1), -3.25);
}

#[test]
fn req_drv_020_a_value_wider_than_max_block_refuses_the_connection() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _guard = runtime.enter();
    let mut cfg = config();
    cfg.limits = Limits { max_block: 2, max_gap: 0 };
    let (tx, _rx) = mpsc::channel(1);
    let refused = spawn(cfg, vec![point(Table::Holding, 0, TagType::Float64)], Tcp { host: "127.0.0.1".into(), port: 9 }, tx, quick());
    let errors = refused.err().expect("a float64 cannot be read with max_block 2");
    assert_eq!(errors, [ConfigError::Plan(PlanError::WiderThanBlock { point: 0, width: 4, limit: 2 })]);
}

#[tokio::test]
async fn req_drv_029_a_zero_scan_rate_refuses_the_connection() {
    let (tx, _rx) = mpsc::channel(1);
    let zero = PointConfig { scan_rate: Duration::ZERO, ..point(Table::Holding, 1, TagType::Int16) };
    let refused =
        spawn(config(), vec![point(Table::Holding, 0, TagType::Int16), zero], Tcp { host: "127.0.0.1".into(), port: 9 }, tx, quick());
    assert_eq!(refused.err().expect("a zero scan rate is refused"), [ConfigError::ZeroScanRate { point: 1 }]);
}

#[tokio::test]
async fn req_drv_010_every_byte_order_of_every_multi_register_type() {
    let dev = device();
    let orders = [ByteOrder::Abcd, ByteOrder::Cdab, ByteOrder::Badc, ByteOrder::Dcba];
    let cases = [
        (TagType::Int32, -123_456.0),
        (TagType::Uint32, 3_000_000_000.0),
        (TagType::Float32, 123.456_001_281_738_28),
        (TagType::Float64, -98_765.432_1),
    ];
    let mut points = Vec::new();
    let mut want = Vec::new();
    for (k, (ty, value)) in cases.iter().enumerate() {
        for (j, order) in orders.iter().enumerate() {
            let address = u16::try_from(k * 16 + j * 4).unwrap();
            let words = encode(*ty, *order, *value);
            dev.lock().unwrap().holding[usize::from(address)..usize::from(address) + words.len()].copy_from_slice(&words);
            let mut p = point(Table::Holding, address, *ty);
            p.order = Some(*order);
            points.push(p);
            want.push(*value);
        }
    }
    dev.lock().unwrap().holding[100..102].copy_from_slice(&encode(TagType::Float32, ByteOrder::Cdab, 1.5));
    points.push(point(Table::Holding, 100, TagType::Float32));
    want.push(1.5);
    let address = listen(dev.clone()).await;
    let mut cfg = config();
    cfg.order = ByteOrder::Cdab;
    cfg.limits.max_gap = 16;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(cfg, points, tcp(address), tx, quick()).unwrap();
    let mut got = Vec::new();
    while got.len() < want.len() {
        got.extend(next_reading(&mut rx).await.1);
    }
    connection.stop();
    got.sort_by_key(|(i, _)| *i);
    for ((i, outcome), value) in got.iter().zip(&want) {
        assert!((number(outcome) - value).abs() < 1e-6, "point {i}: {outcome:?} != {value}");
    }
}

#[tokio::test]
async fn req_drv_011_one_timestamp_per_response() {
    let dev = device();
    let address = listen(dev.clone()).await;
    let points: Vec<PointConfig> = [0, 1, 2, 50, 51].iter().map(|a| point(Table::Input, *a, TagType::Uint16)).collect();
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), points, tcp(address), tx, quick()).unwrap();
    let first = next_reading(&mut rx).await.1;
    let second = next_reading(&mut rx).await.1;
    connection.stop();
    assert_eq!(requests(&dev)[..2], [(4, 0, 3), (4, 50, 2)]);
    let ids = |r: &[(usize, Outcome)]| r.iter().map(|(i, _)| *i).collect::<Vec<_>>();
    assert_eq!((ids(&first), ids(&second)), (vec![0, 1, 2], vec![3, 4]));
}

#[tokio::test]
async fn req_drv_004_an_exception_isolates_the_block_and_names_the_address() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.exceptions.push((Table::Holding, 4));
        d.holding[3] = 30;
        d.holding[5] = 50;
    }
    let address = listen(dev.clone()).await;
    let points: Vec<PointConfig> =
        (3..6).map(|a| PointConfig { scan_rate: Duration::from_millis(50), ..point(Table::Holding, a, TagType::Int16) }).collect();
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), points, tcp(address), tx, quick()).unwrap();
    let mut events = Vec::new();
    for _ in 0..9 {
        events.push(next_event(&mut rx).await);
    }
    connection.stop();
    assert_eq!(requests(&dev)[..6], [(3, 3, 3), (3, 3, 1), (3, 4, 1), (3, 5, 1), (3, 3, 1), (3, 4, 1)]);
    let exception = |start, count| Event::Notice {
        connection: "plc_01".into(),
        what: DEVICE_EXCEPTION,
        detail: format!("table=holding start={start} count={count} code={ILLEGAL_DATA_ADDRESS}"),
        payload: None,
        repeats: 0,
    };
    assert_eq!(events[0], exception(3, 3));
    let Event::Reading { outcomes, .. } = &events[1] else { panic!("{:?}", events[1]) };
    assert_eq!(outcomes, &[0, 1, 2].map(|i| (i, Outcome::Exception(ILLEGAL_DATA_ADDRESS))));
    let Event::Reading { outcomes, .. } = &events[2] else { panic!("{:?}", events[2]) };
    assert_eq!(outcomes, &[(0, Outcome::Value(Value::Number(30.0)))]);
    assert_eq!(events[3], exception(4, 1));
    let Event::Reading { outcomes, .. } = &events[5] else { panic!("{:?}", events[5]) };
    assert_eq!(outcomes, &[(2, Outcome::Value(Value::Number(50.0)))]);
    assert_eq!(events[7], exception(4, 1));
}

#[tokio::test]
async fn req_drv_018_a_response_to_an_earlier_request_is_discarded() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.stale_first = true;
        d.holding[0] = 1234;
    }
    let address = listen(dev.clone()).await;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), vec![point(Table::Holding, 0, TagType::Uint16)], tcp(address), tx, quick()).unwrap();
    let (_, outcomes) = next_reading(&mut rx).await;
    connection.stop();
    assert_eq!(outcomes, [(0, Outcome::Value(Value::Number(1234.0)))]);
    assert_eq!(dev.lock().unwrap().connects.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn req_drv_018_an_answer_that_comes_after_the_timeout_is_never_the_answer_to_another_request() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.answer_delays = [0, 700, 0, 0, 400, 700, 0].into_iter().cycle().take(70).map(Duration::from_millis).collect();
        for address in [100, 200, 300, 400] {
            d.holding[address] = address as u16;
        }
    }
    let cfg = ConnectionConfig { timeout: Duration::from_millis(500), retries: 1, ..config() };
    let points = [100, 200, 300, 400].map(|address| point(Table::Holding, address, TagType::Uint16));
    let (tx, mut rx) = mpsc::channel(256);
    let _connection = spawn(cfg, points.to_vec(), InMemory(dev.clone()), tx, quick()).unwrap();
    for _ in 0..40 {
        for (point, outcome) in next_reading(&mut rx).await.1 {
            assert_eq!(outcome, Outcome::Value(Value::Number(f64::from(points[point].address))));
        }
    }
    assert!(dev.lock().unwrap().requests.len() > 45, "some answers came after the timeout and were asked for again");
    assert_eq!(dev.lock().unwrap().connects.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn req_cmd_033_a_modbus_value_is_stamped_when_it_arrives_and_is_as_old_as_its_request() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(300);
    let (tx, mut rx) = mpsc::channel(64);
    let _connection = spawn(config(), vec![point(Table::Holding, 0, TagType::Uint16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let Event::Reading { at, sampled, .. } = next_event(&mut rx).await else { panic!("not a reading") };
    let sent = dev.lock().unwrap().requests[0].at;
    assert_eq!((at, sampled), (sent + Duration::from_millis(300), Some(sent)));
}

#[tokio::test]
async fn req_drv_018_a_malformed_response_is_a_failed_read_and_reconnects() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.corrupt_next = 1;
        d.holding[0] = 77;
    }
    let address = listen(dev.clone()).await;
    let mut cfg = config();
    cfg.retries = 0;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(cfg, vec![point(Table::Holding, 0, TagType::Uint16)], tcp(address), tx, quick()).unwrap();
    let (_, failed) = next_reading(&mut rx).await;
    let (_, recovered) = next_reading(&mut rx).await;
    connection.stop();
    assert_eq!(failed, [(0, Outcome::Timeout)]);
    assert_eq!(recovered, [(0, Outcome::Value(Value::Number(77.0)))]);
    assert_eq!(dev.lock().unwrap().connects.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn req_drv_005_024_a_slow_device_overruns_without_queueing_scans() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(1500);
    let mut cfg = config();
    cfg.timeout = Duration::from_secs(5);
    let (tx, rx) = mpsc::channel(64);
    let start = Instant::now();
    let connection = spawn(cfg, vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(9900)).await;
    let at: Vec<u128> = dev.lock().unwrap().requests.iter().map(|r| (r.at - start).as_millis()).collect();
    assert_eq!(at, [0, 2000, 4000, 6000, 8000]);
    assert_eq!(connection.health().overruns(), 5);
    assert_eq!(seen.lock().unwrap().len(), 5);
    let [_, overruns] = system_tags(&edge("edge_1"), &alias("plc_01"), &connection.health());
    assert_eq!(overruns.value, Value::Number(5.0));
}

#[tokio::test(start_paused = true)]
async fn req_drv_005_024_a_fast_device_never_overruns() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(999);
    let mut cfg = config();
    cfg.timeout = Duration::from_secs(5);
    let (tx, rx) = mpsc::channel(64);
    let start = Instant::now();
    let connection = spawn(cfg, vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let _seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(4500)).await;
    let at: Vec<u128> = dev.lock().unwrap().requests.iter().map(|r| (r.at - start).as_millis()).collect();
    assert_eq!(at, [0, 1000, 2000, 3000, 4000]);
    assert_eq!(connection.health().overruns(), 0);
}

#[tokio::test(start_paused = true)]
async fn req_drv_006_a_hung_device_does_not_delay_another_connection() {
    let hung = device();
    hung.lock().unwrap().hang = true;
    let healthy = device();
    let fast = |a| PointConfig { scan_rate: Duration::from_millis(100), ..point(Table::Holding, a, TagType::Int16) };
    let mut cfg = config();
    cfg.timeout = Duration::from_secs(1);
    let (tx_hung, mut rx_hung) = mpsc::channel(64);
    let (tx_ok, rx_ok) = mpsc::channel(256);
    let start = Instant::now();
    let a = spawn(cfg.clone(), vec![fast(0), fast(1)], InMemory(hung.clone()), tx_hung, quick()).unwrap();
    let b = spawn(ConnectionConfig { alias: alias("plc_02"), ..cfg }, vec![fast(0)], InMemory(healthy.clone()), tx_ok, quick()).unwrap();
    let _seen = common::drain(rx_ok);
    let (_, timed_out) = next_reading(&mut rx_hung).await;
    assert_eq!(timed_out, [(0, Outcome::Timeout), (1, Outcome::Timeout)]);
    assert_eq!((Instant::now() - start).as_millis(), 2000);
    tokio::time::sleep(Duration::from_millis(2950)).await;
    let at: Vec<u128> = healthy.lock().unwrap().requests.iter().map(|r| (r.at - start).as_millis()).collect();
    assert_eq!(at, (0..50).map(|k| k * 100).collect::<Vec<u128>>());
    assert_eq!(b.health().overruns(), 0);
    assert!(b.health().online());
    assert!(!a.health().online());
    assert!(hung.lock().unwrap().connects.len() >= 2);
}

#[tokio::test(start_paused = true)]
async fn req_drv_025_reconnect_backs_off_exponentially_with_jitter_up_to_the_cap() {
    let dev = device();
    dev.lock().unwrap().refuse_connects = 9;
    dev.lock().unwrap().holding[0] = 5;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(
        config(),
        vec![point(Table::Holding, 0, TagType::Int16)],
        InMemory(dev.clone()),
        tx,
        Backoff::new(Duration::from_millis(500), Duration::from_secs(30), 42),
    )
    .unwrap();
    let (_, unreachable) = next_reading(&mut rx).await;
    assert_eq!(unreachable, [(0, Outcome::Unreachable)]);
    let (_, recovered) = next_reading(&mut rx).await;
    assert_eq!(recovered, [(0, Outcome::Value(Value::Number(5.0)))]);
    assert!(connection.health().online());
    let connects = dev.lock().unwrap().connects.clone();
    assert_eq!(connects.len(), 10);
    let mut ceiling = 500u128;
    let mut distinct = BTreeSet::new();
    for pair in connects.windows(2) {
        let waited = (pair[1] - pair[0]).as_millis();
        assert!(waited >= ceiling / 2 && waited <= ceiling, "waited {waited}ms, ceiling {ceiling}ms");
        distinct.insert(waited * 1000 / ceiling);
        ceiling = (ceiling * 2).min(30_000);
    }
    assert!(distinct.len() > 3, "jitter must vary the delays: {distinct:?}");
    assert_eq!(ceiling, 30_000);
}

#[tokio::test(start_paused = true)]
async fn req_drv_025_026_a_disconnect_during_a_request_is_a_missed_scan_then_reconnects_at_the_initial_delay() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.refuse_connects = 3;
        d.close_on_request = Some(2);
        d.holding[0] = 9;
    }
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(
        config(),
        vec![point(Table::Holding, 0, TagType::Int16)],
        InMemory(dev.clone()),
        tx,
        Backoff::new(Duration::from_millis(500), Duration::from_secs(30), 1),
    )
    .unwrap();
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Unreachable)]);
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Value(Value::Number(9.0)))]);
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Timeout)]);
    assert!(!connection.health().online());
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Value(Value::Number(9.0)))]);
    let connects = dev.lock().unwrap().connects.clone();
    assert_eq!(connects.len(), 5);
    let waited = (connects[4] - connects[3]).as_millis();
    assert!((1250..=1500).contains(&waited), "reconnected after {waited}ms");
}

#[tokio::test(start_paused = true)]
async fn req_drv_007_a_panic_is_contained_and_the_task_restarts() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.panic_connects = 1;
        d.holding[0] = 11;
    }
    let other = device();
    let (tx, mut rx) = mpsc::channel(64);
    let (tx_other, rx_other) = mpsc::channel(64);
    let start = Instant::now();
    let connection = spawn(config(), vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let neighbour = spawn(
        ConnectionConfig { alias: alias("plc_02"), ..config() },
        vec![point(Table::Holding, 0, TagType::Int16)],
        InMemory(other.clone()),
        tx_other,
        quick(),
    )
    .unwrap();
    let _seen = common::drain(rx_other);
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Unreachable)]);
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Value(Value::Number(11.0)))]);
    assert_eq!(connection.health().restarts(), 1);
    assert_eq!(dev.lock().unwrap().connects.len(), 2);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let at: Vec<u128> = other.lock().unwrap().requests.iter().map(|r| (r.at - start).as_millis()).collect();
    assert_eq!(at, [0, 1000, 2000]);
    assert_eq!(neighbour.health().restarts(), 0);
}

#[tokio::test(start_paused = true)]
async fn req_drv_019_system_tags_follow_the_connection_health() {
    let dev = device();
    dev.lock().unwrap().refuse_connects = 1;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(config(), vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let [online, overruns] = system_tags(&edge("edge_1"), &alias("plc_01"), &connection.health());
    assert_eq!(
        (online.path.as_str(), online.ty, online.value),
        ("_iron.edge_1.connections.plc_01.online", TagType::Bool, Value::Bool(false))
    );
    assert_eq!(
        (overruns.path.as_str(), overruns.ty, overruns.value),
        ("_iron.edge_1.connections.plc_01.overruns", TagType::Uint32, Value::Number(0.0))
    );
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Unreachable)]);
    next_reading(&mut rx).await;
    let [online, _] = system_tags(&edge("edge_1"), &alias("plc_01"), &connection.health());
    assert_eq!(online.value, Value::Bool(true));
    let [literal, _] = system_tags(&edge("edge_1"), &Alias::of_host("192.168.10.20"), &connection.health());
    assert_eq!(literal.path.as_str(), "_iron.edge_1.connections.ip_192_168_10_20.online");
}

fn every(period_ms: u64, address: u16) -> PointConfig {
    PointConfig { scan_rate: Duration::from_millis(period_ms), ..point(Table::Holding, address, TagType::Int16) }
}

fn outcomes_of(events: &[Event], point: usize) -> Vec<Outcome> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Reading { outcomes, .. } => outcomes.iter().find(|(i, _)| *i == point).map(|(_, o)| *o),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn req_drv_026_a_hung_device_gives_every_scan_group_an_outcome() {
    let dev = device();
    dev.lock().unwrap().hang = true;
    let (tx, rx) = mpsc::channel(256);
    let connection = spawn(config(), vec![every(100, 0), every(5000, 10)], InMemory(dev.clone()), tx, quick()).unwrap();
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_secs(12)).await;
    connection.stop();
    let events = seen.lock().unwrap().clone();
    let slow = outcomes_of(&events, 1);
    assert!(slow.len() >= 5, "the 5s point got {slow:?}");
    assert!(slow.iter().all(|o| *o == Outcome::Timeout), "{slow:?}");
    assert_eq!(outcomes_of(&events, 0).len(), slow.len());
}

#[tokio::test(start_paused = true)]
async fn req_drv_026_a_request_is_sent_one_plus_retries_times() {
    let dev = device();
    dev.lock().unwrap().hang = true;
    let mut cfg = config();
    cfg.timeout = Duration::from_secs(1);
    cfg.retries = 2;
    let (tx, mut rx) = mpsc::channel(64);
    let start = Instant::now();
    let connection = spawn(cfg, vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Timeout)]);
    assert_eq!((Instant::now() - start).as_millis(), 3000);
    connection.stop();
    let at: Vec<u128> = dev.lock().unwrap().requests.iter().map(|r| (r.at - start).as_millis()).collect();
    assert_eq!(at, [0, 1000, 2000]);
}

#[tokio::test(start_paused = true)]
async fn req_drv_027_one_request_in_flight() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(300);
    let (tx, rx) = mpsc::channel(64);
    let start = Instant::now();
    let connection = spawn(config(), vec![every(1000, 0), every(2000, 50)], InMemory(dev.clone()), tx, quick()).unwrap();
    let _seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(1900)).await;
    connection.stop();
    let requests: Vec<(u16, u128)> = dev.lock().unwrap().requests.iter().map(|r| (r.start, (r.at - start).as_millis())).collect();
    assert_eq!(requests, [(0, 0), (50, 300), (0, 1000)]);
}

async fn block_with_exception(code: u8) -> (Vec<(u8, u16, u16)>, Vec<Event>) {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.exceptions.push((Table::Holding, 4));
        d.exception_code = code;
    }
    let (tx, rx) = mpsc::channel(64);
    let connection = spawn(config(), vec![every(1000, 3), every(1000, 4), every(1000, 5)], InMemory(dev.clone()), tx, quick()).unwrap();
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    connection.stop();
    let events = seen.lock().unwrap().clone();
    (requests(&dev), events)
}

#[tokio::test(start_paused = true)]
async fn req_drv_022_a_busy_device_is_a_missed_scan_and_the_block_stays_whole() {
    let (requests, events) = block_with_exception(0x06).await;
    assert_eq!(requests, [(3, 3, 3), (3, 3, 3)]);
    assert_eq!(outcomes_of(&events, 0), [Outcome::Timeout, Outcome::Timeout]);
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Notice { what: DEVICE_EXCEPTION, detail, .. } if detail.contains("start=3 count=3 code=6"))));
}

#[tokio::test(start_paused = true)]
async fn req_drv_022_an_unavailable_gateway_path_is_unreachable() {
    let (requests, events) = block_with_exception(0x0A).await;
    assert_eq!(requests, [(3, 3, 3), (3, 3, 3)]);
    assert_eq!(outcomes_of(&events, 2), [Outcome::Unreachable, Outcome::Unreachable]);
}

#[tokio::test(start_paused = true)]
async fn req_drv_022_a_server_failure_is_bad_and_the_block_stays_whole() {
    let (requests, events) = block_with_exception(0x04).await;
    assert_eq!(requests, [(3, 3, 3), (3, 3, 3)]);
    assert_eq!(outcomes_of(&events, 1), [Outcome::Exception(0x04), Outcome::Exception(0x04)]);
}

#[tokio::test(start_paused = true)]
async fn req_drv_022_illegal_data_value_isolates_like_an_illegal_address() {
    let (requests, _) = block_with_exception(0x03).await;
    assert_eq!(requests, [(3, 3, 3), (3, 3, 1), (3, 4, 1), (3, 5, 1)]);
}

#[tokio::test(start_paused = true)]
async fn req_drv_023_isolated_points_rejoin_after_ten_clean_reads() {
    let dev = device();
    dev.lock().unwrap().exceptions.push((Table::Holding, 4));
    let (tx, mut rx) = mpsc::channel(256);
    let connection = spawn(config(), vec![every(1000, 3), every(1000, 4), every(1000, 5)], InMemory(dev.clone()), tx, quick()).unwrap();
    next_reading(&mut rx).await;
    dev.lock().unwrap().exceptions.clear();
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(11_500)).await;
    connection.stop();
    let got = requests(&dev);
    assert_eq!(got.len(), 1 + 10 * 3 + 1, "{got:?}");
    assert_eq!(got[0], (3, 3, 3));
    assert!(got[1..31].iter().all(|r| r.2 == 1), "{got:?}");
    assert_eq!(got[31], (3, 3, 3));
    assert!(outcomes_of(&seen.lock().unwrap(), 1).iter().all(|o| *o == Outcome::Value(Value::Number(0.0))));
}

#[tokio::test(start_paused = true)]
async fn req_drv_018_another_unit_id_is_accepted_and_reported_once() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.unit = 0xFF;
        d.holding[0] = 42;
    }
    let (tx, rx) = mpsc::channel(64);
    let connection = spawn(config(), vec![point(Table::Holding, 0, TagType::Int16)], InMemory(dev.clone()), tx, quick()).unwrap();
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    connection.stop();
    let events = seen.lock().unwrap().clone();
    assert_eq!(outcomes_of(&events, 0), [Outcome::Value(Value::Number(42.0)); 3]);
    let mismatches: Vec<&Event> = events.iter().filter(|e| matches!(e, Event::Notice { what: UNIT_MISMATCH, .. })).collect();
    assert_eq!(
        mismatches,
        [&Event::Notice {
            connection: "plc_01".into(),
            what: UNIT_MISMATCH,
            detail: "requested=1 answered=255".into(),
            payload: None,
            repeats: 0
        }]
    );
    assert_eq!(dev.lock().unwrap().connects.len(), 1);
}

#[test]
fn req_drv_021_025_invalid_configuration_is_refused() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _guard = runtime.enter();
    let attempt = |cfg: ConnectionConfig, points: Vec<PointConfig>| {
        let (tx, _rx) = mpsc::channel(1);
        spawn(cfg, points, Tcp { host: "127.0.0.1".into(), port: 9 }, tx, quick()).err().expect("refused")
    };
    let mut high_bit = point(Table::Holding, 0, TagType::Bool);
    high_bit.bit = Some(16);
    let mut coil_bit = point(Table::Coil, 0, TagType::Bool);
    coil_bit.bit = Some(1);
    assert_eq!(
        attempt(config(), vec![high_bit, coil_bit]),
        [ConfigError::BitOutOfRange { point: 0, bit: 16 }, ConfigError::BitOnBitTable { point: 1 }]
    );
    let mut zero = config();
    zero.timeout = Duration::ZERO;
    assert_eq!(attempt(zero, vec![point(Table::Holding, 0, TagType::Int16)]), [ConfigError::ZeroTimeout]);
    let mut wide = config();
    wide.limits.max_block = 126;
    assert_eq!(attempt(wide, vec![point(Table::Holding, 0, TagType::Int16)]), [ConfigError::Plan(PlanError::MaxBlock { max_block: 126 })]);
}

#[tokio::test(start_paused = true)]
async fn the_supervisor_stops_when_nobody_listens_during_an_outage() {
    let dev = device();
    dev.lock().unwrap().refuse_connects = usize::MAX;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(
        config(),
        vec![point(Table::Holding, 0, TagType::Int16)],
        InMemory(dev.clone()),
        tx,
        Backoff::new(Duration::from_secs(10), Duration::from_secs(30), 1),
    )
    .unwrap();
    assert_eq!(next_reading(&mut rx).await.1, [(0, Outcome::Unreachable)]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(rx);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(connection.is_finished());
    let attempts = dev.lock().unwrap().connects.len();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(dev.lock().unwrap().connects.len(), attempts);
}

#[tokio::test(start_paused = true)]
async fn req_drv_023_a_rejoin_attempt_never_costs_healthy_points_their_quality() {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.exceptions.push((Table::Holding, 1));
        d.holding[0] = 10;
        d.holding[2] = 20;
    }
    let mut cfg = config();
    cfg.limits.max_gap = 1;
    let (tx, mut rx) = mpsc::channel(4096);
    let connection = spawn(cfg, vec![every(1000, 0), every(1000, 2)], InMemory(dev.clone()), tx, quick()).unwrap();
    let (_, first) = next_reading(&mut rx).await;
    assert_eq!(first, [(0, Outcome::Exception(ILLEGAL_DATA_ADDRESS)), (1, Outcome::Exception(ILLEGAL_DATA_ADDRESS))]);
    let seen = common::drain(rx);
    tokio::time::sleep(Duration::from_secs(400)).await;
    connection.stop();
    let events = seen.lock().unwrap().clone();
    let rejoins = requests(&dev).iter().filter(|r| r.2 == 3).count();
    assert!(rejoins >= 5, "{rejoins} rejoin attempts");
    for (point, value) in [(0, 10.0), (1, 20.0)] {
        let outcomes = outcomes_of(&events, point);
        assert!(outcomes.len() >= 399, "point {point}: {} outcomes", outcomes.len());
        assert!(outcomes.iter().all(|o| *o == Outcome::Value(Value::Number(value))), "point {point}: {outcomes:?}");
    }
    assert_eq!(connection.health().overruns(), 0);
}
