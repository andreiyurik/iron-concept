use iron_domain::source::Table;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::client::{Client, Line, WriteError};
use super::pdu::{Reply, EXCEPTION_FLAG};
use crate::writes::{self, NotWritten, Refusable};

pub const WRITE_COIL: u8 = 0x05;
pub const WRITE_REGISTER: u8 = 0x06;
pub const WRITE_REGISTERS: u8 = 0x10;
pub const WRITE_ANSWER_LEN: usize = 5;
pub const MAX_WRITE_REGISTERS: usize = 123;
const COIL_ON: u16 = 0xFF00;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteData {
    Coil(bool),
    Registers(Vec<u16>),
}

impl WriteData {
    #[must_use]
    pub fn function(&self) -> u8 {
        match self {
            WriteData::Coil(_) => WRITE_COIL,
            WriteData::Registers(words) if words.len() == 1 => WRITE_REGISTER,
            WriteData::Registers(_) => WRITE_REGISTERS,
        }
    }

    #[must_use]
    pub fn table(&self) -> Table {
        match self {
            WriteData::Coil(_) => Table::Coil,
            WriteData::Registers(_) => Table::Holding,
        }
    }

    #[must_use]
    pub fn count(&self) -> u16 {
        match self {
            WriteData::Coil(_) => 1,
            WriteData::Registers(words) => u16::try_from(words.len()).unwrap_or(u16::MAX),
        }
    }

    #[must_use]
    pub fn request(&self, address: u16) -> Vec<u8> {
        let mut pdu = vec![self.function()];
        pdu.extend(address.to_be_bytes());
        match self {
            WriteData::Coil(on) => pdu.extend((if *on { COIL_ON } else { 0 }).to_be_bytes()),
            WriteData::Registers(words) if words.len() == 1 => pdu.extend(words[0].to_be_bytes()),
            WriteData::Registers(words) => {
                pdu.extend(self.count().to_be_bytes());
                pdu.push(u8::try_from(words.len() * 2).unwrap_or(u8::MAX));
                for w in words {
                    pdu.extend(w.to_be_bytes());
                }
            }
        }
        pdu
    }
}

