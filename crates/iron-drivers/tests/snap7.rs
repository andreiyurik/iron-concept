mod s7_common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use iron_domain::command::Execution;
use iron_domain::poll::Outcome;
use iron_domain::{TagType, Value};
use iron_testkit::s7::{DOES_NOT_EXIST, OUT_OF_RANGE};
use s7_common::{good, start};
use tokio::net::TcpStream;

const PYTHON_ENV: &str = "IRON_SNAP7_PYTHON";

async fn snap7(python: &std::ffi::OsStr) -> (SocketAddr, tokio::process::Child) {
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let process = tokio::process::Command::new(python)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snap7_server.py"))
        .arg(port.to_string())
        .kill_on_drop(true)
        .spawn()
        .unwrap_or_else(|e| panic!("{PYTHON_ENV}={}: {e}", python.to_string_lossy()));
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    for _ in 0..200 {
        if TcpStream::connect(address).await.is_ok() {
            return (address, process);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the snap7 server did not listen on {address}");
}

#[tokio::test]
async fn req_drv_008_063_064_066_interoperate_with_snap7() {
    let Some(python) = std::env::var_os(PYTHON_ENV) else {
        eprintln!("skipped: set {PYTHON_ENV} to a Python with python-snap7 2.1.0 to run this test");
        return;
    };
    let (address, _process) = snap7(&python).await;
    let mut points = vec![
        ("DB10.DBD0", TagType::Float32),
        ("DB10.DBD4", TagType::Int32),
        ("DB10.DBW8", TagType::Int16),
        ("DB10.DBW10", TagType::Uint16),
        ("DB10.DBB12", TagType::Int16),
        ("DB10.DBX13.2", TagType::Bool),
        ("M0.1", TagType::Bool),
        ("I0.7", TagType::Bool),
        ("DB10.DBD598", TagType::Float32),
        ("DB77.DBW0", TagType::Int16),
        ("DB10.DBX13.1", TagType::Bool),
    ];
    let named = points.len();
    let rest: Vec<String> = (4..149).map(|i| format!("DB10.DBD{}", i * 4)).collect();
    points.extend(rest.iter().map(|text| (text.as_str(), TagType::Float32)));
    let mut running = start(address, &points);
    let seen = running.latest(points.len()).await;
    let on = |on: bool| Outcome::Value(Value::Bool(on));
    let first = vec![good(12.5), good(-7.0), good(27648.0), good(65534.0), good(-56.0), on(true), on(true), on(true)];
    let refused = vec![Outcome::Exception(OUT_OF_RANGE), Outcome::Exception(DOES_NOT_EXIST), on(false)];
    assert_eq!(seen.values().take(named).copied().collect::<Vec<_>>(), [first, refused].concat());

    let done = |value: Value| Execution::ReadBack { observed: value, matches: true };
    assert_eq!(running.write("DB10.DBX13.1", TagType::Bool, Value::Bool(true)).await, done(Value::Bool(true)));
    assert_eq!(running.write("DB10.DBD100", TagType::Float32, Value::Number(40.5)).await, done(Value::Number(40.5)));
    assert_eq!(running.write("Q3.4", TagType::Bool, Value::Bool(true)).await, done(Value::Bool(true)));
    assert_eq!(running.write("MW4", TagType::Int16, Value::Number(-300.0)).await, done(Value::Number(-300.0)));
    assert_eq!(running.write("DB10.DBB13", TagType::Uint16, Value::Number(0.0)).await, done(Value::Number(0.0)));
    assert_eq!(running.write("DB10.DBX13.6", TagType::Bool, Value::Bool(true)).await, done(Value::Bool(true)));
    assert_eq!(running.write("DB10.DBX13.0", TagType::Bool, Value::Bool(true)).await, done(Value::Bool(true)));
    let refused = running.write("DB77.DBW0", TagType::Int16, Value::Number(1.0)).await;
    assert!(matches!(refused, Execution::Refused(_)), "{refused:?}");
    let mut whole = start(address, &[("DB10.DBB13", TagType::Uint16)]);
    assert_eq!(whole.latest(1).await[&0], good(65.0), "bits 0 and 6, and no other");
    let mut busy = start(address, &[("DB10.DBW0", TagType::Int16)]);
    busy.latest(1).await;
    busy.polls_go_on_under_nonstop_commands().await;
}
