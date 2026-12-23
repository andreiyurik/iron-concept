use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

pub const INPUTS: (u8, u16) = (0x81, 0);
pub const OUTPUTS: (u8, u16) = (0x82, 0);
pub const MARKERS: (u8, u16) = (0x83, 0);
pub const OUT_OF_RANGE: u8 = 0x05;
pub const DOES_NOT_EXIST: u8 = 0x0A;

#[must_use]
pub fn block(number: u16) -> (u8, u16) {
    (0x84, number)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub area: (u8, u16),
    pub transport_size: u8,
    pub count: u16,
    pub bit_address: u32,
}

pub struct Plc {
    pub memory: BTreeMap<(u8, u16), Vec<u8>>,
    pub slot: u8,
    pub pdu: u16,
    pub access_denied: bool,
    pub write_code: Option<u8>,
    pub discard_writes: bool,
    pub ignore_reads: usize,
    pub close_on_write: bool,
    pub answer_delays: VecDeque<Duration>,
    pub bytes_per_fragment: usize,
    pub reads: Vec<Vec<Asked>>,
    pub writes: Vec<(Asked, Vec<u8>)>,
    pub longest_answer: usize,
}

pub type Shared = Arc<Mutex<Plc>>;

#[must_use]
pub fn plc(memory: impl IntoIterator<Item = ((u8, u16), Vec<u8>)>) -> Shared {
    Arc::new(Mutex::new(Plc {
        memory: memory.into_iter().collect(),
        slot: 1,
        pdu: 240,
        access_denied: false,
        write_code: None,
        discard_writes: false,
        ignore_reads: 0,
        close_on_write: false,
        answer_delays: VecDeque::new(),
        bytes_per_fragment: usize::MAX,
        reads: Vec::new(),
        writes: Vec::new(),
        longest_answer: 0,
    }))
}

pub async fn listen(plc: Shared) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, Arc::clone(&plc)));
        }
    });
    address
}

async fn telegram<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<Vec<u8>> {
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    let mut body = vec![0u8; usize::from(u16::from_be_bytes([head[2], head[3]])) - 4];
    stream.read_exact(&mut body).await?;
    Ok(body)
}

async fn send<S: AsyncWrite + Unpin>(stream: &mut S, body: &[u8]) -> io::Result<()> {
    let [high, low] = u16::try_from(body.len() + 4).unwrap().to_be_bytes();
    stream.write_all(&[&[3, 0, high, low], body].concat()).await
}

fn asked(pointer: &[u8]) -> Asked {
    assert_eq!(pointer[..3], [0x12, 0x0A, 0x10], "an S7ANY pointer");
    let word = |i: usize| u16::from_be_bytes([pointer[i], pointer[i + 1]]);
    Asked {
        area: (pointer[8], word(6)),
        transport_size: pointer[3],
        count: word(4),
        bit_address: u32::from_be_bytes([0, pointer[9], pointer[10], pointer[11]]),
    }
}

fn read_item(plc: &Plc, item: &Asked) -> Vec<u8> {
    let refused = |code: u8| vec![code, 0, 0, 0];
    let Some(memory) = plc.memory.get(&item.area) else { return refused(DOES_NOT_EXIST) };
    let start = item.bit_address as usize / 8;
    match memory.get(start..start + usize::from(item.count)) {
        Some(bytes) => {
            let [high, low] = (item.count * 8).to_be_bytes();
            [&[0xFF, 4, high, low], bytes].concat()
        }
        None => refused(OUT_OF_RANGE),
    }
}

fn read(plc: &mut Plc, parameters: &[u8]) -> Vec<u8> {
    let items: Vec<Asked> = parameters[2..].chunks(12).map(asked).collect();
    assert_eq!(items.len(), usize::from(parameters[1]));
    let mut data = Vec::new();
    for item in &items {
        data.resize(data.len().next_multiple_of(2), 0);
        data.extend(read_item(plc, item));
    }
    plc.reads.push(items);
    data
}

fn write(plc: &mut Plc, parameters: &[u8], data: &[u8]) -> u8 {
    let (item, bytes) = (asked(&parameters[2..]), data[4..].to_vec());
    plc.writes.push((item.clone(), bytes.clone()));
    if let Some(code) = plc.write_code {
        return code;
    }
    if plc.discard_writes {
        return 0xFF;
    }
    let start = item.bit_address as usize / 8;
    let Some(target) = plc.memory.get_mut(&item.area).and_then(|m| m.get_mut(start..start + bytes.len())) else { return OUT_OF_RANGE };
    if item.transport_size == 1 {
        let mask = 1 << (item.bit_address % 8);
        target[0] = if bytes[0] == 0 { target[0] & !mask } else { target[0] | mask };
    } else {
        target.copy_from_slice(&bytes);
    }
    0xFF
}

fn answer(plc: &mut Plc, message: &[u8]) -> Option<Vec<u8>> {
    let word = |i: usize| usize::from(u16::from_be_bytes([message[i], message[i + 1]]));
    let (parameters, data) = message[10..].split_at(word(6));
    let mut error = [0, 0];
    let (parameters, data) = match parameters[0] {
        0xF0 => {
            let [high, low] = plc.pdu.to_be_bytes();
            (vec![0xF0, 0, 0, 1, 0, 1, high, low], Vec::new())
        }
        _ if plc.access_denied => {
            error = [0x81, 0x04];
            (Vec::new(), Vec::new())
        }
        4 if plc.ignore_reads > 0 => {
            plc.ignore_reads -= 1;
            return None;
        }
        4 => (vec![4, parameters[1]], read(plc, parameters)),
        5 => (vec![5, 1], vec![write(plc, parameters, data)]),
        function => panic!("function {function:#x} is not one the driver may use"),
    };
    let len = |part: &[u8]| u16::try_from(part.len()).unwrap().to_be_bytes();
    let answer = [&[0x32, 3, 0, 0, message[4], message[5]], &len(&parameters)[..], &len(&data), &error, &parameters, &data].concat();
    assert!(message.len() <= usize::from(plc.pdu) || message[10] == 0xF0, "a request longer than the PDU");
    plc.longest_answer = plc.longest_answer.max(answer.len());
    Some(answer)
}

pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, plc: Shared) -> io::Result<()> {
    let request = telegram(&mut stream).await?;
    if request[1] != 0xE0 || request[request.len() - 1] != plc.lock().unwrap().slot {
        return Ok(());
    }
    send(&mut stream, &[6, 0xD0, 0, 1, 0, 1, 0]).await?;
    loop {
        let message = telegram(&mut stream).await?;
        let (answered, delay, fragment) = {
            let mut plc = plc.lock().unwrap();
            if plc.close_on_write && message[13] == 5 {
                return Ok(());
            }
            let delay = if message[13] == 0xF0 { None } else { plc.answer_delays.pop_front() };
            (answer(&mut plc, &message[3..]), delay.unwrap_or_default(), plc.bytes_per_fragment)
        };
        if let Some(answered) = answered {
            let last = answered.len().div_ceil(fragment) - 1;
            for (i, part) in answered.chunks(fragment).enumerate() {
                if i == last {
                    tokio::time::sleep(delay).await;
                }
                send(&mut stream, &[&[2, 0xF0, if i == last { 0x80 } else { 0 }], part].concat()).await?;
            }
        }
    }
}
