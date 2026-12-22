use std::fmt;
use std::io::ErrorKind;

use bytes::BytesMut;
use rumqttc::mqttbytes::v4::Packet;
use rumqttc::mqttbytes::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const LARGEST_PACKET: usize = 1024 * 1024;
const READ_AT_ONCE: usize = 16 * 1024;

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}

#[derive(Debug, PartialEq, Eq)]
pub enum Lost {
    Closed,
    Broken(String),
}

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lost::Closed => f.write_str("the broker closed the connection"),
            Lost::Broken(why) => f.write_str(why),
        }
    }
}

impl From<std::io::Error> for Lost {
    fn from(e: std::io::Error) -> Lost {
        match e.kind() {
            ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => Lost::Closed,
            _ => Lost::Broken(e.to_string()),
        }
    }
}

pub struct Wire {
    stream: Box<dyn Stream>,
    inbound: BytesMut,
}

impl Wire {
    #[must_use]
    pub fn over(stream: Box<dyn Stream>) -> Wire {
        Wire { stream, inbound: BytesMut::new() }
    }

    pub async fn send(&mut self, packets: &[Packet]) -> Result<(), Lost> {
        let mut outbound = BytesMut::new();
        for packet in packets {
            packet.write(&mut outbound, LARGEST_PACKET).map_err(|e| Lost::Broken(e.to_string()))?;
        }
        self.stream.write_all(&outbound).await?;
        Ok(self.stream.flush().await?)
    }

    pub async fn receive(&mut self) -> Result<Vec<Packet>, Lost> {
        let mut packets = Vec::new();
        while packets.is_empty() {
            self.inbound.reserve(READ_AT_ONCE);
            if self.stream.read_buf(&mut self.inbound).await? == 0 {
                return Err(Lost::Closed);
            }
            loop {
                match Packet::read(&mut self.inbound, LARGEST_PACKET) {
                    Ok(packet) => packets.push(packet),
                    Err(Error::InsufficientBytes(_)) => break,
                    Err(e) => return Err(Lost::Broken(e.to_string())),
                }
            }
        }
        Ok(packets)
    }
}
