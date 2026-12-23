mod common;

use std::collections::BTreeSet;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use common::{device, next_event, next_reading, point, soon, Shared};
use iron_config::model::Connection as Declared;
use iron_config::protocol::{self, modbus, Protocol};
use iron_domain::link::{Link, Parity, SerialLine};
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::probe::{Cell, Job, Range, Target};
use iron_domain::source::Table;
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::modbus::bus::{Bus, OnBus, SILENT_PORT_REOPENED_AFTER};
use iron_drivers::modbus::client::ReadError;
use iron_drivers::modbus::ledger::Request;
use iron_drivers::modbus::pdu::Reply;
use iron_drivers::modbus::port::{explain, Port};
use iron_drivers::modbus::rtu::{find_answer, wrap, Pace};
use iron_drivers::modbus::{spawn_writable, write_channel, ConnectionConfig, Connector, PointConfig, WriteData, WriteOutcome, Writer};
use iron_drivers::modbus::{ANSWER_AFTER_THE_TIMEOUT, NOISE_BEFORE_EVERY_ANSWER, PORT_NOT_OPENED, UNREADABLE_ANSWER};
use iron_drivers::writes::NotWritten;
use iron_drivers::{Connection, Event, Point};
use iron_testkit::dir::TempDir;
use iron_testkit::modbus_rtu::{Faults, Heard, Pty, RtuLine};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::Instant;

const TIMEOUT: Duration = Duration::from_millis(200);
const RECOVERS_WITHIN: Duration = Duration::from_secs(10);
const SCAN: Duration = Duration::from_secs(1);

static ONE_TEST_AT_A_TIME_USES_PORTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Cable(Arc<RtuLine>);

impl Connector for Cable {
    type Stream = DuplexStream;

    async fn connect(&self) -> io::Result<DuplexStream> {
        if self.0.unplugged.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(self.0.connect_in_memory())
    }
}

type TestBus = Arc<Bus<Cable>>;

fn bus(line: &Arc<RtuLine>) -> TestBus {
    Bus::new(Cable(Arc::clone(line)), Pace::of_baud(9600), |_, _| None)
}

fn unit(address: u8, delay_ms: u64) -> Shared {
    let shared = device();
    {
        let mut d = shared.lock().unwrap();
        d.unit = address;
        d.delay = Duration::from_millis(delay_ms);
        d.holding = (0..=u16::MAX).map(|a| a ^ u16::from(address) << 8).collect();
    }
    shared
}

struct Polled {
    unit: u8,
    points: Vec<PointConfig>,
    events: mpsc::Receiver<Event>,
    writer: Writer,
    connection: Connection,
}

fn poll(bus: &TestBus, unit: u8, addresses: &[u16], retries: u32) -> Polled {
    poll_reconnecting_within(bus, unit, addresses, retries, Duration::from_secs(30))
}

fn poll_reconnecting_within(bus: &TestBus, unit: u8, addresses: &[u16], retries: u32, longest_backoff: Duration) -> Polled {
    let mut config = ConnectionConfig::new(&Alias::parse(&format!("unit_{unit}")).unwrap());
    config.unit = unit;
    config.timeout = TIMEOUT;
    config.retries = retries;
    config.limits.max_block = 1;
    let points: Vec<PointConfig> =
        addresses.iter().map(|a| PointConfig { scan_rate: SCAN, ..point(Table::Holding, *a, TagType::Uint16) }).collect();
    let (tx, events) = mpsc::channel(4096);
    let (writer, writes) = write_channel();
    let backoff = Backoff::new(Duration::from_millis(500), longest_backoff, u64::from(unit));
    let connection = spawn_writable(config, points.clone(), OnBus(Arc::clone(bus)), tx, backoff, writes).unwrap();
    Polled { unit, points, events, writer, connection }
}

impl Polled {
    fn outcomes(&mut self) -> Vec<(Instant, usize, Outcome)> {
        let mut seen = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            if let Event::Reading { at, outcomes, .. } = event {
                seen.extend(outcomes.into_iter().map(|(i, o)| (at, i, o)));
            }
        }
        seen
    }

    fn own_values(&mut self) -> Vec<Instant> {
        let mut good = Vec::new();
        for (at, i, outcome) in self.outcomes() {
            if let Outcome::Value(value) = outcome {
                let own = self.points[i].address ^ u16::from(self.unit) << 8;
                assert_eq!(value, Value::Number(f64::from(own)), "unit {} point {i} holds another register's value", self.unit);
                good.push(at);
            }
        }
        good
    }
}

