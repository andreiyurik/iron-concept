use iron_config::protocol::s7::{Area, Item, Size};

pub const PDU_REQUESTED: u16 = 960;
pub const PDU_AT_LEAST: u16 = 112;
pub const ITEMS_AT_MOST: usize = 20;
pub const REQUEST_HEADER: usize = 12;
pub const REQUEST_ITEM: usize = 12;
pub const REPLY_HEADER: usize = 14;
pub const REPLY_ITEM: usize = 4;
pub const ITEM_DONE: u8 = 0xFF;

const TPKT_VERSION: u8 = 3;
const TPKT_LEN: usize = 4;
const S7: u8 = 0x32;
const JOB: u8 = 1;
const ACK: u8 = 2;
const ACK_DATA: u8 = 3;
const SETUP: u8 = 0xF0;
const READ: u8 = 4;
const WRITE: u8 = 5;
const OPERATOR_PANEL: u8 = 2;
const CONNECT_CONFIRM: u8 = 0xD0;
const DISCONNECT_REQUEST: u8 = 0x80;
const DATA: u8 = 0xF0;
const LAST_UNIT: u8 = 0x80;
const COUNTED_IN_BITS: [u8; 3] = [3, 4, 5];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub area: Area,
    pub start: u16,
    pub len: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    Accepted,
    Refused,
    Data { last: bool, bytes: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub reference: u16,
    pub error: (u8, u8),
    parameters: Vec<u8>,
    data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply<T> {
    Done(T),
    Refused { class: u8, code: u8 },
}

pub type Items = Vec<Result<Vec<u8>, u8>>;

fn telegram(payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(TPKT_LEN + payload.len()).unwrap_or(u16::MAX);
    [&[TPKT_VERSION, 0], &len.to_be_bytes()[..], payload].concat()
}

#[must_use]
pub fn connect_request(rack: u8, slot: u8) -> Vec<u8> {
    let place = (rack << 5) | slot;
    telegram(&[17, 0xE0, 0, 0, 0, 1, 0, 0xC0, 1, 10, 0xC1, 2, 1, 0, 0xC2, 2, OPERATOR_PANEL, place])
}

fn job(reference: u16, parameters: &[u8], data: &[u8]) -> Vec<u8> {
    let len = |part: &[u8]| u16::try_from(part.len()).unwrap_or(u16::MAX).to_be_bytes();
    let header = [&[2, DATA, LAST_UNIT, S7, JOB, 0, 0], &reference.to_be_bytes()[..], &len(parameters), &len(data)].concat();
    telegram(&[&header, parameters, data].concat())
}

#[must_use]
pub fn setup_request(reference: u16) -> Vec<u8> {
    let [high, low] = PDU_REQUESTED.to_be_bytes();
    job(reference, &[SETUP, 0, 0, 1, 0, 1, high, low], &[])
}

fn pointer(transport_size: u8, count: u16, area: Area, bit_address: u32) -> [u8; REQUEST_ITEM] {
    let (code, block) = match area {
        Area::Input => (0x81, 0),
        Area::Output => (0x82, 0),
        Area::Marker => (0x83, 0),
        Area::Block(number) => (0x84, number),
    };
    let ([c0, c1], [b0, b1], [_, a0, a1, a2]) = (count.to_be_bytes(), block.to_be_bytes(), bit_address.to_be_bytes());
    [0x12, 0x0A, 0x10, transport_size, c0, c1, b0, b1, code, a0, a1, a2]
}

#[must_use]
pub fn read_request(reference: u16, ranges: &[Range]) -> Vec<u8> {
    let mut parameters = vec![READ, u8::try_from(ranges.len()).unwrap_or(u8::MAX)];
    for r in ranges {
        parameters.extend(pointer(2, r.len, r.area, u32::from(r.start) * 8));
    }
    job(reference, &parameters, &[])
}

#[must_use]
pub fn write_request(reference: u16, item: &Item, bytes: &[u8]) -> Vec<u8> {
    let (transport_size, bit) = match item.size {
        Size::Bit(bit) => (1, bit),
        Size::Byte => (2, 0),
        Size::Word => (4, 0),
        Size::DoubleWord => (6, 0),
    };
    let (data_size, bits) = if matches!(item.size, Size::Bit(_)) { (3, 1) } else { (4, item.size.bytes() * 8) };
    let target = pointer(transport_size, 1, item.area, u32::from(item.byte) * 8 + u32::from(bit));
    let [b0, b1] = bits.to_be_bytes();
    job(reference, &[&[WRITE, 1], &target[..]].concat(), &[&[0, data_size, b0, b1], bytes].concat())
}

pub fn take_transport(buffer: &mut Vec<u8>) -> Result<Option<Transport>, String> {
    let [version, _, high, low, ..] = buffer[..] else { return Ok(None) };
    let len = usize::from(u16::from_be_bytes([high, low]));
    if version != TPKT_VERSION || len < TPKT_LEN + 2 {
        return Err(format!("not an ISO-on-TCP telegram: version {version}, length {len}"));
    }
    if buffer.len() < len {
        return Ok(None);
    }
    let telegram: Vec<u8> = buffer.drain(..len).collect();
    match telegram[TPKT_LEN..] {
        [_, CONNECT_CONFIRM, ..] => Ok(Some(Transport::Accepted)),
        [_, DISCONNECT_REQUEST, ..] => Ok(Some(Transport::Refused)),
        [2, DATA, unit, ref bytes @ ..] => Ok(Some(Transport::Data { last: unit & LAST_UNIT != 0, bytes: bytes.to_vec() })),
        [_, kind, ..] => Err(format!("unexpected transport message 0x{kind:02X}")),
        _ => Err("a transport message without a type".to_string()),
    }
}

pub fn parse_message(bytes: &[u8]) -> Result<Message, String> {
    let [S7, ACK | ACK_DATA, _, _, r0, r1, p0, p1, d0, d1, class, code, ref rest @ ..] = *bytes else {
        return Err("not an S7 answer".to_string());
    };
    let (parameters, data) = (usize::from(u16::from_be_bytes([p0, p1])), usize::from(u16::from_be_bytes([d0, d1])));
    if rest.len() != parameters + data {
        return Err(format!("an S7 answer of {} bytes declares {parameters} + {data}", rest.len()));
    }
    let (parameters, data) = rest.split_at(parameters);
    Ok(Message { reference: u16::from_be_bytes([r0, r1]), error: (class, code), parameters: parameters.to_vec(), data: data.to_vec() })
}

impl Message {
    fn refused<T>(&self) -> Option<Reply<T>> {
        let (class, code) = self.error;
        (self.error != (0, 0)).then_some(Reply::Refused { class, code })
    }

    pub fn pdu_len(&self) -> Result<u16, String> {
        match (self.error, &self.parameters[..]) {
            ((0, 0), [SETUP, _, _, _, _, _, high, low]) => {
                let len = u16::from_be_bytes([*high, *low]).min(PDU_REQUESTED);
                if len < PDU_AT_LEAST {
                    return Err(format!("the CPU offers a PDU of {len} bytes, too short to use"));
                }
                Ok(len)
            }
            ((0, 0), _) => Err("not an answer to the S7 setup".to_string()),
            ((class, code), _) => Err(format!("the CPU refused the S7 setup with error 0x{class:02X}{code:02X}")),
        }
    }

    pub fn read(&self, ranges: &[Range]) -> Result<Reply<Items>, String> {
        if let Some(refused) = self.refused() {
            return Ok(refused);
        }
        if self.parameters.len() != 2 || self.parameters[0] != READ || usize::from(self.parameters[1]) != ranges.len() {
            return Err(format!("not an answer to a read of {} items", ranges.len()));
        }
        let mut rest = &self.data[..];
        let mut items = Vec::with_capacity(ranges.len());
        for range in ranges {
            let [code, unit, l0, l1, ref tail @ ..] = *rest else { return Err("the read answer ends before its last item".to_string()) };
            let declared = usize::from(u16::from_be_bytes([l0, l1]));
            let len = match unit {
                0 => 0,
                unit if COUNTED_IN_BITS.contains(&unit) => declared.div_ceil(8),
                _ => declared,
            };
            let bytes = tail.get(..len).ok_or("a read item is cut short")?;
            if code == ITEM_DONE && len != usize::from(range.len) {
                return Err(format!("{len} bytes answer a read of {}", range.len));
            }
            items.push(if code == ITEM_DONE { Ok(bytes.to_vec()) } else { Err(code) });
            rest = tail.get(len + len % 2..).unwrap_or_default();
        }
        Ok(Reply::Done(items))
    }

    pub fn written(&self) -> Result<Reply<Result<(), u8>>, String> {
        if let Some(refused) = self.refused() {
            return Ok(refused);
        }
        match (&self.parameters[..], &self.data[..]) {
            ([WRITE, 1], [ITEM_DONE]) => Ok(Reply::Done(Ok(()))),
            ([WRITE, 1], [code]) => Ok(Reply::Done(Err(*code))),
            _ => Err("not an answer to a write of one item".to_string()),
        }
    }
}
