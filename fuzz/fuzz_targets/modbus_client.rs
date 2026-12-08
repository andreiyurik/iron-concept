#![no_main]

use std::io;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::time::Duration;

use iron_domain::source::Table;
use iron_drivers::modbus::client::Client;
use iron_drivers::modbus::frame::Reply;
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::runtime::{Builder, Runtime};

const TABLES: [Table; 4] = [Table::Coil, Table::Discrete, Table::Holding, Table::Input];

struct Device<'a> {
    replies: &'a [u8],
    chunk: usize,
}

impl AsyncRead for Device<'_> {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let device = self.get_mut();
        let n = device.chunk.min(device.replies.len()).min(buf.remaining());
        buf.put_slice(&device.replies[..n]);
        device.replies = &device.replies[n..];
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Device<'_> {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Builder::new_current_thread().enable_time().build().expect("a current-thread runtime"))
}

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let unit = input.byte();
    let chunk = usize::from(input.byte()).max(1);
    let reads: Vec<(Table, u16, u16)> = (0..2).map(|_| (TABLES[usize::from(input.byte() % 4)], input.u16(), input.u16())).collect();
    let device = Device { replies: input.rest(), chunk };
    let mut client = Client::new(device, unit, Duration::from_secs(1), 0);
    runtime().block_on(async {
        for (table, start, count) in reads {
            match client.read(table, start, count).await {
                Ok(Reply::Registers(words)) => {
                    assert!(matches!(table, Table::Holding | Table::Input));
                    assert_eq!(words.len(), usize::from(count));
                }
                Ok(Reply::Bits(bits)) => {
                    assert!(matches!(table, Table::Coil | Table::Discrete));
                    assert_eq!(bits.len(), usize::from(count));
                }
                Ok(Reply::Exception(_)) => {}
                Err(_) => break,
            }
            let _ = client.take_unit_mismatch();
        }
    });
});
