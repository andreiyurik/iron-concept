use std::collections::HashMap;
use std::io;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::{sleep_until, timeout, timeout_at, Instant};

use super::client::{Awaited, Late, Line, Medium, OpenError, ReadError};
use super::ledger::{Ledger, Request};
use super::rtu::{find_answer, is_whole_frame, wrap, Pace, MAX_FRAME_LEN};
use crate::tcp::Connector;

pub const SILENT_PORT_REOPENED_AFTER: Duration = Duration::from_secs(10);
const KEPT_OF_A_NOISY_LINE: usize = 2 * MAX_FRAME_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Echo {
    Unknown,
    Absent,
    Present,
}

struct Open<S> {
    stream: S,
    at: Instant,
    last_answer: Instant,
    echo: Echo,
    received: Vec<u8>,
}

impl<S: AsyncReadExt + Unpin> Open<S> {
    async fn receive(&mut self) -> io::Result<()> {
        let mut chunk = [0u8; MAX_FRAME_LEN];
        let n = self.stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let surplus = (self.received.len() + n).saturating_sub(KEPT_OF_A_NOISY_LINE).min(self.received.len());
        self.received.drain(..surplus);
        self.received.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn drop_the_echo_of(&mut self, frame: &[u8]) -> bool {
        let Some(at) = self.received.windows(frame.len()).position(|w| w == frame) else { return false };
        self.received.drain(..at + frame.len());
        true
    }
}

type Slot<S> = Option<Open<S>>;
type Ledgers = HashMap<u8, Ledger>;

struct Heard {
    unit: u8,
    answer: Vec<u8>,
    noise_before: usize,
    is_the_latest: bool,
}

fn next_answer<S>(open: &mut Open<S>, ledgers: &mut Ledgers, being_asked: Option<u8>) -> Option<Heard> {
    let (noise_before, unit, answer) = ledgers
        .iter()
        .flat_map(|(unit, ledger)| ledger.answers_expected().map(move |request| (*unit, request)))
        .filter_map(|(unit, request)| find_answer(&open.received, unit, request).map(|(at, answer)| (at, unit, answer)))
        .min_by_key(|(at, ..)| *at)?;
    let frame_len = wrap(unit, &answer).len();
    open.received.drain(..noise_before + frame_len);
    let is_the_latest = ledgers.get_mut(&unit)?.hears(&answer, open.echo != Echo::Absent, being_asked == Some(unit));
    Some(Heard { unit, answer, noise_before, is_the_latest })
}

pub struct Bus<C: Connector> {
    connector: C,
    pace: Pace,
    explain: fn(&C, &io::Error) -> Option<String>,
    polls: Arc<Mutex<()>>,
    port: Arc<Mutex<Slot<C::Stream>>>,
    ledgers: std::sync::Mutex<Ledgers>,
}

impl<C: Connector> Bus<C> {
    #[must_use]
    pub fn new(connector: C, pace: Pace, explain: fn(&C, &io::Error) -> Option<String>) -> Arc<Bus<C>> {
        let port = Arc::new(Mutex::new(None));
        Arc::new(Bus { connector, pace, explain, polls: Arc::default(), port, ledgers: std::sync::Mutex::default() })
    }

    #[must_use]
    pub fn connector(&self) -> &C {
        &self.connector
    }

    fn ledgers(&self) -> std::sync::MutexGuard<'_, Ledgers> {
        self.ledgers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn quiet_until(&self, unit: u8) -> Option<Instant> {
        self.ledgers().get(&unit).and_then(Ledger::quiet_until)
    }

    async fn last_answer_is_overdue(&self, unit: u8) {
        if let Some(until) = self.quiet_until(unit) {
            sleep_until(until).await;
        }
    }

    async fn dial(&self, limit: Duration) -> io::Result<Open<C::Stream>> {
        let stream = timeout(limit, self.connector.connect()).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        let now = Instant::now();
        let mut open = Open { stream, at: now, last_answer: now, echo: Echo::Unknown, received: Vec::new() };
        let discard = async {
            loop {
                open.receive().await?;
            }
        };
        timeout(limit, discard).await.unwrap_or(Ok::<(), io::Error>(()))?;
        open.at = Instant::now();
        open.received.clear();
        Ok(open)
    }

    async fn silence(&self, open: &mut Open<C::Stream>, at_most: Duration) -> Result<(), ReadError> {
        let give_up = Instant::now() + at_most.max(self.pace.silence * 2);
        while let Ok(received) = timeout(self.pace.silence, open.receive()).await {
            received.map_err(ReadError::Io)?;
            while next_answer(open, &mut self.ledgers(), None).is_some() {}
            if Instant::now() >= give_up {
                return Err(ReadError::NeverSilent);
            }
        }
        Ok(())
    }

