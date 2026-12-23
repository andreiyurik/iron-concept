use std::future::Future;
use std::io;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

pub trait Connector: Send + Sync + 'static {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    fn connect(&self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tcp {
    pub host: String,
    pub port: u16,
}

pub(crate) async fn connect(Tcp { host, port }: Tcp) -> io::Result<TcpStream> {
    let stream = TcpStream::connect((host, port)).await?;
    stream.set_nodelay(true)?;
    let unsent_dies_with_the_connection = stream.set_zero_linger();
    unsent_dies_with_the_connection?;
    Ok(stream)
}

impl Connector for Tcp {
    type Stream = TcpStream;

    fn connect(&self) -> impl Future<Output = io::Result<TcpStream>> + Send {
        connect(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn req_drv_081_a_connection_that_is_given_up_is_reset_so_nothing_unsent_leaves_later() {
        let device = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = device.local_addr().unwrap();
        let connection = Tcp { host: at.ip().to_string(), port: at.port() }.connect().await.unwrap();
        let (mut accepted, _) = device.accept().await.unwrap();
        drop(connection);
        let end = accepted.read(&mut [0; 8]).await;
        assert_eq!(end.map_err(|e| e.kind()), Err(io::ErrorKind::ConnectionReset), "a graceful close leaves the kernel resending");
    }
}