pub fn parse_write_reply(pdu: &[u8], address: u16, data: &WriteData) -> Result<Option<u8>, String> {
    let function = data.function();
    if pdu[0] == function | EXCEPTION_FLAG {
        return match pdu[1..] {
            [code] => Ok(Some(code)),
            _ => Err(format!("exception response of {} bytes, expected 2", pdu.len())),
        };
    }
    if pdu[0] != function {
        return Err(format!("function code {} answered a write with function code {function}", pdu[0]));
    }
    let request = data.request(address);
    let expected = if function == WRITE_REGISTERS { &request[..WRITE_ANSWER_LEN] } else { &request[..] };
    if pdu != expected {
        return Err(format!("the write response {pdu:02x?} does not echo the request {expected:02x?}"));
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    ReadBack(Reply),
    Exception(u8),
    NotWritten(NotWritten),
    Unknown,
    ReadBackFailed,
}

#[derive(Debug)]
pub struct WriteRequest {
    address: u16,
    data: WriteData,
    until: Instant,
    answer: oneshot::Sender<WriteOutcome>,
}

#[derive(Debug, Clone)]
pub struct Writer {
    requests: writes::Requests<WriteRequest>,
}

pub type Writes = writes::Writes<WriteRequest>;

impl Refusable for WriteRequest {
    fn refuse(self, why: NotWritten) {
        let _ = self.answer.send(WriteOutcome::NotWritten(why));
    }
}

#[must_use]
pub fn write_channel() -> (Writer, Writes) {
    let (requests, inbox) = writes::queue();
    (Writer { requests }, inbox)
}

impl Writer {
    pub async fn write(&self, address: u16, data: WriteData, until: Instant) -> WriteOutcome {
        let (answer, answered) = oneshot::channel();
        if let Err(why) = self.requests.send(WriteRequest { address, data, until, answer }, until) {
            return WriteOutcome::NotWritten(why);
        }
        answered.await.unwrap_or(WriteOutcome::Unknown)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Served {
    Answered,
    NotSent,
    HeldBackByNoise,
    Unanswered,
}

pub(crate) async fn serve_write<L: Line>(client: &mut Client<L>, request: WriteRequest) -> Served {
    let WriteRequest { address, data, until, answer } = request;
    let outcome = match client.write(address, &data, until).await {
        Ok(Some(code)) => WriteOutcome::Exception(code),
        Ok(None) => match client.read(data.table(), address, data.count()).await {
            Ok(Reply::Exception(_)) | Err(_) => WriteOutcome::ReadBackFailed,
            Ok(reply) => WriteOutcome::ReadBack(reply),
        },
        Err(WriteError::TooLate) => WriteOutcome::NotWritten(NotWritten::Expired),
        Err(WriteError::LineNoisy) => WriteOutcome::NotWritten(NotWritten::LineNoisy),
        Err(WriteError::NotAsked) => WriteOutcome::NotWritten(NotWritten::Down),
        Err(WriteError::Unanswered(_)) => WriteOutcome::Unknown,
    };
    let served = match outcome {
        WriteOutcome::ReadBack(_) | WriteOutcome::Exception(_) => Served::Answered,
        WriteOutcome::NotWritten(NotWritten::Expired) => Served::NotSent,
        WriteOutcome::NotWritten(NotWritten::LineNoisy) => Served::HeldBackByNoise,
        WriteOutcome::NotWritten(_) | WriteOutcome::Unknown | WriteOutcome::ReadBackFailed => Served::Unanswered,
    };
    let _ = answer.send(outcome);
    served
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::modbus::mbap::wrap;

    fn write_request(transaction: u16, unit: u8, address: u16, data: &WriteData) -> Vec<u8> {
        wrap(transaction, unit, &data.request(address))
    }

    #[test]
    fn req_drv_032_writes_use_fc05_fc06_and_fc16_as_the_specification_frames_them() {
        assert_eq!(write_request(1, 0x11, 0x00AC, &WriteData::Coil(true)), vec![0, 1, 0, 0, 0, 6, 0x11, 0x05, 0x00, 0xAC, 0xFF, 0x00]);
        assert_eq!(write_request(1, 0x11, 0x00AC, &WriteData::Coil(false))[10..], [0x00, 0x00]);
        assert_eq!(
            write_request(2, 1, 0x0001, &WriteData::Registers(vec![0x0003])),
            vec![0, 2, 0, 0, 0, 6, 1, 0x06, 0x00, 0x01, 0x00, 0x03]
        );
        assert_eq!(
            write_request(3, 1, 0x0001, &WriteData::Registers(vec![0x000A, 0x0102])),
            vec![0, 3, 0, 0, 0, 11, 1, 0x10, 0x00, 0x01, 0x00, 0x02, 0x04, 0x00, 0x0A, 0x01, 0x02]
        );
    }

    #[test]
    fn req_drv_032_a_write_reply_must_echo_the_request_or_be_an_exception() {
        let coil = WriteData::Coil(true);
        assert_eq!(parse_write_reply(&[5, 0, 0xAC, 0xFF, 0], 0xAC, &coil), Ok(None));
        assert!(parse_write_reply(&[5, 0, 0xAC, 0, 0], 0xAC, &coil).is_err());
        assert_eq!(parse_write_reply(&[0x85, 2], 0xAC, &coil), Ok(Some(2)));
        let words = WriteData::Registers(vec![1, 2]);
        assert_eq!(parse_write_reply(&[0x10, 0, 1, 0, 2], 1, &words), Ok(None));
        assert!(parse_write_reply(&[0x10, 0, 1, 0, 1], 1, &words).is_err());
        assert!(parse_write_reply(&[0x06, 0, 1, 0, 1], 1, &words).is_err());
    }
}
