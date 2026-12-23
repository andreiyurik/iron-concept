use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Context, Poll};

use iron_domain::link::{Parity, SerialLine};
use iron_domain::report::quoted;
use serial2_tokio::{CharSize, FlowControl, KeepSettings, SerialPort, Settings, StopBits};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::bus::Bus;
use super::rtu::Pace;
use crate::tcp::{Connector, Tcp};

const HANDED_OVER_LATER: io::ErrorKind = io::ErrorKind::Interrupted;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Port {
    Serial(SerialLine),
    Gateway(Tcp),
}

pub enum PortStream {
    Serial { port: SerialPort, _held: Held },
    Gateway(TcpStream),
}

impl AsyncRead for PortStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PortStream::Serial { port, .. } => Pin::new(port).poll_read(cx, buf),
            PortStream::Gateway(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for PortStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            PortStream::Serial { port, .. } => Pin::new(port).poll_write(cx, buf),
            PortStream::Gateway(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PortStream::Serial { port, .. } => Pin::new(port).poll_flush(cx),
            PortStream::Gateway(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PortStream::Serial { port, .. } => Pin::new(port).poll_shutdown(cx),
            PortStream::Gateway(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

impl Connector for Port {
    type Stream = PortStream;

    async fn connect(&self) -> io::Result<PortStream> {
        match self {
            Port::Serial(line) => open_serial(line),
            Port::Gateway(tcp) => tcp.connect().await.map(PortStream::Gateway),
        }
    }
}

static HELD_BY_THIS_PROCESS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub struct Held {
    file: File,
    path: String,
}

impl Held {
    fn take(file: File, path: &str) -> io::Result<Held> {
        let mut held = HELD_BY_THIS_PROCESS.lock().unwrap_or_else(PoisonError::into_inner);
        match file.try_lock().map_err(io::Error::from) {
            Ok(()) => {
                held.push(path.to_string());
                Ok(Held { file, path: path.to_string() })
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && held.iter().any(|ours| ours == path) => Err(HANDED_OVER_LATER.into()),
            Err(e) => Err(e),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut held = HELD_BY_THIS_PROCESS.lock().unwrap_or_else(PoisonError::into_inner);
        let _closing_unlocks_too = self.file.unlock();
        held.retain(|path| *path != self.path);
    }
}

fn open_serial(line: &SerialLine) -> io::Result<PortStream> {
    let untouched = serial2::SerialPort::open(&line.path, KeepSettings)?;
    let held = Held::take(File::from(untouched.as_fd().try_clone_to_owned()?), &line.path)?;
    let port = SerialPort::open(&line.path, |mut settings: Settings| {
        settings.set_raw();
        settings.set_baud_rate(line.baud)?;
        settings.set_char_size(CharSize::Bits8);
        settings.set_parity(match line.parity {
            Parity::None => serial2_tokio::Parity::None,
            Parity::Even => serial2_tokio::Parity::Even,
            Parity::Odd => serial2_tokio::Parity::Odd,
        });
        settings.set_stop_bits(if line.stop_bits == 2 { StopBits::Two } else { StopBits::One });
        settings.set_flow_control(FlowControl::None);
        Ok(settings)
    })?;
    Ok(PortStream::Serial { port, _held: held })
}

#[must_use]
pub fn hint(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::PermissionDenied => {
            "The user IRON runs as may not open the port. Run `sudo usermod -aG dialout <user>` and log in again; the Debian package has done it for its `iron` user. Where `ls -l` shows another group on the port, use that group."
        }
        io::ErrorKind::NotFound => {
            "There is no such port. Check that the adapter is plugged in; `ls /dev/serial/by-id/` lists the adapters present."
        }
        io::ErrorKind::WouldBlock | io::ErrorKind::ResourceBusy => {
            "Another program holds the port. Stop it: a running `iron server`, another probe, or a terminal program."
        }
        _ => "The port refused to open or to take baud, parity, and stop_bits. Check that the path is a serial port and that the adapter supports these settings.",
    }
}

#[must_use]
pub fn explain(port: &Port, error: &io::Error) -> Option<String> {
    let Port::Serial(line) = port else { return None };
    if error.kind() == HANDED_OVER_LATER {
        return None;
    }
    Some(format!("port={} error={} hint={}", quoted(&line.path), quoted(&error.to_string()), quoted(hint(error.kind()))))
}

static IN_USE: Mutex<Vec<Weak<Bus<Port>>>> = Mutex::new(Vec::new());

#[must_use]
pub fn shared_bus(port: Port) -> Arc<Bus<Port>> {
    let mut in_use = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
    in_use.retain(|bus| bus.strong_count() > 0);
    if let Some(bus) = in_use.iter().filter_map(Weak::upgrade).find(|bus| *bus.connector() == port) {
        return bus;
    }
    let pace = match &port {
        Port::Serial(line) => Pace::of_baud(line.baud),
        Port::Gateway(_) => Pace::set_by_the_gateway(),
    };
    let bus = Bus::new(port, pace, explain);
    in_use.push(Arc::downgrade(&bus));
    bus
}
