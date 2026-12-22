use std::collections::HashMap;
use std::io;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::{sleep_until, timeout, Instant};

use super::client::{Awaited, Line, Medium, OpenError, ReadError};
use super::rtu::{find_answer, is_whole_frame, wrap, Pace, MAX_FRAME_LEN};
use crate::tcp::Connector;

pub const SILENT_PORT_REOPENED_AFTER: Duration = Duration::from_secs(10);
const KEPT_OF_A_NOISY_LINE: usize = 2 * MAX_FRAME_LEN;

struct Open<S> {
    stream: S,
    last_answer: Instant,
}

type Slot<S> = Option<Open<S>>;

pub struct Bus<C: Connector> {
    connector: C,
    pace: Pace,
    explain: fn(&C, &io::Error) -> Option<String>,
    polls: Arc<Mutex<()>>,
    port: Arc<Mutex<Slot<C::Stream>>>,
    owed: std::sync::Mutex<HashMap<u8, Instant>>,
}

impl<C: Connector> Bus<C> {
    #[must_use]
    pub fn new(connector: C, pace: Pace, explain: fn(&C, &io::Error) -> Option<String>) -> Arc<Bus<C>> {
        let port = Arc::new(Mutex::new(None));
        Arc::new(Bus { connector, pace, explain, polls: Arc::default(), port, owed: std::sync::Mutex::default() })
    }

    #[must_use]
    pub fn connector(&self) -> &C {
        &self.connector
    }

    fn owed(&self) -> std::sync::MutexGuard<'_, HashMap<u8, Instant>> {
        self.owed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn may_still_answer_until(&self, unit: u8) -> Option<Instant> {
        self.owed().get(&unit).copied().filter(|until| *until > Instant::now())
    }

    async fn last_answer_is_overdue(&self, unit: u8) {
        if let Some(until) = self.may_still_answer_until(unit) {
            sleep_until(until).await;
        }
    }

    async fn dial(&self, limit: Duration) -> io::Result<Open<C::Stream>> {
        let mut stream = timeout(limit, self.connector.connect()).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        discard_for(&mut stream, limit).await?;
        Ok(Open { stream, last_answer: Instant::now() })
    }

    async fn turn(&self, unit: u8, limit: Duration, place: Option<OwnedMutexGuard<()>>) -> Turn<C::Stream> {
        loop {
            self.last_answer_is_overdue(unit).await;
            let mut port = Arc::clone(&self.port).lock_owned().await;
            if self.may_still_answer_until(unit).is_some() {
                continue;
            }
            if let Some(open) = port.as_mut() {
                if wait_for_silence(&mut open.stream, self.pace.silence, limit).await.is_err() {
                    *port = None;
                }
            }
            if port.is_none() {
                *port = self.dial(limit).await.ok();
            }
            return Turn { port, _place: place };
        }
    }
}

async fn read_some<S: AsyncReadExt + Unpin>(stream: &mut S, chunk: &mut [u8]) -> io::Result<usize> {
    match stream.read(chunk).await? {
        0 => Err(io::ErrorKind::UnexpectedEof.into()),
        n => Ok(n),
    }
}

async fn discard_for<S: AsyncReadExt + Unpin>(stream: &mut S, period: Duration) -> io::Result<()> {
    let discard = async {
        let mut chunk = [0u8; MAX_FRAME_LEN];
        loop {
            read_some(stream, &mut chunk).await?;
        }
    };
    timeout(period, discard).await.unwrap_or(Ok(()))
}

async fn wait_for_silence<S: AsyncReadExt + Unpin>(stream: &mut S, silence: Duration, at_most: Duration) -> io::Result<()> {
    let listen = async {
        let mut chunk = [0u8; MAX_FRAME_LEN];
        while let Ok(read) = timeout(silence, read_some(stream, &mut chunk)).await {
            read?;
        }
        Ok(())
    };
    timeout(at_most.max(silence * 2), listen).await.unwrap_or(Ok(()))
}

pub struct Turn<S> {
    port: OwnedMutexGuard<Slot<S>>,
    _place: Option<OwnedMutexGuard<()>>,
}

pub struct OnBus<C: Connector>(pub Arc<Bus<C>>);

impl<C: Connector> Clone for OnBus<C> {
    fn clone(&self) -> Self {
        OnBus(Arc::clone(&self.0))
    }
}

impl<C: Connector> Medium for OnBus<C> {
    type Line = Unit<C>;

    async fn open(&self, unit: u8, timeout: Duration) -> Result<Unit<C>, OpenError> {
        let bus = &self.0;
        let mut port = bus.port.lock().await;
        if port.is_none() {
            *port = Some(bus.dial(timeout).await.map_err(|e| OpenError((bus.explain)(&bus.connector, &e)))?);
        }
        Ok(Unit { bus: Arc::clone(bus), unit, timeout })
    }
}

pub struct Unit<C: Connector> {
    bus: Arc<Bus<C>>,
    unit: u8,
    timeout: Duration,
}

impl<C: Connector> Line for Unit<C> {
    type PlaceAmongPolls = OwnedMutexGuard<()>;
    type Turn = Turn<C::Stream>;

    fn place_among_polls(&self) -> Awaited<OwnedMutexGuard<()>> {
        let (bus, unit) = (Arc::clone(&self.bus), self.unit);
        Box::pin(async move {
            bus.last_answer_is_overdue(unit).await;
            Arc::clone(&bus.polls).lock_owned().await
        })
    }

    async fn turn(&mut self, place: Option<OwnedMutexGuard<()>>) -> Turn<C::Stream> {
        self.bus.turn(self.unit, self.timeout, place).await
    }

    async fn exchange(&mut self, mut turn: Turn<C::Stream>, request: &[u8], answer_len: usize) -> Result<Vec<u8>, ReadError> {
        let Some(open) = turn.port.as_mut() else { return Err(ReadError::Io(io::ErrorKind::NotConnected.into())) };
        let frame = wrap(self.unit, request);
        let allowed = self.timeout + self.bus.pace.on_the_wire(&frame, answer_len);
        self.bus.owed().insert(self.unit, Instant::now() + allowed + self.timeout);
        let mut received = Vec::new();
        let answer = timeout(allowed, converse(&mut open.stream, &frame, answer_len, &mut received)).await;
        match answer {
            Ok(Ok(answer)) => {
                open.last_answer = Instant::now();
                self.bus.owed().remove(&self.unit);
                Ok(answer)
            }
            Ok(Err(e)) => {
                *turn.port = None;
                Err(ReadError::Io(e))
            }
            Err(_) => {
                if open.last_answer.elapsed() >= SILENT_PORT_REOPENED_AFTER {
                    *turn.port = None;
                }
                Err(if received.is_empty() || is_whole_frame(&received) { ReadError::Timeout } else { ReadError::Unreadable })
            }
        }
    }
}

async fn converse<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    stream: &mut S,
    frame: &[u8],
    answer_len: usize,
    received: &mut Vec<u8>,
) -> io::Result<Vec<u8>> {
    stream.write_all(frame).await?;
    let (unit, function) = (frame[0], frame[1]);
    let mut chunk = [0u8; MAX_FRAME_LEN];
    loop {
        let n = read_some(stream, &mut chunk).await?;
        received.extend_from_slice(&chunk[..n]);
        if let Some(answer) = find_answer(received, unit, function, answer_len) {
            return Ok(answer);
        }
        let surplus = received.len().saturating_sub(KEPT_OF_A_NOISY_LINE);
        received.drain(..surplus);
    }
}
