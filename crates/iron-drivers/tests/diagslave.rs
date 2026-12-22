mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use common::{encode, next_reading, number, point, soon};
use iron_domain::decode::ByteOrder;
use iron_domain::poll::Outcome;
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::modbus::{spawn, ConnectionConfig, PointConfig, Tcp};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

const SIMULATOR_ENV: &str = "IRON_DIAGSLAVE";

struct Simulator {
    address: SocketAddr,
    _process: tokio::process::Child,
}

async fn start(binary: &std::ffi::OsStr) -> Simulator {
    start_as(binary, "tcp", "1").await
}

async fn start_as(binary: &std::ffi::OsStr, mode: &str, unit: &str) -> Simulator {
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let process = tokio::process::Command::new(binary)
        .args(["-m", mode, "-a", unit, "-p", &port.to_string()])
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap_or_else(|e| panic!("{SIMULATOR_ENV}={}: {e}", binary.to_string_lossy()));
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    for _ in 0..100 {
        if TcpStream::connect(address).await.is_ok() {
            return Simulator { address, _process: process };
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("diagslave did not listen on {address}");
}

async fn seed(address: SocketAddr, function: u8, start: u16, count: u16, data: &[u8]) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let mut pdu = vec![function];
    pdu.extend(start.to_be_bytes());
    pdu.extend(count.to_be_bytes());
    pdu.push(u8::try_from(data.len()).unwrap());
    pdu.extend(data);
    let mut frame = vec![0x51, 0x51, 0, 0];
    frame.extend(u16::try_from(pdu.len() + 1).unwrap().to_be_bytes());
    frame.push(1);
    frame.extend(pdu);
    stream.write_all(&frame).await.unwrap();
    let mut reply = [0u8; 12];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[7], function, "diagslave refused the seed write: {reply:?}");
}

#[tokio::test]
async fn req_drv_003_010_011_interoperate_with_diagslave() {
    let Some(binary) = std::env::var_os(SIMULATOR_ENV) else {
        eprintln!("skipped: set {SIMULATOR_ENV} to a diagslave binary to run this test");
        return;
    };
    let simulator = start(&binary).await;
    let orders = [ByteOrder::Abcd, ByteOrder::Cdab, ByteOrder::Badc, ByteOrder::Dcba];
    let cases =
        [(TagType::Int32, -123_456.0), (TagType::Uint32, 3_000_000_000.0), (TagType::Float32, 0.5), (TagType::Float64, -98_765.432_1)];
    let mut words = Vec::new();
    let mut points = Vec::new();
    let mut want = Vec::new();
    for (ty, value) in cases {
        for order in orders {
            let encoded = encode(ty, order, value);
            let mut p = point(Table::Holding, u16::try_from(words.len()).unwrap(), ty);
            p.order = Some(order);
            points.push(p);
            want.push(Outcome::Value(Value::Number(value)));
            words.extend(encoded);
        }
    }
    let count = u16::try_from(words.len()).unwrap();
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    seed(simulator.address, 0x10, 0, count, &bytes).await;
    let coils = [true, false, true, true, false, false, false, false, true];
    let mut packed = [0u8; 2];
    for (i, c) in coils.iter().enumerate() {
        packed[i / 8] |= u8::from(*c) << (i % 8);
    }
    seed(simulator.address, 0x0F, 300, u16::try_from(coils.len()).unwrap(), &packed).await;
    for (i, c) in coils.iter().enumerate() {
        points.push(point(Table::Coil, 300 + u16::try_from(i).unwrap(), TagType::Bool));
        want.push(Outcome::Value(Value::Bool(*c)));
    }
    let mut cfg = ConnectionConfig::new(&iron_domain::path::Alias::parse("diagslave").unwrap());
    cfg.limits.max_block = 20;
    let expected_readings = usize::from(count).div_ceil(20) + 1;
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn(
        cfg,
        points.iter().map(|p| PointConfig { scan_rate: Duration::from_millis(200), ..p.clone() }).collect(),
        Tcp { host: simulator.address.ip().to_string(), port: simulator.address.port() },
        tx,
        Backoff::new(Duration::from_millis(50), Duration::from_millis(200), 3),
    )
    .unwrap();
    let mut got = Vec::new();
    let mut readings = 0;
    while got.len() < points.len() {
        got.extend(next_reading(&mut rx).await.1);
        readings += 1;
    }
    assert!(connection.health().online());
    connection.stop();
    assert!(readings <= expected_readings, "{readings} responses for {} points", points.len());
    got.sort_by_key(|(i, _)| *i);
    for ((i, outcome), expected) in got.iter().zip(&want) {
        match expected {
            Outcome::Value(Value::Number(n)) => assert!((number(outcome) - n).abs() < 1e-6, "point {i}: {outcome:?} != {n}"),
            other => assert_eq!(outcome, other, "point {i}"),
        }
    }
}

