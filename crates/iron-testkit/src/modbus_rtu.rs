use std::collections::HashMap;
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serial2::SerialPort;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::modbus::{answer, write, Request, Shared, WRITE_COIL, WRITE_REGISTER, WRITE_REGISTERS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Request { unit: u8 },
    Answer { unit: u8 },
}

#[derive(Debug, Default)]
pub struct Faults {
    pub noise_before_answer: Vec<u8>,
    pub fragment: Option<usize>,
    pub flip_a_bit: bool,
    pub cut_short: usize,
    pub echo_requests: bool,
    pub deaf: bool,
    pub babble: bool,
    pub lost_in_100: u64,
    pub late_in_100: u64,
    pub random: u64,
}

impl Faults {
    fn next_random(&mut self) -> u64 {
        self.random = self.random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.random >> 33
    }

    fn fate_of_an_answer(&mut self) -> Option<Duration> {
        let fate = self.next_random() % 100;
        if fate < self.lost_in_100 {
            None
        } else if fate < self.lost_in_100 + self.late_in_100 {
            Some(Duration::from_millis(2000 + self.next_random() % 14_000))
        } else {
            Some(Duration::ZERO)
        }
    }
}

#[derive(Default)]
pub struct RtuLine {
    pub units: Vec<Shared>,
    pub faults: Mutex<Faults>,
    pub heard: Mutex<Vec<(Instant, Heard)>>,
    pub opened: Mutex<Vec<Instant>>,
    pub unplugged: AtomicBool,
    busy_until: Mutex<HashMap<u8, Instant>>,
    cables: Mutex<Vec<JoinHandle<()>>>,
}

impl RtuLine {
    #[must_use]
    pub fn of(units: Vec<Shared>) -> Arc<RtuLine> {
        Arc::new(RtuLine { units, ..RtuLine::default() })
    }

    pub fn heard(&self) -> Vec<(Instant, Heard)> {
        self.heard.lock().unwrap().clone()
    }

    fn hears(&self, what: Heard) {
        self.heard.lock().unwrap().push((Instant::now(), what));
    }

    #[must_use]
    pub fn connect_in_memory(self: &Arc<Self>) -> DuplexStream {
        self.opened.lock().unwrap().push(Instant::now());
        let (client, server) = tokio::io::duplex(8192);
        self.cables.lock().unwrap().push(tokio::spawn(serve_rtu(server, Arc::clone(self))));
        client
    }

    pub fn unplug(&self) {
        self.unplugged.store(true, Ordering::SeqCst);
        self.cables.lock().unwrap().drain(..).for_each(|cable| cable.abort());
    }

    #[must_use]
    pub fn idle_at(&self, unit: u8) -> Instant {
        self.busy_until.lock().unwrap().get(&unit).copied().unwrap_or_else(Instant::now)
    }

    fn answers_at(&self, unit: u8, delay: Duration) -> Instant {
        let mut busy_until = self.busy_until.lock().unwrap();
        let soonest = busy_until.get(&unit).map_or(Instant::now(), |until| *until + Duration::from_millis(1));
        let at = (Instant::now() + delay).max(soonest);
        busy_until.insert(unit, at);
        at
    }
}

#[must_use]
pub fn checksum(frame: &[u8]) -> [u8; 2] {
    let mut register = 0xFFFF_u16;
    for bit in frame.iter().flat_map(|byte| (0..8).map(move |n| u16::from(byte >> n & 1))) {
        let carry = (register ^ bit) & 1;
        register = (register >> 1) ^ (carry * 0xA001);
    }
    register.to_le_bytes()
}

fn request_len(received: &[u8]) -> Option<usize> {
    match received.get(1)? {
        &WRITE_REGISTERS => received.get(6).map(|bytes| 9 + usize::from(*bytes)),
        _ => Some(8),
    }
}