fn hex(text: &serde_json::Value) -> Vec<u8> {
    text.as_str().unwrap().split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

fn number(value: &serde_json::Value) -> u8 {
    u8::try_from(value.as_u64().unwrap()).unwrap()
}

#[test]
fn req_drv_076_rtu_frames_and_answers_match_the_vectors() {
    let vectors = iron_testkit::repo::vector("modbus-rtu.yaml");
    for case in vectors["requests"].as_array().unwrap() {
        assert_eq!(wrap(number(&case["unit"]), &hex(&case["pdu"])), hex(&case["frame"]), "{case}");
    }
    let answers = vectors["answers"].as_array().unwrap();
    assert!(answers.len() >= 12);
    for case in answers {
        let request = hex(&case["pdu"]);
        let answer_len = match request[0] {
            1..=4 => 2 + 2 * usize::from(request[4]),
            _ => 5,
        };
        let want = (case["answer"] != "none").then(|| hex(&case["answer"]));
        assert_eq!(
            find_answer(&hex(&case["arrives"]), number(&case["unit"]), &Request { pdu: request, answer_len }).map(|(_, answer)| answer),
            want,
            "{}",
            case["name"]
        );
    }
}

#[test]
fn req_drv_077_the_line_is_silent_for_three_and_a_half_characters() {
    assert_eq!(Pace::of_baud(9600).silence, Duration::from_nanos(4_010_415));
    assert_eq!(Pace::of_baud(1200).silence.as_millis(), 32);
    assert_eq!(Pace::of_baud(115_200).silence, Duration::from_micros(1750));
}

#[tokio::test(start_paused = true)]
async fn req_drv_076_fragments_noise_and_echo_do_not_lose_an_answer() {
    let faults = [
        Faults { fragment: Some(1), ..Faults::default() },
        Faults { noise_before_answer: vec![0x00, 0xFF, 0x01], ..Faults::default() },
        Faults { echo_requests: true, ..Faults::default() },
    ];
    for fault in faults {
        let line = RtuLine::of(vec![unit(1, 10)]);
        let name = format!("{fault:?}");
        *line.faults.lock().unwrap() = fault;
        let mut one = poll(&bus(&line), 1, &[7], 0);
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(one.own_values().len() >= 4, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_076_a_damaged_or_truncated_answer_is_never_a_value_and_is_reported() {
    for fault in [Faults { flip_a_bit: true, ..Faults::default() }, Faults { cut_short: 1, ..Faults::default() }] {
        let line = RtuLine::of(vec![unit(1, 10)]);
        *line.faults.lock().unwrap() = fault;
        let mut one = poll(&bus(&line), 1, &[7], 0);
        let Event::Notice { what, detail, .. } = next_event(&mut one.events).await else { panic!("no notice first") };
        assert_eq!(what, UNREADABLE_ANSWER);
        assert!(detail.contains("unit=1") && detail.contains("parity"), "{detail}");
        assert_eq!(next_reading(&mut one.events).await.1, [(0, Outcome::Timeout)]);
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(one.own_values().is_empty());
        assert!(!one.connection.health().online());
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_077_a_dead_unit_does_not_starve_the_others_and_requests_go_one_at_a_time() {
    let line = RtuLine::of(vec![unit(1, 20), unit(2, 20), unit(3, 20)]);
    let bus = bus(&line);
    let mut healthy: Vec<Polled> = [1, 2, 3].map(|u| poll(&bus, u, &[1, 2, 3], 1)).into();
    let mut dead: Vec<Polled> = [9, 10].map(|u| poll(&bus, u, &[1, 2, 3], 1)).into();
    tokio::time::sleep(Duration::from_secs(60)).await;
    for one in &mut healthy {
        let good = one.own_values();
        let longest = good.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(good.len() >= 3 * 55 && longest <= SCAN * 2, "unit {}: {} values, {longest:?} apart", one.unit, good.len());
        assert!(one.connection.health().online());
    }
    for one in &mut dead {
        let outcomes = one.outcomes();
        assert!(outcomes.iter().filter(|(_, i, o)| *i == 0 && *o == Outcome::Timeout).count() >= 3, "{outcomes:?}");
        assert!(outcomes.iter().all(|(_, _, o)| *o == Outcome::Timeout));
        assert!(!one.connection.health().online());
    }
    let silence = Pace::of_baud(9600).silence;
    let mut asked: Option<(Instant, u8)> = None;
    let mut free_at: Option<Instant> = None;
    for (at, heard) in line.heard() {
        match heard {
            Heard::Request { unit } => {
                if let Some((since, other)) = asked {
                    assert!(at - since >= TIMEOUT, "unit {unit} was asked while unit {other} could answer");
                }
                assert!(free_at.is_none_or(|free| at - free >= silence), "no silence before unit {unit}");
                asked = Some((at, unit));
            }
            Heard::Answer { unit } => {
                assert_eq!(asked.map(|(_, u)| u), Some(unit));
                asked = None;
                free_at = Some(at);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_078_a_late_answer_is_never_the_answer_to_another_request() {
    let line = RtuLine::of(vec![unit(1, 230), unit(2, 20), unit(3, 370)]);
    let bus = bus(&line);
    let mut units: Vec<Polled> = [1, 2, 3].map(|u| poll(&bus, u, &[1, 2, 3], 2)).into();
    for step in 0..400_u64 {
        let slow = [30, 230, 390, 210][usize::try_from(step % 4).unwrap()];
        line.units[0].lock().unwrap().delay = Duration::from_millis(slow);
        tokio::time::sleep(Duration::from_millis(730)).await;
    }
    let good: Vec<usize> = units.iter_mut().map(|u| u.own_values().len()).collect();
    assert!(good[0] > 20 && good[1] > 200, "{good:?}");
}

#[tokio::test(start_paused = true)]
async fn req_drv_078_an_answer_to_whoever_used_the_port_before_is_discarded() {
    let line = RtuLine::of(vec![unit(1, 150)]);
    let shared = bus(&line);
    let before = poll(&shared, 1, &[1], 0);
    while line.heard().is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    before.connection.stop();
    let mut after = poll(&shared, 1, &[2], 0);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(after.own_values().len() >= 4);
}

#[tokio::test(start_paused = true)]
async fn req_drv_077_a_port_on_which_nothing_answers_is_reopened() {
    let line = RtuLine::of(vec![unit(1, 20)]);
    let bus = bus(&line);
    let mut one = poll(&bus, 1, &[1], 0);
    next_reading(&mut one.events).await;
    line.faults.lock().unwrap().deaf = true;
    tokio::time::sleep(SILENT_PORT_REOPENED_AFTER * 5).await;
    assert!(line.opened.lock().unwrap().len() >= 2);
    line.faults.lock().unwrap().deaf = false;
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert!(one.connection.health().online());
    assert!(!one.own_values().is_empty());
}

#[tokio::test(start_paused = true)]
async fn req_drv_080_a_command_goes_ahead_of_the_polls_of_every_unit() {
    let units: Vec<u8> = (1..=10).collect();
    let line = RtuLine::of(units.iter().map(|u| unit(*u, 100)).collect());
    let bus = bus(&line);
    let polled: Vec<Polled> = units.iter().map(|u| poll(&bus, *u, &[1, 2, 3, 4], 0)).collect();
    tokio::time::sleep(Duration::from_secs(7)).await;
    for one in &polled {
        let asked = line.heard().len();
        let outcome = one.writer.write(100, WriteData::Registers(vec![0x1234]), soon()).await;
        assert_eq!(outcome, WriteOutcome::ReadBack(Reply::Registers(vec![0x1234])));
        let requests = line.heard()[asked..].iter().filter(|(_, h)| matches!(h, Heard::Request { .. })).count();
        assert!(requests <= 4, "unit {}: {requests} requests until the read-back was answered", one.unit);
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_008_nonstop_commands_to_every_unit_leave_each_its_polls() {
    let units: Vec<u8> = (1..=4).collect();
    let line = RtuLine::of(units.iter().map(|u| unit(*u, 5)).collect());
    let bus = bus(&line);
    let mut polled: Vec<Polled> = units.iter().map(|u| poll(&bus, *u, &[1], 0)).collect();
    tokio::time::sleep(Duration::from_secs(3)).await;
    for one in &mut polled {
        one.own_values();
        for i in 0..3 {
            let writer = one.writer.clone();
            tokio::spawn(async move {
                while writer.write(100 + i, WriteData::Registers(vec![i]), soon()).await != WriteOutcome::NotWritten(NotWritten::Down) {}
            });
        }
    }
    tokio::time::sleep(Duration::from_secs(20)).await;
    for one in &mut polled {
        let good = one.own_values();
        assert!(good.len() >= 10, "unit {}: {} readings in 20 s", one.unit, good.len());
        assert!(line.units[usize::from(one.unit) - 1].lock().unwrap().writes.len() > 50);
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_080_a_command_whose_deadline_passed_while_it_waited_is_never_sent() {
    let busy = unit(2, 180);
    let line = RtuLine::of(vec![unit(1, 10), busy]);
    let bus = bus(&line);
    let one = poll(&bus, 1, &[1], 0);
    let _two = poll(&bus, 2, &[1, 2, 3, 4, 5], 0);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    while !matches!(line.heard().last(), Some((_, Heard::Request { unit: 2 }))) {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let deadline = Instant::now() + Duration::from_millis(20);
    assert_eq!(one.writer.write(100, WriteData::Coil(true), deadline).await, WriteOutcome::NotWritten(NotWritten::Expired));
    assert!(Instant::now() <= deadline + Duration::from_millis(2), "a refusal waits no longer than the deadline");
    assert_eq!(one.writer.write(100, WriteData::Coil(true), Instant::now()).await, WriteOutcome::NotWritten(NotWritten::Expired));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(line.units[0].lock().unwrap().writes.is_empty());
    assert!(one.connection.health().online());
}

#[tokio::test(start_paused = true)]
async fn req_drv_080_a_command_sent_while_the_port_opens_is_refused_at_once() {
    let line = RtuLine::of(vec![unit(1, 10)]);
    let one = poll(&bus(&line), 1, &[1], 0);
    tokio::time::sleep(TIMEOUT / 2).await;
    let sent = Instant::now();
    assert_eq!(one.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::NotWritten(NotWritten::Down));
    assert_eq!(sent.elapsed(), Duration::ZERO);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(line.units[0].lock().unwrap().writes.is_empty());
}

#[tokio::test(start_paused = true)]
async fn req_drv_080_an_unanswered_command_is_sent_once_and_its_outcome_is_unknown() {
    let line = RtuLine::of(vec![unit(1, 10)]);
    let mut one = poll(&bus(&line), 1, &[1], 3);
    next_reading(&mut one.events).await;
    line.units[0].lock().unwrap().hang = true;
    assert_eq!(one.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::Unknown);
    tokio::time::sleep(Duration::from_secs(30)).await;
    let writes = line.units[0].lock().unwrap().requests.iter().filter(|r| r.function == 5).count();
    assert_eq!(writes, 1);
}

fn on_port(path: &str, unit: u8) -> Declared {
    let Declared { settings: protocol::Settings::Modbus(tcp), .. } = Protocol::Modbus.literal("unused") else { panic!("not Modbus") };
    let line = SerialLine { path: path.to_string(), baud: 19_200, parity: Parity::None, stop_bits: 1 };
    let settings = protocol::Settings::Modbus(modbus::Settings { link: Link::Serial(line), unit, ..tcp });
    Declared { timeout: Millis::from_ms(200), retries: 1, settings }
}

fn started(name: &str, declared: &Declared) -> (Connection, mpsc::Receiver<Event>, Box<dyn iron_drivers::WriteHandle>) {
    let address = Protocol::Modbus.parse(&format!("modbus://{name}/holding/7")).unwrap();
    let points = [Point { address, ty: TagType::Uint16, scan_rate: Duration::from_millis(100) }];
    let driver = iron_drivers::open(&Alias::parse(name).unwrap(), declared, &points, &common::nowhere());
    let (tx, events) = mpsc::channel(256);
    (driver.start(tx).unwrap(), events, driver.write_handle())
}

async fn until(events: &mut mpsc::Receiver<Event>, wanted: impl Fn(&Outcome) -> bool) {
    while !next_reading(events).await.1.iter().any(|(_, o)| wanted(o)) {}
}

async fn refusal(path: &str) -> String {
    let (_connection, mut events, _) = started("meter", &on_port(path, 1));
    let Event::Notice { what, detail, .. } = next_event(&mut events).await else { panic!("no notice first") };
    assert_eq!(what, PORT_NOT_OPENED);
    assert_eq!(next_reading(&mut events).await.1, [(0, Outcome::Unreachable)]);
    detail
}

#[tokio::test]
async fn req_drv_077_two_units_share_one_serial_port_and_losing_it_makes_both_unreachable() {
    let _alone = ONE_TEST_AT_A_TIME_USES_PORTS.lock().await;
    let line = RtuLine::of(vec![unit(1, 0), unit(2, 0)]);
    let pty = Pty::wired_to(line.connect_in_memory());
    let path = pty.path.to_str().unwrap().to_string();
    let (_one, mut first, writes) = started("meter_1", &on_port(&path, 1));
    let (_two, mut second, _) = started("meter_2", &on_port(&path, 2));
    until(&mut first, |o| *o == Outcome::Value(Value::Number(f64::from(7 ^ 1 << 8)))).await;
    until(&mut second, |o| *o == Outcome::Value(Value::Number(f64::from(7 ^ 2 << 8)))).await;
    let setpoint = Protocol::Modbus.parse("modbus://meter_1/holding/100").unwrap();
    let written = writes.target(&setpoint, TagType::Float32).unwrap().write(Value::Number(21.5), soon()).await;
    assert_eq!(written, iron_domain::command::Execution::ReadBack { observed: Value::Number(21.5), matches: true });
    let in_use = refusal_by_another_name(&path).await;
    assert!(in_use.contains("Another program holds the port"), "{in_use}");
    drop(pty);
    until(&mut first, |o| *o == Outcome::Unreachable).await;
    until(&mut second, |o| *o == Outcome::Unreachable).await;
}

async fn refusal_by_another_name(path: &str) -> String {
    let dir = TempDir::new("by-id");
    let by_id = dir.path().join("adapter");
    std::os::unix::fs::symlink(path, &by_id).unwrap();
    refusal(by_id.to_str().unwrap()).await
}

#[tokio::test]
async fn req_drv_079_a_port_that_does_not_open_says_why() {
    let _alone = ONE_TEST_AT_A_TIME_USES_PORTS.lock().await;
    let missing = refusal("/dev/pts/no-such-port").await;
    assert!(missing.contains("/dev/serial/by-id/"), "{missing}");
    let line = RtuLine::of(vec![unit(1, 0)]);
    let pty = Pty::wired_to(line.connect_in_memory());
    std::fs::set_permissions(&pty.path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let forbidden = refusal(pty.path.to_str().unwrap()).await;
    assert!(forbidden.contains("usermod -aG dialout"), "{forbidden}");
    let not_a_port = refusal("/dev/null").await;
    assert!(not_a_port.contains("serial port"), "{not_a_port}");
}

#[tokio::test]
async fn req_fld_001_a_probe_of_a_serial_line_reads_only_the_unit_it_is_given() {
    let _alone = ONE_TEST_AT_A_TIME_USES_PORTS.lock().await;
    let line = RtuLine::of(vec![unit(1, 0), unit(2, 0)]);
    let pty = Pty::wired_to(line.connect_in_memory());
    let serial = SerialLine { path: pty.path.to_str().unwrap().into(), baud: 9600, parity: Parity::None, stop_bits: 1 };
    let target = Target { link: Link::Serial(serial), unit: 2, interval: Millis::ZERO, timeout: Millis::from_ms(200) };
    let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 40 }], at: None };
    let scan = iron_drivers::probe::probe(&target, job).await;
    assert_eq!(scan.stopped, None);
    assert_eq!(scan.ranges[0].cells[7], (7, Cell::Register(7 ^ 2 << 8)));
    let functions: BTreeSet<u8> = line.units[1].lock().unwrap().requests.iter().map(|r| r.function).collect();
    assert_eq!(functions, BTreeSet::from([3]));
    assert!(line.heard().iter().all(|(_, h)| matches!(h, Heard::Request { unit: 2 } | Heard::Answer { unit: 2 })));
}

#[test]
fn an_unreadable_answer_may_be_asked_again_and_an_invalid_one_not() {
    assert!(ReadError::Unreadable.may_be_asked_again() && ReadError::Timeout.may_be_asked_again());
    assert!(!ReadError::Invalid(String::new()).may_be_asked_again());
}

fn delay(line: &RtuLine, at: usize, ms: u64) {
    line.units[at].lock().unwrap().delay = Duration::from_millis(ms);
}

#[tokio::test(start_paused = true)]
async fn req_drv_078_a_unit_slower_than_its_timeout_never_gives_a_value_and_is_reported() {
    for (slow, retries, echo_requests) in
        [560, 250, 390, 1000, 2600, 7000, 70_000].into_iter().flat_map(|d| (0..=2).flat_map(move |r| [(d, r, r == 1)]))
    {
        let line = RtuLine::of(vec![unit(1, slow), unit(2, 20)]);
        line.faults.lock().unwrap().echo_requests = echo_requests;
        let bus = bus(&line);
        let name = format!("{slow} ms, {retries} retries, echo {echo_requests}");
        let mut one = poll(&bus, 1, &[1, 2, 3], retries);
        let mut healthy = poll(&bus, 2, &[1, 2, 3], retries);
        tokio::time::sleep(Duration::from_secs(120)).await;
        let mut late = Vec::new();
        while let Ok(event) = one.events.try_recv() {
            match event {
                Event::Notice { what: ANSWER_AFTER_THE_TIMEOUT, detail, .. } => late.push(detail),
                Event::Reading { outcomes, .. } => {
                    assert!(!outcomes.iter().any(|(_, o)| matches!(o, Outcome::Value(_))), "{name}: {outcomes:?}")
                }
                _ => {}
            }
        }
        assert!(!one.connection.health().online(), "{name}");
        let doubled = |d: &String| (1..12).any(|n| d.contains(&format!("answered_within={}ms", 200 << n)));
        assert!(late.iter().all(doubled), "{name}: the log knows a repeat only by equal words: {late:?}");
        assert!(late.iter().any(|d| d.contains("timeout=200ms") && d.contains("Raise `timeout`")) || slow > 60_000, "{name}: {late:?}");
        assert!(healthy.own_values().len() >= 3 * 110, "{name}");
        delay(&line, 0, 20);
        tokio::time::sleep(Duration::from_secs(150)).await;
        assert!(one.own_values().len() >= 60, "{name}: it answers in time again");
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_078_req_drv_032_no_order_of_slow_lost_and_echoed_answers_gives_a_wrong_value_or_read_back() {
    let (mut values, mut confirmed) = (0, 0);
    for seed in 1..=40_u64 {
        let line = RtuLine::of(vec![unit(1, 20), unit(2, 20)]);
        line.faults.lock().unwrap().echo_requests = seed % 3 == 0;
        let bus = bus(&line);
        let retries = u32::try_from(seed % 4).unwrap();
        let mut units: Vec<Polled> = [1, 2].map(|u| poll_reconnecting_within(&bus, u, &[1, 2, 3], retries, SCAN)).into();
        let mut random = seed * 7919;
        for step in 0..150_u16 {
            random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let pick = usize::try_from(random >> 33).unwrap();
            delay(&line, 0, [5, 20, 20, 190, 230, 390, 410, 560, 900, 2100][pick % 10]);
            line.units[0].lock().unwrap().hang = pick / 10 % 9 == 0;
            tokio::time::sleep(Duration::from_millis(37 * (1 + u64::try_from(pick / 100 % 23).unwrap()))).await;
            if step % 5 == 0 {
                let words = WriteData::Registers(vec![step; 1 + pick % 2]);
                if let WriteOutcome::ReadBack(read) = units[0].writer.write(100, words, soon()).await {
                    assert_eq!(read, Reply::Registers(vec![step; 1 + pick % 2]), "seed {seed} step {step}");
                    confirmed += 1;
                }
            }
        }
        values += units[0].own_values().len();
        heal(&line);
        let healed = Instant::now().max(line.idle_at(1));
        let recovered_after = until_every_point_is_good(&mut units[0], healed).await;
        assert!(recovered_after < RECOVERS_WITHIN, "seed {seed}: {recovered_after:?}");
        assert!(units[1].own_values().len() > 100, "seed {seed}");
    }
    assert!(values > 1000 && confirmed > 100, "{values} values, {confirmed} confirmed writes");
}

fn heal(line: &RtuLine) {
    let mut faults = line.faults.lock().unwrap();
    (faults.lost_in_100, faults.late_in_100) = (0, 0);
    drop(faults);
    line.units[0].lock().unwrap().hang = false;
    delay(line, 0, 20);
}

async fn until_every_point_is_good(polled: &mut Polled, healed: Instant) -> Duration {
    let mut waiting: BTreeSet<usize> = (0..polled.points.len()).collect();
    while !waiting.is_empty() {
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(healed.elapsed() < Duration::from_secs(600), "never recovers");
        for (at, i, outcome) in polled.outcomes() {
            if at >= healed && matches!(outcome, Outcome::Value(_)) {
                waiting.remove(&i);
            }
        }
    }
    healed.elapsed()
}

#[tokio::test(start_paused = true)]
async fn req_drv_078_a_unit_whose_answers_were_lost_or_very_late_gives_values_seconds_after_it_heals() {
    let mut worst = Vec::new();
    for (lost, late, retries, seed) in
        [(40, 0), (8, 10), (70, 0), (30, 10)].into_iter().flat_map(|(l, d)| (0..=3).flat_map(move |r| (1..=3).map(move |s| (l, d, r, s))))
    {
        let line = RtuLine::of(vec![unit(1, 20)]);
        {
            let mut faults = line.faults.lock().unwrap();
            (faults.lost_in_100, faults.late_in_100, faults.random) = (lost, late, seed);
        }
        let mut one = poll_reconnecting_within(&bus(&line), 1, &[1, 2, 3], retries, SCAN);
        tokio::time::sleep(Duration::from_secs(400 + 7 * seed)).await;
        heal(&line);
        one.own_values();
        let healed = Instant::now().max(line.idle_at(1));
        worst.push((until_every_point_is_good(&mut one, healed).await, lost, late, retries, seed));
    }
    worst.sort();
    assert!(worst.last().unwrap().0 < RECOVERS_WITHIN, "{:?}", worst.last());
}

#[tokio::test(start_paused = true)]
async fn req_drv_076_the_echo_of_a_request_is_never_its_answer() {
    let line = RtuLine::of(vec![unit(1, 20)]);
    line.faults.lock().unwrap().echo_requests = true;
    line.units[0].lock().unwrap().exceptions.push((Table::Holding, 200));
    let bus = bus(&line);
    let mut config = ConnectionConfig::new(&Alias::parse("dead").unwrap());
    (config.unit, config.timeout) = (9, TIMEOUT);
    let coils = (768..792).map(|a| PointConfig { scan_rate: SCAN, ..point(Table::Coil, a, TagType::Bool) }).collect();
    let (tx, mut dead) = mpsc::channel(4096);
    let (to_the_dead, writes) = write_channel();
    let backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(1), 9);
    let _connection = spawn_writable(config, coils, OnBus(Arc::clone(&bus)), tx, backoff, writes).unwrap();
    let mut live = poll(&bus, 1, &[1], 0);
    tokio::time::sleep(Duration::from_secs(20)).await;
    let mut acknowledged = 0;
    for i in 0..200 {
        let data = if i % 2 == 0 { WriteData::Coil(true) } else { WriteData::Registers(vec![7]) };
        let outcome = to_the_dead.write(100, data, soon()).await;
        acknowledged += usize::from(outcome != WriteOutcome::NotWritten(NotWritten::Down));
        tokio::time::sleep(Duration::from_millis(130)).await;
    }
    assert_eq!(acknowledged, 0);
    while let Ok(event) = dead.try_recv() {
        if let Event::Reading { outcomes, .. } = event {
            assert!(!outcomes.iter().any(|(_, o)| matches!(o, Outcome::Value(_))), "{outcomes:?}");
        }
    }
    assert!(live.own_values().len() > 20);
    assert_eq!(live.writer.write(200, WriteData::Registers(vec![7]), soon()).await, WriteOutcome::Exception(2));
    assert_eq!(live.writer.write(100, WriteData::Registers(vec![7]), soon()).await, WriteOutcome::ReadBack(Reply::Registers(vec![7])));
    assert_eq!(live.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::ReadBack(Reply::Bits(vec![true])));
    line.units[0].lock().unwrap().hang = true;
    assert_eq!(live.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::Unknown, "sent, echoed, not answered");
}

#[tokio::test(start_paused = true)]
async fn req_drv_076_no_command_is_sent_while_noise_hides_whether_the_line_echoes() {
    let line = RtuLine::of(vec![unit(1, 20)]);
    line.faults.lock().unwrap().noise_before_answer = vec![0x55; 6];
    let mut one = poll(&bus(&line), 1, &[1], 0);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(one.own_values().len() >= 3);
    assert_eq!(one.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::NotWritten(NotWritten::LineNoisy));
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(one.connection.health().online(), "a refused command does not disturb the polls");
    assert!(line.units[0].lock().unwrap().writes.is_empty());
    let mut told = 0;
    tokio::time::sleep(Duration::from_secs(5)).await;
    while let Ok(event) = one.events.try_recv() {
        match event {
            Event::Notice { what, detail, .. } => {
                assert_eq!(what, NOISE_BEFORE_EVERY_ANSWER);
                assert!(detail.contains("commands to this line are refused as line_noisy"), "{detail}");
                told += 1;
            }
            Event::Reading { outcomes, .. } => assert!(outcomes.iter().all(|(_, o)| matches!(o, Outcome::Value(_))), "{outcomes:?}"),
            _ => {}
        }
    }
    assert_eq!(told, 1);
    line.faults.lock().unwrap().noise_before_answer.clear();
    tokio::time::sleep(SCAN * 2).await;
    assert_eq!(one.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::ReadBack(Reply::Bits(vec![true])));
}

#[tokio::test(start_paused = true)]
async fn req_drv_080_a_command_for_a_port_that_is_gone_was_not_written() {
    let line = RtuLine::of(vec![unit(1, 20)]);
    let mut one = poll(&bus(&line), 1, &[1], 0);
    next_reading(&mut one.events).await;
    tokio::time::sleep(SCAN / 2).await;
    line.unplug();
    assert_eq!(one.writer.write(100, WriteData::Coil(true), soon()).await, WriteOutcome::NotWritten(NotWritten::Down));
}

#[tokio::test(start_paused = true)]
async fn req_drv_077_nothing_is_sent_on_a_line_that_is_never_silent() {
    let line = RtuLine::of(vec![unit(1, 20)]);
    line.faults.lock().unwrap().babble = true;
    let mut one = poll(&bus(&line), 1, &[1], 1);
    let Event::Notice { what, .. } = next_event(&mut one.events).await else { panic!("no notice first") };
    assert_eq!(what, UNREADABLE_ANSWER);
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert!(line.heard().is_empty());
}

#[tokio::test]
async fn req_drv_079_a_port_this_process_is_still_letting_go_of_is_not_blamed_on_another_program() {
    let _alone = ONE_TEST_AT_A_TIME_USES_PORTS.lock().await;
    let pty = Pty::wired_to(RtuLine::of(vec![unit(1, 0)]).connect_in_memory());
    let line = |baud| SerialLine { path: pty.path.to_str().unwrap().into(), baud, parity: Parity::None, stop_bits: 1 };
    let (before, after) = (Port::Serial(line(19_200)), Port::Serial(line(9600)));
    let still_open = before.connect().await.unwrap();
    let refused = after.connect().await.err().expect("the port is locked");
    assert_eq!(explain(&after, &refused), None, "{refused}");
    drop(still_open);
    let taken_over = after.connect().await;
    assert!(taken_over.is_ok(), "{:?}", taken_over.err());
    drop(taken_over);
    let another_program = std::fs::File::open(&pty.path).unwrap();
    another_program.try_lock().unwrap();
    let refused = after.connect().await.err().expect("the port is locked");
    assert!(explain(&after, &refused).unwrap().contains("Another program holds the port"));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_079_a_reload_with_other_line_settings_takes_the_port_over() {
    let _alone = ONE_TEST_AT_A_TIME_USES_PORTS.lock().await;
    let line = RtuLine::of(vec![unit(1, 0)]);
    let pty = Pty::wired_to(line.connect_in_memory());
    let mut declared = on_port(pty.path.to_str().unwrap(), 1);
    for baud in [19_200, 9600, 38_400, 9600] {
        let protocol::Settings::Modbus(modbus::Settings { link: Link::Serial(line), .. }) = &mut declared.settings else {
            panic!("not serial")
        };
        line.baud = baud;
        let (connection, mut events, _) = started("meter", &declared);
        loop {
            match next_event(&mut events).await {
                Event::Reading { outcomes, .. } if matches!(outcomes[..], [(0, Outcome::Value(_))]) => break,
                Event::Reading { .. } => {}
                other => panic!("{baud}: {other:?}"),
            }
        }
        connection.stop();
    }
}
