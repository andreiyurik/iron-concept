use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_domain::decode::ByteOrder;
use iron_domain::source::Table;
use iron_domain::TagType;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::net::TcpListener;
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
    pub answer_delays: VecDeque<Duration>,
    pub hang: bool,
    pub stale_first: bool,
    pub corrupt_next: usize,
    pub close_on_request: Option<usize>,
    pub refuse_connects: usize,
    pub panic_connects: usize,
    pub discard_writes: bool,
    pub hang_writes: bool,
    pub close_on_write: bool,
    pub fail_read_back: bool,
    pub hang_read_back: bool,
    pub requests: Vec<Request>,
    pub writes: Vec<Write>,
    pub connects: Vec<Instant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub function: u8,
    pub start: u16,
    pub values: Vec<u16>,
    pub at: Instant,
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
        answer_delays: VecDeque::new(),
        hang: false,
        stale_first: false,
        corrupt_next: 0,
        close_on_request: None,
        refuse_connects: 0,
        panic_connects: 0,
        discard_writes: false,
        hang_writes: false,
        close_on_write: false,
        fail_read_back: false,
        hang_read_back: false,
        requests: Vec::new(),
        writes: Vec::new(),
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

pub(crate) fn answer(device: &Device, function: u8, start: u16, count: u16) -> Vec<u8> {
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

pub const WRITE_COIL: u8 = 5;
pub const WRITE_REGISTER: u8 = 6;
pub const WRITE_REGISTERS: u8 = 16;

pub fn writes(device: &Shared) -> Vec<(u8, u16, Vec<u16>)> {
    device.lock().unwrap().writes.iter().map(|w| (w.function, w.start, w.values.clone())).collect()
}

pub(crate) fn write(device: &mut Device, pdu: &[u8]) -> Vec<u8> {
    let function = pdu[0];
    let exception = |code: u8| vec![function | 0x80, code];
    let start = u16::from_be_bytes([pdu[1], pdu[2]]);
    let (table, values): (Table, Vec<u16>) = match function {
        WRITE_COIL => match u16::from_be_bytes([pdu[3], pdu[4]]) {
            0xFF00 => (Table::Coil, vec![1]),
            0x0000 => (Table::Coil, vec![0]),
            _ => return exception(ILLEGAL_DATA_VALUE),
        },
        WRITE_REGISTER => (Table::Holding, vec![u16::from_be_bytes([pdu[3], pdu[4]])]),
        _ => {
            let count = usize::from(u16::from_be_bytes([pdu[3], pdu[4]]));
            let bytes = pdu.get(5).map_or(0, |b| usize::from(*b));
            if !(1..=123).contains(&count) || bytes != count * 2 || pdu.len() != 6 + bytes {
                return exception(ILLEGAL_DATA_VALUE);
            }
            (Table::Holding, pdu[6..].as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect())
        }
    };
    let end = usize::from(start) + values.len();
    if end > 0x1_0000
        || device.exceptions.iter().any(|(t, a)| *t == table && usize::from(*a) >= usize::from(start) && usize::from(*a) < end)
    {
        return exception(device.exception_code);
    }
    device.writes.push(Write { function, start, values: values.clone(), at: Instant::now() });
    if !device.discard_writes {
        for (i, v) in values.iter().enumerate() {
            match table {
                Table::Coil => device.coils[usize::from(start) + i] = *v != 0,
                _ => device.holding[usize::from(start) + i] = *v,
            }
        }
    }
    if function == WRITE_REGISTERS {
        pdu[..5].to_vec()
    } else {
        pdu.to_vec()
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
        if stream.read_exact(&mut pdu).await.is_err() || pdu.len() < 5 {
            return;
        }
        let transaction = u16::from_be_bytes([header[0], header[1]]);
        let function = pdu[0];
        let start = u16::from_be_bytes([pdu[1], pdu[2]]);
        let count = u16::from_be_bytes([pdu[3], pdu[4]]);
        let writing = matches!(function, WRITE_COIL | WRITE_REGISTER | WRITE_REGISTERS);
        if !writing && pdu.len() != 5 {
            return;
        }
        served += 1;
        let (reply, unit, delay, hang, stale, corrupt, close) = {
            let mut d = device.lock().unwrap();
            d.requests.push(Request { function, start, count, at: Instant::now() });
            let corrupt = d.corrupt_next > 0;
            if corrupt {
                d.corrupt_next -= 1;
            }
            if writing && d.close_on_write {
                d.writes.push(Write { function, start, values: Vec::new(), at: Instant::now() });
                return;
            }
            let of_a_write = !writing && d.writes.iter().any(|w| w.start >= start && w.start < start.saturating_add(count));
            let hang = d.hang || (writing && d.hang_writes) || (of_a_write && d.hang_read_back);
            if writing && hang {
                d.writes.push(Write { function, start, values: Vec::new(), at: Instant::now() });
            }
            let reply = if writing && !hang {
                write(&mut d, &pdu)
            } else if of_a_write && d.fail_read_back {
                vec![function | 0x80, 0x04]
            } else {
                answer(&d, function, start, count)
            };
            let delay = d.answer_delays.pop_front().unwrap_or(d.delay);
            (reply, d.unit, delay, hang, d.stale_first, corrupt, d.close_on_request == Some(served))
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

pub async fn connect_in_memory(device: &Shared) -> io::Result<DuplexStream> {
    let (refuse, panic) = {
        let mut d = device.lock().unwrap();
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
    tokio::spawn(serve(server, Arc::clone(device)));
    Ok(client)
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
    let mut words: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect();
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
