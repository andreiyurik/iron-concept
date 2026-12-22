use std::future::Future;
use std::io;
use std::pin::Pin;
use std::time::Duration;

use iron_domain::source::Table;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{timeout_at, Instant};

use super::mbap::{take_frame, wrap};
use super::pdu::{parse_reply, read_answer_len, read_request, Reply};
use super::write::{parse_write_reply, WriteData, WRITE_ANSWER_LEN};
use crate::tcp::Connector;

#[derive(Debug)]
pub enum ReadError {
    Timeout,
    Unreadable,
    Io(io::Error),
    Invalid(String),
}

impl ReadError {
    #[must_use]
    pub fn may_be_asked_again(&self) -> bool {
        matches!(self, ReadError::Timeout | ReadError::Unreadable)
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Timeout => write!(f, "no answer within the timeout"),
            ReadError::Unreadable => write!(f, "bytes arrived, but no whole frame from this unit"),
            ReadError::Io(e) => write!(f, "connection error: {e}"),
            ReadError::Invalid(m) => write!(f, "invalid response: {m}"),
        }
    }
}

impl std::error::Error for ReadError {}

pub type Awaited<T> = Pin<Box<dyn Future<Output = T> + Send>>;

pub trait Line: Send {
    type PlaceAmongPolls: Send + 'static;
    type Turn: Send + 'static;
    fn place_among_polls(&self) -> Awaited<Self::PlaceAmongPolls>;
    fn turn(&mut self, place: Option<Self::PlaceAmongPolls>) -> impl Future<Output = Self::Turn> + Send;
    fn exchange(&mut self, turn: Self::Turn, request: &[u8], answer_len: usize) -> impl Future<Output = Result<Vec<u8>, ReadError>> + Send;
    fn take_unit_mismatch(&mut self) -> Option<u8> {
        None
    }
}

#[derive(Debug)]
pub struct OpenError(pub Option<String>);

pub trait Medium: Send + Sync + 'static {
    type Line: Line;
    fn open(&self, unit: u8, timeout: Duration) -> impl Future<Output = Result<Self::Line, OpenError>> + Send;
}

impl<C: Connector> Medium for C {
    type Line = Mbap<C::Stream>;

    async fn open(&self, unit: u8, timeout: Duration) -> Result<Mbap<C::Stream>, OpenError> {
        match tokio::time::timeout(timeout, self.connect()).await {
            Ok(Ok(stream)) => Ok(Mbap::new(stream, unit, timeout)),
            Ok(Err(_)) | Err(_) => Err(OpenError(None)),
        }
    }
}

pub struct Mbap<S> {
    stream: S,
    unit: u8,
    timeout: Duration,
    transaction: u16,
    buffer: Vec<u8>,
    unit_mismatch: Option<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> Mbap<S> {
    pub fn new(stream: S, unit: u8, timeout: Duration) -> Mbap<S> {
        Mbap { stream, unit, timeout, transaction: 0, buffer: Vec::new(), unit_mismatch: None }
    }

    async fn converse(&mut self, request: &[u8]) -> Result<Vec<u8>, ReadError> {
        self.transaction = self.transaction.wrapping_add(1);
        self.stream.write_all(&wrap(self.transaction, self.unit, request)).await.map_err(ReadError::Io)?;
        let mut chunk = [0u8; 512];
        loop {
            while let Some(frame) = take_frame(&mut self.buffer).map_err(ReadError::Invalid)? {
                if frame.transaction == self.transaction {
                    if frame.unit != self.unit {
                        self.unit_mismatch = Some(frame.unit);
                    }
                    return Ok(frame.pdu);
                }
            }
            let n = self.stream.read(&mut chunk).await.map_err(ReadError::Io)?;
            if n == 0 {
                return Err(ReadError::Io(io::ErrorKind::UnexpectedEof.into()));
            }
            self.buffer.extend_from_slice(&chunk[..n]);
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> Line for Mbap<S> {
    type PlaceAmongPolls = ();
    type Turn = ();

    fn place_among_polls(&self) -> Awaited<()> {
        Box::pin(std::future::ready(()))
    }

    async fn turn(&mut self, _: Option<()>) {}

    async fn exchange(&mut self, (): (), request: &[u8], _: usize) -> Result<Vec<u8>, ReadError> {
        tokio::time::timeout(self.timeout, self.converse(request)).await.unwrap_or(Err(ReadError::Timeout))
    }

    fn take_unit_mismatch(&mut self) -> Option<u8> {
        self.unit_mismatch.take()
    }
}

#[derive(Debug)]
pub enum WriteError {
    TooLate,
    Unanswered(ReadError),
}

pub struct Client<L> {
    line: L,
    retries: u32,
}

impl<L: Line> Client<L> {
    pub fn new(line: L, retries: u32) -> Client<L> {
        Client { line, retries }
    }

    pub fn retries(&self) -> u32 {
        self.retries
    }

    pub fn take_unit_mismatch(&mut self) -> Option<u8> {
        self.line.take_unit_mismatch()
    }

    pub fn place_among_polls(&self) -> Awaited<L::PlaceAmongPolls> {
        self.line.place_among_polls()
    }

    pub async fn turn(&mut self, place: Option<L::PlaceAmongPolls>) -> L::Turn {
        self.line.turn(place).await
    }

    pub async fn read_once(&mut self, turn: L::Turn, table: Table, start: u16, count: u16) -> Result<Reply, ReadError> {
        let answer = self.line.exchange(turn, &read_request(table, start, count), read_answer_len(table, count)).await?;
        parse_reply(&answer, table, count).map_err(ReadError::Invalid)
    }

    pub async fn read(&mut self, table: Table, start: u16, count: u16) -> Result<Reply, ReadError> {
        let mut attempt = 0;
        loop {
            let turn = self.turn(None).await;
            match self.read_once(turn, table, start, count).await {
                Err(e) if e.may_be_asked_again() && attempt < self.retries => attempt += 1,
                result => return result,
            }
        }
    }

    pub async fn write(&mut self, address: u16, data: &WriteData, until: Instant) -> Result<Option<u8>, WriteError> {
        let turn = timeout_at(until, self.turn(None)).await.map_err(|_| WriteError::TooLate)?;
        if Instant::now() >= until {
            return Err(WriteError::TooLate);
        }
        let answer = self.line.exchange(turn, &data.request(address), WRITE_ANSWER_LEN).await.map_err(WriteError::Unanswered)?;
        parse_write_reply(&answer, address, data).map_err(|m| WriteError::Unanswered(ReadError::Invalid(m)))
    }
}
