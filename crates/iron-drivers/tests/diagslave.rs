mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use common::{encode, next_reading, number, point};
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
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let process = tokio::process::Command::new(binary)
        .args(["-m", "tcp", "-a", "1", "-p", &port.to_string()])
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