    async fn turn(&self, unit: u8, limit: Duration, place: Option<OwnedMutexGuard<()>>) -> Turn<C::Stream> {
        loop {
            self.last_answer_is_overdue(unit).await;
            let mut port = Arc::clone(&self.port).lock_owned().await;
            if self.quiet_until(unit).is_some() {
                continue;
            }
            let mut ready = Ok(());
            if let Some(open) = port.as_mut() {
                ready = self.silence(open, limit).await;
            }
            if matches!(ready, Err(ReadError::Io(_))) {
                *port = None;
            }
            if port.is_none() {
                ready = match self.dial(limit).await {
                    Ok(open) => {
                        *port = Some(open);
                        Ok(())
                    }
                    Err(e) => Err(ReadError::Io(e)),
                };
            }
            return Turn { port, ready, _place: place };
        }
    }
}

pub struct Turn<S> {
    port: OwnedMutexGuard<Slot<S>>,
    ready: Result<(), ReadError>,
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

    async fn exchange(&mut self, turn: Turn<C::Stream>, request: &[u8], answer_len: usize) -> Result<Vec<u8>, ReadError> {
        let Turn { mut port, ready, _place } = turn;
        ready.map_err(not_asked)?;
        let Some(open) = port.as_mut() else { return Err(not_asked(ReadError::Io(io::ErrorKind::NotConnected.into()))) };
        let wanted = Request { pdu: request.to_vec(), answer_len };
        let asked = if self.may_ask(&wanted, open) { Some(wanted.clone()) } else { self.question_that_tells(&wanted) };
        let Some(asked) = asked else { return Err(not_asked(ReadError::OutOfStep)) };
        let frame = wrap(self.unit, &asked.pdu);
        let allowed = self.timeout + self.bus.pace.on_the_wire(&frame, asked.answer_len);
        let until = Instant::now() + allowed;
        self.bus.ledgers().entry(self.unit).or_default().asks(asked.clone(), allowed, self.timeout);
        open.received.clear();
        let answer = match timeout_at(until, self.converse(open, &frame, &asked, &wanted)).await {
            Ok(answer) => answer,
            Err(_) if open.received.is_empty() || is_whole_frame(&open.received) => Err(ReadError::Timeout),
            Err(_) => Err(ReadError::Unreadable),
        };
        let silent = answer.is_err() && open.last_answer.elapsed() >= SILENT_PORT_REOPENED_AFTER;
        if silent || matches!(answer, Err(ReadError::Io(_))) {
            *port = None;
        }
        match answer {
            Err(e) if asked != wanted && !matches!(e, ReadError::AskAgain) => Err(not_asked(e)),
            answer => answer,
        }
    }

    fn take_late(&mut self) -> Option<Late> {
        let after = self.bus.ledgers().get_mut(&self.unit)?.take_late()?;
        Some(Late { after, timeout: self.timeout })
    }
}

fn not_asked(why: ReadError) -> ReadError {
    ReadError::NotAsked(Box::new(why))
}

impl<C: Connector> Unit<C> {
    fn may_ask(&self, wanted: &Request, open: &Open<C::Stream>) -> bool {
        let echo_would_pass_for_an_answer = open.echo == Echo::Unknown && wanted.reads_like_its_own_answer();
        !echo_would_pass_for_an_answer && self.bus.ledgers().get(&self.unit).is_some_and(|l| l.may_ask(wanted, open.at))
    }

    fn in_step(&self, open: &Open<C::Stream>) -> bool {
        self.bus.ledgers().get(&self.unit).is_some_and(|l| l.in_step(open.at))
    }

    fn question_that_tells(&self, wanted: &Request) -> Option<Request> {
        self.bus.ledgers().entry(self.unit).or_default().question_that_tells(wanted)
    }

    async fn converse(&self, open: &mut Open<C::Stream>, frame: &[u8], asked: &Request, wanted: &Request) -> Result<Vec<u8>, ReadError> {
        open.stream.write_all(frame).await.map_err(ReadError::Io)?;
        let mut echo_dropped = false;
        loop {
            open.receive().await.map_err(ReadError::Io)?;
            if !echo_dropped && (open.echo == Echo::Present || !asked.reads_like_its_own_answer()) && open.drop_the_echo_of(frame) {
                open.echo = Echo::Present;
                echo_dropped = true;
            }
            loop {
                let heard = next_answer(open, &mut self.bus.ledgers(), Some(self.unit));
                let Some(heard) = heard else { break };
                open.last_answer = Instant::now();
                let answered = heard.unit == self.unit && heard.is_the_latest;
                if answered && open.echo == Echo::Unknown && heard.noise_before < frame.len() / 2 {
                    open.echo = Echo::Absent;
                }
                if answered && asked == wanted {
                    return Ok(heard.answer);
                }
                let answered_an_earlier_one = heard.unit == self.unit && !self.in_step(open);
                if asked != wanted && (answered_an_earlier_one || self.may_ask(wanted, open)) {
                    return Err(ReadError::AskAgain);
                }
                if answered {
                    return Err(ReadError::OutOfStep);
                }
            }
        }
    }
}
