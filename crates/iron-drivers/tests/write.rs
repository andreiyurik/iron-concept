mod common;

use std::time::Duration;

use common::{
    device, drain, listen, next_reading, soon, writes, InMemory, ILLEGAL_DATA_ADDRESS, WRITE_COIL, WRITE_REGISTER, WRITE_REGISTERS,
};
use iron_domain::command::grace;
use iron_domain::decode::{encode, ByteOrder};
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::source::Table;
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::modbus::pdu::Reply;
use iron_drivers::modbus::{spawn_writable, write_channel, ConnectionConfig, PointConfig, Tcp, WriteData, WriteOutcome, Writer};
use iron_drivers::writes::NotWritten;
use tokio::sync::mpsc;
use tokio::time::Instant;

fn quick() -> Backoff {
    Backoff::new(Duration::from_millis(10), Duration::from_millis(40), 7)
}

fn config(retries: u32) -> ConnectionConfig {
    let mut config = ConnectionConfig::new(&Alias::parse("plc_01").unwrap());
    config.timeout = Duration::from_millis(500);
    config.retries = retries;
    config
}

fn polled(table: Table, address: u16) -> PointConfig {
    PointConfig { table, address, bit: None, ty: TagType::Uint16, order: None, scan_rate: Duration::from_secs(1) }
}

#[tokio::test]
async fn req_drv_032_a_write_handle_writes_fc05_fc06_fc16_and_reads_the_target_back() {
    let dev = device();
    let address = listen(dev.clone()).await;
    let tcp = Tcp { host: address.ip().to_string(), port: address.port() };
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 100)], tcp, tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    let _seen = drain(rx);
    let words = encode(TagType::Float32, ByteOrder::Cdab, Value::Number(40.0)).unwrap();
    assert_eq!(
        writer.write(0x10, WriteData::Registers(words.clone()), soon()).await,
        WriteOutcome::ReadBack(Reply::Registers(words.clone()))
    );
    assert_eq!(writer.write(0x20, WriteData::Registers(vec![7]), soon()).await, WriteOutcome::ReadBack(Reply::Registers(vec![7])));
    assert_eq!(writer.write(0x30, WriteData::Coil(true), soon()).await, WriteOutcome::ReadBack(Reply::Bits(vec![true])));
    assert_eq!(
        writes(&dev),
        vec![(WRITE_REGISTERS, 0x10, words.clone()), (WRITE_REGISTER, 0x20, vec![7]), (WRITE_COIL, 0x30, vec![1])],
        "one request per value: a two-register float goes in one FC16, never as two FC06"
    );
    let held = dev.lock().unwrap().holding[0x10..0x12].to_vec();
    assert_eq!(held, words);
    assert_eq!(words, vec![0x0000, 0x4220], "CDAB puts the low word of 40.0f32 (0x42200000) first");
}

#[tokio::test]
async fn req_cmd_007_a_device_that_ignores_the_write_is_seen_in_the_read_back() {
    let dev = device();
    dev.lock().unwrap().discard_writes = true;
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    let _seen = drain(rx);
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::ReadBack(Reply::Registers(vec![0])));
}

#[tokio::test]
async fn req_drv_032_an_exception_answer_is_an_exception_not_an_unknown_outcome() {
    let dev = device();
    dev.lock().unwrap().exceptions.push((Table::Holding, 0x10));
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    let _seen = drain(rx);
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::Exception(ILLEGAL_DATA_ADDRESS));
}

#[tokio::test(start_paused = true)]
async fn req_drv_033_req_cmd_011_a_write_that_times_out_is_sent_once_and_its_outcome_is_unknown() {
    let dev = device();
    dev.lock().unwrap().hang_writes = true;
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(64);
    let _seen = drain(rx);
    let _connection = spawn_writable(config(3), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let began = Instant::now();
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::Unknown);
    assert!(began.elapsed() <= Duration::from_millis(500), "one attempt bounded by timeout, not 1 + retries: {:?}", began.elapsed());
    dev.lock().unwrap().hang_writes = false;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(writes(&dev).len(), 1, "a write is never re-sent, not on retry and not after the reconnect");
}

#[tokio::test(start_paused = true)]
async fn req_drv_033_req_cmd_011_a_write_cut_off_by_a_closed_connection_is_unknown_and_never_resent() {
    let dev = device();
    dev.lock().unwrap().close_on_write = true;
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(64);
    let _seen = drain(rx);
    let _connection = spawn_writable(config(3), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::Unknown);
    dev.lock().unwrap().close_on_write = false;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(writes(&dev).len(), 1);
    assert!(dev.lock().unwrap().connects.len() >= 2, "the connection was reopened for reads");
}

#[tokio::test(start_paused = true)]
async fn req_edg_011_a_write_to_a_connection_that_is_down_fails_at_once() {
    let dev = device();
    dev.lock().unwrap().refuse_connects = usize::MAX;
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(64);
    let _seen = drain(rx);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let began = Instant::now();
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::NotWritten(NotWritten::Down));
    assert!(began.elapsed() < Duration::from_millis(10), "a write never waits for a reconnect: {:?}", began.elapsed());
    assert!(writes(&dev).is_empty());
}

#[tokio::test(start_paused = true)]
async fn req_drv_008_a_command_write_goes_ahead_of_the_rest_of_a_scan() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(100);
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(256);
    let _seen = drain(rx);
    let points: Vec<PointConfig> = (0..10).map(|i| polled(Table::Holding, i * 10)).collect();
    let _connection = spawn_writable(config(1), points, InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let wrote = writer.write(0x200, WriteData::Registers(vec![1]), soon()).await;
    assert_eq!(wrote, WriteOutcome::ReadBack(Reply::Registers(vec![1])));
    let functions: Vec<u8> = dev.lock().unwrap().requests.iter().map(|r| r.function).collect();
    let at = functions.iter().position(|f| *f == WRITE_REGISTER).expect("the write was sent");
    assert!(at <= 2, "the write waited for at most the read in flight, not the whole scan of ten blocks: {functions:?}");
}

