use std::io;
use std::time::Duration;

use iron_domain::source::Table;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::frame::{parse_reply, read_request, take_frame, Frame, Reply};
use super::write::{parse_write_reply, write_request, WriteData};

#[derive(Debug)]
pub enum ReadError {
    Timeout,
    Io(io::Error),
    Invalid(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Timeout => write!(f, "no answer within the timeout"),
            ReadError::Io(e) => write!(f, "connection error: {e}"),
            ReadError::Invalid(m) => write!(f, "invalid response: {m}"),
        }
    }
}

impl std::error::Error for ReadError {}

pub struct Client<S> {
    stream: S,
    unit: u8,
    timeout: Duration,
    retries: u32,
    transaction: u16,
    buffer: Vec<u8>,
    unit_mismatch: Option<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    pub fn new(stream: S, unit: u8, timeout: Duration, retries: u32) -> Client<S> {
        Client { stream, unit, timeout, retries, transaction: 0, buffer: Vec::new(), unit_mismatch: None }
    }

    pub fn take_unit_mismatch(&mut self) -> Option<u8> {
        self.unit_mismatch.take()
    }

    pub async fn read(&mut self, table: Table, start: u16, count: u16) -> Result<Reply, ReadError> {
        let mut attempt = 0;
        loop {
            match tokio::time::timeout(self.timeout, self.attempt(table, start, count)).await {
                Ok(result) => return result,
                Err(_) if attempt < self.retries => attempt += 1,
                Err(_) => return Err(ReadError::Timeout),
            }
        }
    }

    pub async fn write(&mut self, address: u16, data: &WriteData) -> Result<Option<u8>, ReadError> {
        match tokio::time::timeout(self.timeout, self.write_once(address, data)).await {
            Ok(result) => result,
            Err(_) => Err(ReadError::Timeout),
        }
    }

    async fn write_once(&mut self, address: u16, data: &WriteData) -> Result<Option<u8>, ReadError> {
        self.transaction = self.transaction.wrapping_add(1);
        let transaction = self.transaction;
        self.stream.write_all(&write_request(transaction, self.unit, address, data)).await.map_err(ReadError::Io)?;
        let frame = self.answer(transaction).await?;
        parse_write_reply(&frame, address, data).map_err(ReadError::Invalid)
    }

    async fn attempt(&mut self, table: Table, start: u16, count: u16) -> Result<Reply, ReadError> {
        self.transaction = self.transaction.wrapping_add(1);
        let transaction = self.transaction;
        self.stream.write_all(&read_request(transaction, self.unit, table, start, count)).await.map_err(ReadError::Io)?;
        let frame = self.answer(transaction).await?;
        parse_reply(&frame, table, count).map_err(ReadError::Invalid)
    }

    async fn answer(&mut self, transaction: u16) -> Result<Frame, ReadError> {
        let mut chunk = [0u8; 512];
        loop {
            while let Some(frame) = take_frame(&mut self.buffer).map_err(ReadError::Invalid)? {
                if frame.transaction == transaction {
                    if frame.unit != self.unit {
                        self.unit_mismatch = Some(frame.unit);
                    }
                    return Ok(frame);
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
