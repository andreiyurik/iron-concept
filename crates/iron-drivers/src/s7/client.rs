use std::future::Future;
use std::io::{self, ErrorKind};
use std::time::Duration;

use iron_config::protocol::s7::Item;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

use super::frame::{
    connect_request, parse_message, read_request, setup_request, take_transport, write_request, Items, Message, Range, Reply, Transport,
    PDU_REQUESTED,
};

pub struct Client<S> {
    stream: S,
    timeout: Duration,
    retries: u32,
    reference: u16,
    buffer: Vec<u8>,
    fragments: Vec<u8>,
    pdu: u16,
}

#[derive(Debug)]
pub enum Rejected {
    Place(io::Error),
    Session(io::Error),
}

fn invalid(message: String) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

async fn within<T>(limit: Duration, work: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(limit, work).await.unwrap_or_else(|_| Err(io::Error::new(ErrorKind::TimedOut, "no answer within the timeout")))
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    pub async fn open(stream: S, (rack, slot): (u8, u8), limit: Duration, retries: u32) -> Result<Client<S>, Rejected> {
        let mut client =
            Client { stream, timeout: limit, retries, reference: 0, buffer: Vec::new(), fragments: Vec::new(), pdu: PDU_REQUESTED };
        within(limit, client.attach(rack, slot)).await.map_err(Rejected::Place)?;
        client.pdu = within(limit, client.negotiate()).await.map_err(Rejected::Session)?;
        Ok(client)
    }

    pub fn pdu(&self) -> u16 {
        self.pdu
    }

    async fn attach(&mut self, rack: u8, slot: u8) -> io::Result<()> {
        self.stream.write_all(&connect_request(rack, slot)).await?;
        match self.transport().await? {
            Transport::Accepted => Ok(()),
            Transport::Refused => Err(io::Error::new(ErrorKind::ConnectionRefused, "the device refused the connection request")),
            Transport::Data { .. } => Err(invalid("data before the connection was confirmed".to_string())),
        }
    }

    async fn negotiate(&mut self) -> io::Result<u16> {
        self.exchange(setup_request).await?.pdu_len().map_err(invalid)
    }

    pub async fn read(&mut self, ranges: &[Range]) -> io::Result<Reply<Items>> {
        let mut attempt = 0;
        let message = loop {
            match within(self.timeout, self.exchange(|reference| read_request(reference, ranges))).await {
                Err(e) if e.kind() == ErrorKind::TimedOut && attempt < self.retries => attempt += 1,
                answered => break answered?,
            }
        };
        message.read(ranges).map_err(invalid)
    }

    pub async fn write(&mut self, item: &Item, bytes: &[u8]) -> io::Result<Reply<Result<(), u8>>> {
        let answer = within(self.timeout, self.exchange(|reference| write_request(reference, item, bytes))).await?;
        answer.written().map_err(invalid)
    }

    async fn exchange(&mut self, request: impl Fn(u16) -> Vec<u8>) -> io::Result<Message> {
        self.reference = self.reference.wrapping_add(1);
        let reference = self.reference;
        self.stream.write_all(&request(reference)).await?;
        loop {
            let message = self.message().await?;
            if message.reference == reference {
                return Ok(message);
            }
        }
    }

    async fn message(&mut self) -> io::Result<Message> {
        loop {
            let Transport::Data { last, bytes } = self.transport().await? else {
                return Err(io::Error::new(ErrorKind::ConnectionAborted, "the device ended the connection"));
            };
            self.fragments.extend(bytes);
            if self.fragments.len() > usize::from(PDU_REQUESTED) {
                return Err(invalid("an answer longer than the negotiated PDU".to_string()));
            }
            if last {
                return parse_message(&std::mem::take(&mut self.fragments)).map_err(invalid);
            }
        }
    }

    async fn transport(&mut self) -> io::Result<Transport> {
        let mut chunk = [0u8; 1024];
        loop {
            if let Some(transport) = take_transport(&mut self.buffer).map_err(invalid)? {
                return Ok(transport);
            }
            let n = self.stream.read(&mut chunk).await?;
            if n == 0 {
                return Err(io::Error::new(ErrorKind::UnexpectedEof, "the device closed the connection"));
            }
            self.buffer.extend_from_slice(&chunk[..n]);
        }
    }
}