#[tokio::test]
async fn req_drv_033_a_write_to_a_stopped_connection_did_not_happen() {
    let dev = device();
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    drop(connection);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::NotWritten(NotWritten::Down));
    assert!(writes(&dev).is_empty());
}

#[tokio::test]
async fn req_cmd_007_a_failed_read_back_after_an_acknowledged_write_is_reported_as_such() {
    let dev = device();
    dev.lock().unwrap().fail_read_back = true;
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(64);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    let _seen = drain(rx);
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::ReadBackFailed);
    assert_eq!(dev.lock().unwrap().holding[0x10], 40, "the device took the write");
}

#[tokio::test(start_paused = true)]
async fn req_cmd_001_req_drv_033_a_write_that_waits_for_a_read_past_its_deadline_is_never_sent() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(400);
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(256);
    let _seen = drain(rx);
    let _connection = spawn_writable(config(0), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let until = Instant::now() + Duration::from_millis(100);
    assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), until).await, WriteOutcome::NotWritten(NotWritten::Expired));
    assert!(writes(&dev).is_empty());
}

fn write_nonstop(writer: &Writer, writers: u16) {
    for i in 0..writers {
        let writer = writer.clone();
        tokio::spawn(async move {
            while writer.write(0x100 + i, WriteData::Registers(vec![i]), soon()).await != WriteOutcome::NotWritten(NotWritten::Down) {}
        });
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_008_a_nonstop_stream_of_commands_leaves_polling_its_share() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(10);
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(256);
    let _connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    let (mut last, _) = next_reading(&mut rx).await;
    write_nonstop(&writer, 8);
    let period = polled(Table::Holding, 0).scan_rate;
    for _ in 0..5 {
        let (at, outcomes) = next_reading(&mut rx).await;
        assert!(matches!(outcomes[..], [(0, Outcome::Value(_))]));
        assert!(at - last <= period + Duration::from_millis(100), "{:?} between readings", at - last);
        last = at;
    }
    assert!(writes(&dev).len() > 100, "the commands went on: {}", writes(&dev).len());
}

#[tokio::test(start_paused = true)]
async fn req_drv_008_at_most_two_commands_go_between_the_reads_of_a_scan() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(10);
    let (writer, writes_inbox) = write_channel();
    let (tx, mut rx) = mpsc::channel(256);
    let points: Vec<PointConfig> = (0..10).map(|i| polled(Table::Holding, i * 10)).collect();
    let _connection = spawn_writable(config(1), points, InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    next_reading(&mut rx).await;
    write_nonstop(&writer, 8);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let functions: Vec<u8> = dev.lock().unwrap().requests.iter().map(|r| r.function).collect();
    let written = functions.iter().filter(|f| **f == WRITE_REGISTER).count();
    let polls = functions.len() - 2 * written;
    assert!((8..=10).contains(&polls) && written >= 2 * (polls - 2) && written <= 2 * polls + 1, "{polls} polls, {written} writes");
}

#[tokio::test(start_paused = true)]
async fn req_drv_033_a_write_that_finds_the_queue_full_is_told_so_not_that_the_connection_is_down() {
    let dev = device();
    dev.lock().unwrap().delay = Duration::from_millis(100);
    let (writer, writes_inbox) = write_channel();
    let (tx, rx) = mpsc::channel(256);
    let _seen = drain(rx);
    let connection = spawn_writable(config(1), vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut sent = tokio::task::JoinSet::new();
    for i in 0..20 {
        let writer = writer.clone();
        sent.spawn(async move { writer.write(0x100 + i, WriteData::Registers(vec![i]), soon()).await });
    }
    let outcomes = sent.join_all().await;
    let busy = outcomes.iter().filter(|o| **o == WriteOutcome::NotWritten(NotWritten::Busy)).count();
    let written = outcomes.iter().filter(|o| matches!(o, WriteOutcome::ReadBack(_))).count();
    assert_eq!((busy, written), (4, 16));
    assert!(connection.health().online());
}

#[tokio::test(start_paused = true)]
async fn req_cmd_009_the_grace_window_outlasts_the_slowest_write_and_read_back() {
    for retries in 0..4 {
        let dev = device();
        let (writer, writes_inbox) = write_channel();
        let (tx, mut rx) = mpsc::channel(64);
        let config = config(retries);
        let timeout = config.timeout;
        let _connection =
            spawn_writable(config, vec![polled(Table::Holding, 0)], InMemory(dev.clone()), tx, quick(), writes_inbox).unwrap();
        next_reading(&mut rx).await;
        let _seen = drain(rx);
        dev.lock().unwrap().answer_delays = [timeout - Duration::from_millis(1)].into();
        dev.lock().unwrap().hang_read_back = true;
        let sent = Instant::now();
        assert_eq!(writer.write(0x10, WriteData::Registers(vec![40]), soon()).await, WriteOutcome::ReadBackFailed);
        let took = sent.elapsed();
        let attempts = retries + 2;
        assert!(took > timeout * attempts - timeout / 2 && took <= timeout * attempts, "{took:?} with {retries} retries");
        assert!(took <= grace(Millis::ZERO, Millis::from_duration(timeout), retries).to_duration());
    }
}
