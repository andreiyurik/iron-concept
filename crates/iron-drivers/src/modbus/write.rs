use std::sync::Arc;

use iron_domain::source::Table;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex};

use super::client::{Client, ReadError};
use super::frame::{Frame, Reply, EXCEPTION_FLAG, MBAP_LEN};

pub const WRITE_COIL: u8 = 0x05;
pub const WRITE_REGISTER: u8 = 0x06;
pub const WRITE_REGISTERS: u8 = 0x10;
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

    fn pdu(&self, address: u16) -> Vec<u8> {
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

#[must_use]
pub fn write_request(transaction: u16, unit: u8, address: u16, data: &WriteData) -> Vec<u8> {
    let pdu = data.pdu(address);
    let mut frame = Vec::with_capacity(MBAP_LEN + pdu.len());
    frame.extend(transaction.to_be_bytes());
    frame.extend([0, 0]);
    frame.extend(u16::try_from(pdu.len() + 1).unwrap_or(u16::MAX).to_be_bytes());
    frame.push(unit);
    frame.extend(pdu);
    frame
}

pub fn parse_write_reply(frame: &Frame, address: u16, data: &WriteData) -> Result<Option<u8>, String> {
    let function = data.function();
    let pdu = &frame.pdu;
    if pdu[0] == function | EXCEPTION_FLAG {
        return match pdu[1..] {
            [code] => Ok(Some(code)),
            _ => Err(format!("exception response of {} bytes, expected 2", pdu.len())),
        };
    }
    if pdu[0] != function {
        return Err(format!("function code {} answered a write with function code {function}", pdu[0]));
    }
    let request = data.pdu(address);
    let expected = if function == WRITE_REGISTERS { &request[..5] } else { &request[..] };
    if pdu.as_slice() != expected {
        return Err(format!("the write response {pdu:02x?} does not echo the request {expected:02x?}"));
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    ReadBack(Reply),
    Exception(u8),
    Down,
    Unknown,
    ReadBackFailed,
}

#[derive(Debug)]
pub(crate) struct WriteRequest {
    address: u16,
    data: WriteData,
    answer: oneshot::Sender<WriteOutcome>,
}

#[derive(Debug, Clone)]
pub struct Writer {
    requests: mpsc::Sender<WriteRequest>,
}

#[derive(Debug, Clone)]
pub struct Writes {
    pub(crate) requests: Arc<AsyncMutex<mpsc::Receiver<WriteRequest>>>,
}

pub const WRITE_QUEUE: usize = 16;

#[must_use]
pub fn write_channel() -> (Writer, Writes) {
    let (requests, inbox) = mpsc::channel(WRITE_QUEUE);
    (Writer { requests }, Writes { requests: Arc::new(AsyncMutex::new(inbox)) })
}

impl Writer {
    pub async fn write(&self, address: u16, data: WriteData) -> WriteOutcome {
        let (answer, answered) = oneshot::channel();
        if self.requests.try_send(WriteRequest { address, data, answer }).is_err() {
            return WriteOutcome::Down;
        }
        answered.await.unwrap_or(WriteOutcome::Unknown)
    }
}

impl Writes {
    pub(crate) fn none() -> Writes {
        write_channel().1
    }
}

pub(crate) async fn refuse_while_down(inbox: &mut mpsc::Receiver<WriteRequest>) {
    while let Some(request) = inbox.recv().await {
        let _ = request.answer.send(WriteOutcome::Down);
    }
    std::future::pending::<()>().await;
}

pub(crate) fn refuse_queued(inbox: &mut mpsc::Receiver<WriteRequest>) {
    while let Ok(request) = inbox.try_recv() {
        let _ = request.answer.send(WriteOutcome::Down);
    }
}

pub(crate) async fn serve_write<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, request: WriteRequest) -> bool {
    let WriteRequest { address, data, answer } = request;
    let outcome = match client.write(address, &data).await {
        Ok(Some(code)) => WriteOutcome::Exception(code),
        Ok(None) => match client.read(data.table(), address, data.count()).await {
            Ok(Reply::Exception(_)) | Err(_) => WriteOutcome::ReadBackFailed,
            Ok(reply) => WriteOutcome::ReadBack(reply),
        },
        Err(ReadError::Timeout | ReadError::Io(_) | ReadError::Invalid(_)) => WriteOutcome::Unknown,
    };
    let usable = matches!(outcome, WriteOutcome::ReadBack(_) | WriteOutcome::Exception(_));
    let _ = answer.send(outcome);
    usable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pdu: &[u8]) -> Frame {
        Frame { transaction: 1, unit: 1, pdu: pdu.to_vec() }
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
        assert_eq!(parse_write_reply(&frame(&[5, 0, 0xAC, 0xFF, 0]), 0xAC, &coil), Ok(None));
        assert!(parse_write_reply(&frame(&[5, 0, 0xAC, 0, 0]), 0xAC, &coil).is_err());
        assert_eq!(parse_write_reply(&frame(&[0x85, 2]), 0xAC, &coil), Ok(Some(2)));
        let words = WriteData::Registers(vec![1, 2]);
        assert_eq!(parse_write_reply(&frame(&[0x10, 0, 1, 0, 2]), 1, &words), Ok(None));
        assert!(parse_write_reply(&frame(&[0x10, 0, 1, 0, 1]), 1, &words).is_err());
        assert!(parse_write_reply(&frame(&[0x06, 0, 1, 0, 1]), 1, &words).is_err());
    }
}