pub async fn serve_rtu<S: AsyncRead + AsyncWrite + Send + 'static>(stream: S, line: Arc<RtuLine>) {
    let (mut requests, answers) = tokio::io::split(stream);
    let answers = Arc::new(tokio::sync::Mutex::new(answers));
    if line.faults.lock().unwrap().babble {
        let answers = Arc::clone(&answers);
        tokio::spawn(async move {
            while answers.lock().await.write_all(&[0x55]).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
    }
    let mut received = Vec::new();
    let mut chunk = [0u8; 256];
    while let Ok(n @ 1..) = requests.read(&mut chunk).await {
        received.extend_from_slice(&chunk[..n]);
        while let Some(len) = request_len(&received).filter(|len| received.len() >= *len) {
            let frame: Vec<u8> = received.drain(..len).collect();
            let (body, sent) = frame.split_at(len - 2);
            assert_eq!(sent, checksum(body), "a request with a wrong CRC: {frame:02x?}");
            line.hears(Heard::Request { unit: body[0] });
            let mut faults = line.faults.lock().unwrap();
            if faults.deaf {
                continue;
            }
            let echo = if faults.echo_requests { frame.clone() } else { Vec::new() };
            let fate = faults.fate_of_an_answer();
            drop(faults);
            let reply = line.units.iter().find(|d| d.lock().unwrap().unit == body[0]).and_then(|d| respond(d, &body[1..]));
            let reply = reply.zip(fate).map(|((delay, pdu), late)| (line.answers_at(body[0], delay + late), pdu));
            let (line, answers) = (Arc::clone(&line), Arc::clone(&answers));
            tokio::spawn(async move {
                let _ = answers.lock().await.write_all(&echo).await;
                if let Some((at, pdu)) = reply {
                    tokio::time::sleep_until(at).await;
                    let _ = send(&line, &answers, frame[0], &pdu).await;
                }
            });
        }
    }
}

fn respond(device: &Shared, pdu: &[u8]) -> Option<(Duration, Vec<u8>)> {
    let mut d = device.lock().unwrap();
    let (function, start, count) = (pdu[0], u16::from_be_bytes([pdu[1], pdu[2]]), u16::from_be_bytes([pdu[3], pdu[4]]));
    d.requests.push(Request { function, start, count, at: Instant::now() });
    if d.hang {
        return None;
    }
    let reply = match function {
        WRITE_COIL | WRITE_REGISTER | WRITE_REGISTERS => write(&mut d, pdu),
        _ => answer(&d, function, start, count),
    };
    Some((d.delay, reply))
}

async fn send<W: AsyncWrite + Unpin>(line: &RtuLine, answers: &tokio::sync::Mutex<W>, unit: u8, pdu: &[u8]) -> io::Result<()> {
    let mut frame = vec![unit];
    frame.extend(pdu);
    frame.extend(checksum(&frame));
    let fragment = {
        let faults = line.faults.lock().unwrap();
        if faults.flip_a_bit {
            frame[3] ^= 1;
        }
        frame.truncate(frame.len() - faults.cut_short);
        frame.splice(..0, faults.noise_before_answer.iter().copied());
        faults.fragment.unwrap_or(frame.len())
    };
    let mut answers = answers.lock().await;
    for (i, piece) in frame.chunks(fragment).enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        answers.write_all(piece).await?;
    }
    line.hears(Heard::Answer { unit });
    Ok(())
}

pub struct Pty {
    pub path: PathBuf,
    cable: JoinHandle<()>,
    _kept_open: SerialPort,
}

impl Pty {
    #[must_use]
    pub fn wired_to(far_end: DuplexStream) -> Pty {
        let (mut outside, inside) = SerialPort::pair().unwrap();
        outside.set_read_timeout(Duration::from_millis(20)).unwrap();
        let path = std::fs::read_link(format!("/proc/self/fd/{}", inside.as_raw_fd())).unwrap();
        assert!(path.starts_with("/dev/pts/"), "{} is not a pseudo-terminal", path.display());
        let cable = tokio::spawn(carry(Arc::new(outside), far_end));
        Pty { path, cable, _kept_open: inside }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.cable.abort();
    }
}

fn read_until_unplugged(port: &SerialPort, read: &mpsc::Sender<Vec<u8>>) {
    let mut chunk = [0u8; 256];
    while !read.is_closed() {
        match port.read(&mut chunk) {
            Ok(n @ 1..) if read.blocking_send(chunk[..n].to_vec()).is_ok() => {}
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
            _ => return,
        }
    }
}

async fn carry(port: Arc<SerialPort>, far_end: DuplexStream) {
    let (mut from_far, mut to_far) = tokio::io::split(far_end);
    let (read, mut arrived) = mpsc::channel::<Vec<u8>>(16);
    let (send, mut leaving) = mpsc::channel::<Vec<u8>>(16);
    let reader = Arc::clone(&port);
    std::thread::spawn(move || read_until_unplugged(&reader, &read));
    std::thread::spawn(move || {
        while let Some(bytes) = leaving.blocking_recv() {
            if port.write_all(&bytes).is_err() {
                return;
            }
        }
    });
    let outward = async {
        while let Some(bytes) = arrived.recv().await {
            if to_far.write_all(&bytes).await.is_err() {
                return;
            }
        }
    };
    let inward = async {
        let mut chunk = [0u8; 256];
        while let Ok(n @ 1..) = from_far.read(&mut chunk).await {
            if send.send(chunk[..n].to_vec()).await.is_err() {
                return;
            }
        }
    };
    tokio::join!(outward, inward);
}