#[tokio::test]
async fn req_drv_032_033_write_and_read_back_against_diagslave() {
    use iron_drivers::modbus::pdu::Reply;
    use iron_drivers::modbus::{spawn_writable, write_channel, WriteData, WriteOutcome};
    let Some(binary) = std::env::var_os(SIMULATOR_ENV) else {
        eprintln!("skipped: set {SIMULATOR_ENV} to a diagslave binary to run this test");
        return;
    };
    let simulator = start(&binary).await;
    let cfg = ConnectionConfig::new(&iron_domain::path::Alias::parse("diagslave").unwrap());
    let (writer, writes) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let polled = vec![PointConfig { scan_rate: Duration::from_millis(200), ..point(Table::Holding, 0x000E, TagType::Float32) }];
    let tcp = Tcp { host: simulator.address.ip().to_string(), port: simulator.address.port() };
    let backoff = Backoff::new(Duration::from_millis(50), Duration::from_millis(200), 3);
    let connection = spawn_writable(cfg, polled, tcp, tx, backoff, writes).unwrap();
    next_reading(&mut rx).await;
    let mut cases: Vec<(u16, WriteData)> = Vec::new();
    for (i, order) in [ByteOrder::Abcd, ByteOrder::Cdab, ByteOrder::Badc, ByteOrder::Dcba].into_iter().enumerate() {
        let words = iron_domain::decode::encode(TagType::Float32, order, Value::Number(40.5)).unwrap();
        cases.push((0x0100 + 2 * u16::try_from(i).unwrap(), WriteData::Registers(words)));
    }
    cases.push((0x0200, WriteData::Registers(vec![0x1234])));
    cases.push((0x0300, WriteData::Coil(true)));
    cases.push((0x0300, WriteData::Coil(false)));
    for (address, data) in cases {
        let want = match &data {
            WriteData::Registers(words) => Reply::Registers(words.clone()),
            WriteData::Coil(on) => Reply::Bits(vec![*on]),
        };
        assert_eq!(writer.write(address, data, soon()).await, WriteOutcome::ReadBack(want), "address 0x{address:04X}");
    }
    let mut stream = TcpStream::connect(simulator.address).await.unwrap();
    stream.write_all(&[0x51, 0x52, 0, 0, 0, 6, 1, 3, 0x01, 0x02, 0, 2]).await.unwrap();
    let mut reply = [0u8; 13];
    stream.read_exact(&mut reply).await.unwrap();
    let cdab = iron_domain::decode::encode(TagType::Float32, ByteOrder::Cdab, Value::Number(40.5)).unwrap();
    let bytes: Vec<u8> = cdab.iter().flat_map(|w| w.to_be_bytes()).collect();
    assert_eq!(&reply[9..13], bytes.as_slice(), "an independent read sees what IRON wrote");
    connection.stop();
}

const REAL_TIMEOUT: iron_domain::time::Millis = iron_domain::time::Millis::from_ms(500);

async fn exchange_with_diagslave(link: iron_domain::link::Link) {
    use iron_config::protocol::{Protocol, Settings};
    use iron_drivers::Point;
    let mut declared = Protocol::Modbus.literal("unused");
    declared.timeout = REAL_TIMEOUT;
    let Settings::Modbus(settings) = &mut declared.settings else { panic!("not Modbus") };
    (settings.link, settings.unit) = (link, 17);
    let address = |text: &str| Protocol::Modbus.parse(&format!("modbus://slave/{text}")).unwrap();
    let scan_rate = Duration::from_millis(100);
    let points = [
        Point { address: address("holding/0x100"), ty: TagType::Float32, scan_rate },
        Point { address: address("holding/0x110?order=CDAB"), ty: TagType::Int32, scan_rate },
        Point { address: address("coil/9"), ty: TagType::Bool, scan_rate },
    ];
    let writes = [Value::Number(21.5), Value::Number(-123_456.0), Value::Bool(true)];
    let driver = iron_drivers::open(&iron_domain::path::Alias::parse("slave").unwrap(), &declared, &points, &common::nowhere());
    let (tx, mut events) = mpsc::channel(256);
    let _connection = driver.start(tx).unwrap();
    while !next_reading(&mut events).await.1.iter().all(|(_, o)| matches!(o, Outcome::Value(_))) {}
    for (point, value) in points.iter().zip(writes) {
        let done = driver.write_handle().target(&point.address, point.ty).unwrap().write(value, soon()).await;
        assert_eq!(done, iron_domain::command::Execution::ReadBack { observed: value, matches: true }, "{:?}", point.address);
    }
    let mut left: Vec<(usize, Outcome)> = writes.iter().map(|v| Outcome::Value(*v)).enumerate().collect();
    while !left.is_empty() {
        let (_, outcomes) = next_reading(&mut events).await;
        left.retain(|wanted| !outcomes.contains(wanted));
    }
}

#[tokio::test]
async fn req_drv_076_rtu_over_a_pseudo_terminal_interoperates_with_diagslave() {
    use iron_domain::link::{Link, Parity, SerialLine};
    use iron_testkit::modbus_rtu::Pty;
    let Some(binary) = std::env::var_os(SIMULATOR_ENV) else {
        eprintln!("skipped: set {SIMULATOR_ENV} to a diagslave binary to run this test");
        return;
    };
    let (ours, theirs) = tokio::io::duplex(4096);
    let (ours, theirs) = (Pty::wired_to(ours), Pty::wired_to(theirs));
    let _process = tokio::process::Command::new(&binary)
        .args(["-m", "rtu", "-a", "17", "-b", "19200", "-p", "none"])
        .arg(&theirs.path)
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let path = ours.path.to_str().unwrap().to_string();
    let line = Link::Serial(SerialLine { path, baud: 19_200, parity: Parity::None, stop_bits: 1 });
    tokio::time::timeout(Duration::from_secs(60), exchange_with_diagslave(line)).await.expect("diagslave answers over the pseudo-terminal");
}

#[tokio::test]
async fn req_drv_076_rtu_over_tcp_interoperates_with_diagslave() {
    let Some(binary) = std::env::var_os(SIMULATOR_ENV) else {
        eprintln!("skipped: set {SIMULATOR_ENV} to a diagslave binary to run this test");
        return;
    };
    let simulator = start_as(&binary, "enc", "17").await;
    let link = iron_domain::link::Link::RtuOverTcp { host: simulator.address.ip().to_string(), port: simulator.address.port() };
    tokio::time::timeout(Duration::from_secs(60), exchange_with_diagslave(link)).await.expect("diagslave answers RTU over TCP");
}
