#![allow(dead_code)]

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_domain::decode::ByteOrder;
use iron_domain::poll::Outcome;
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use iron_drivers::modbus::{Connector, Event, PointConfig};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const ILLEGAL_DATA_ADDRESS: u8 = 2;
pub const ILLEGAL_DATA_VALUE: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub function: u8,
    pub start: u16,
    pub count: u16,
    pub at: Instant,
}

pub struct Device {
    pub unit: u8,
    pub holding: Vec<u16>,
    pub input: Vec<u16>,
    pub coils: Vec<bool>,
    pub discrete: Vec<bool>,
    pub exceptions: Vec<(Table, u16)>,
    pub exception_code: u8,
    pub delay: Duration,
    pub hang: bool,
    pub stale_first: bool,
    pub corrupt_next: usize,
    pub close_on_request: Option<usize>,
    pub refuse_connects: usize,
    pub panic_connects: usize,
    pub requests: Vec<Request>,
    pub connects: Vec<Instant>,
}

pub type Shared = Arc<Mutex<Device>>;

pub fn device() -> Shared {
    Arc::new(Mutex::new(Device {
        unit: 1,
        holding: vec![0; 0x1_0000],
        input: vec![0; 0x1_0000],
        coils: vec![false; 0x1_0000],
        discrete: vec![false; 0x1_0000],
        exceptions: Vec::new(),
        exception_code: ILLEGAL_DATA_ADDRESS,
        delay: Duration::ZERO,
        hang: false,
        stale_first: false,
        corrupt_next: 0,
        close_on_request: None,
        refuse_connects: 0,
        panic_connects: 0,
        requests: Vec::new(),
        connects: Vec::new(),
    }))
}

pub fn requests(device: &Shared) -> Vec<(u8, u16, u16)> {
    device.lock().unwrap().requests.iter().map(|r| (r.function, r.start, r.count)).collect()
}

fn mbap(transaction: u16, unit: u8, pdu: &[u8]) -> Vec<u8> {
    let length = u16::try_from(pdu.len() + 1).unwrap();
    let mut frame = Vec::with_capacity(7 + pdu.len());
    frame.extend(transaction.to_be_bytes());
    frame.extend([0, 0]);
    frame.extend(length.to_be_bytes());
    frame.push(unit);
    frame.extend(pdu);
    frame
}

fn answer(device: &Device, function: u8, start: u16, count: u16) -> Vec<u8> {
    let exception = |code: u8| vec![function | 0x80, code];
    let (table, limit) = match function {
        1 => (Table::Coil, 2000),
        2 => (Table::Discrete, 2000),
        3 => (Table::Holding, 125),
        4 => (Table::Input, 125),
        _ => return exception(1),
    };
    if count == 0 || count > limit {
        return exception(ILLEGAL_DATA_VALUE);
    }
    let end = u32::from(start) + u32::from(count);
    if end > 0x1_0000 || device.exceptions.iter().any(|(t, a)| *t == table && u32::from(*a) >= u32::from(start) && u32::from(*a) < end) {
        return exception(device.exception_code);
    }
    let range = usize::from(start)..end as usize;
    match table {
        Table::Coil | Table::Discrete => {
            let bits = if table == Table::Coil { &device.coils[range] } else { &device.discrete[range] };
            let mut bytes = vec![0u8; bits.len().div_ceil(8)];
            for (i, bit) in bits.iter().enumerate() {
                if *bit {
                    bytes[i / 8] |= 1 << (i % 8);
                }
            }
            let mut pdu = vec![function, u8::try_from(bytes.len()).unwrap()];
            pdu.extend(bytes);
            pdu
        }
        Table::Holding | Table::Input => {
            let words = if table == Table::Holding { &device.holding[range] } else { &device.input[range] };
            let mut pdu = vec![function, u8::try_from(words.len() * 2).unwrap()];
            for w in words {
                pdu.extend(w.to_be_bytes());
            }
            pdu
        }
    }
}

pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, device: Shared) {
    let mut served = 0usize;
    loop {
        let mut header = [0u8; 7];
        if stream.read_exact(&mut header).await.is_err() {
            return;
        }
        let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
        let mut pdu = vec![0u8; length.saturating_sub(1)];
        if stream.read_exact(&mut pdu).await.is_err() || pdu.len() != 5 {
            return;
        }
        let transaction = u16::from_be_bytes([header[0], header[1]]);
        let function = pdu[0];
        let start = u16::from_be_bytes([pdu[1], pdu[2]]);
        let count = u16::from_be_bytes([pdu[3], pdu[4]]);
        served += 1;
        let (reply, unit, delay, hang, stale, corrupt, close) = {
            let mut d = device.lock().unwrap();
            d.requests.push(Request { function, start, count, at: Instant::now() });
            let corrupt = d.corrupt_next > 0;
            if corrupt {
                d.corrupt_next -= 1;
            }
            (answer(&d, function, start, count), d.unit, d.delay, d.hang, d.stale_first, corrupt, d.close_on_request == Some(served))
        };
        if close {
            return;
        }
        if hang {
            continue;
        }
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if stale {
            let mut garbage = reply.clone();
            for b in garbage.iter_mut().skip(2) {
                *b = 0xEE;
            }
            if stream.write_all(&mbap(transaction.wrapping_sub(1), unit, &garbage)).await.is_err() {
                return;
            }
        }
        let mut reply = reply;
        if corrupt {
            reply.push(0);
        }
        if stream.write_all(&mbap(transaction, unit, &reply)).await.is_err() {
            return;
        }
    }
}

pub async fn listen(device: Shared) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            device.lock().unwrap().connects.push(Instant::now());
            tokio::spawn(serve(stream, Arc::clone(&device)));
        }
    });
    address
}

pub struct InMemory(pub Shared);

impl Connector for InMemory {
    type Stream = DuplexStream;

    async fn connect(&self) -> io::Result<DuplexStream> {
        let (refuse, panic) = {
            let mut d = self.0.lock().unwrap();
            d.connects.push(Instant::now());
            let panic = d.panic_connects > 0;
            let refuse = !panic && d.refuse_connects > 0;
            if panic {
                d.panic_connects -= 1;
            } else if refuse {
                d.refuse_connects -= 1;
            }
            (refuse, panic)
        };
        assert!(!panic, "injected driver panic");
        if refuse {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        let (client, server) = tokio::io::duplex(8192);
        tokio::spawn(serve(server, Arc::clone(&self.0)));
        Ok(client)
    }
}

pub fn point(table: Table, address: u16, ty: TagType) -> PointConfig {
    PointConfig { table, address, bit: None, ty, order: None, scan_rate: Duration::from_secs(1) }
}

pub fn encode(ty: TagType, order: ByteOrder, value: f64) -> Vec<u16> {
    let bytes: Vec<u8> = match ty {
        TagType::Int16 => (value as i16).to_be_bytes().to_vec(),
        TagType::Uint16 => (value as u16).to_be_bytes().to_vec(),
        TagType::Int32 => (value as i32).to_be_bytes().to_vec(),
        TagType::Uint32 => (value as u32).to_be_bytes().to_vec(),
        TagType::Float32 => (value as f32).to_be_bytes().to_vec(),
        TagType::Float64 => value.to_be_bytes().to_vec(),
        TagType::Bool => vec![0, u8::from(value != 0.0)],
    };
    let mut words: Vec<u16> = bytes.chunks_exact(2).map(|w| u16::from_be_bytes([w[0], w[1]])).collect();
    if matches!(order, ByteOrder::Badc | ByteOrder::Dcba) {
        for w in &mut words {
            *w = w.swap_bytes();
        }
    }
    if matches!(order, ByteOrder::Cdab | ByteOrder::Dcba) {
        words.reverse();
    }
    words
}

pub async fn next_reading(events: &mut mpsc::Receiver<Event>) -> (std::time::SystemTime, Vec<(usize, Outcome)>) {
    loop {
        match tokio::time::timeout(Duration::from_secs(300), events.recv()).await.expect("no event within 300s").expect("channel closed") {
            Event::Reading { at, outcomes, .. } => return (at, outcomes),
            Event::Exception { .. } | Event::Undecodable { .. } | Event::UnitMismatch { .. } => {}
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
