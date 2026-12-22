use std::collections::BTreeMap;
use std::fmt::Display;
use std::future::Future;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use iron_config::protocol::mqtt::{Address, Security, Settings};
use iron_domain::command::Execution;
use iron_domain::report::quoted;
use rumqttc::mqttbytes::v4::{ConnAck, Connect, ConnectReturnCode, Packet, Publish, Subscribe, SubscribeFilter, SubscribeReasonCode};
use rumqttc::mqttbytes::QoS;
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::time::{timeout, timeout_at, Instant};

use super::tls::{Failed, Tls};
use super::watch::{Notice, Reader, Topics, Watch};
use super::wire::{Lost, Stream, Wire};
use super::{WriteRequest, CLOSED_BY_BROKER, CONNECTION_LOST, CONNECTION_REFUSED, SERVER_NOT_TRUSTED};
use crate::driver::{Event, Seen};
use crate::subscribed::Held;
use crate::supervise::{End, Link, Session};
use crate::writes::Inbox;

const PING_EVERY: Duration = Duration::from_secs(10);
const KEEP_ALIVE_SECONDS: u16 = 30;
const TOPICS_PER_REQUEST: usize = 8;
const SETTLED: Duration = Duration::from_secs(30);
const LONGEST_YIELD: Duration = Duration::from_secs(60);

struct Awaiting {
    answer: oneshot::Sender<Execution>,
    pong: u64,
    confirmed_by: Vec<Address>,
    until: Instant,
}

struct Pings {
    sent: u64,
    answered: u64,
    next: Instant,
}

struct Live<'a> {
    wire: Wire,
    held: Held,
    watch: Watch<'a>,
    pings: Pings,
    awaiting: Option<Awaiting>,
}

pub(super) struct Connected {
    wire: Wire,
    refused: Vec<String>,
    early: BTreeMap<String, Publish>,
}

pub(super) struct MqttSession {
    link: Link,
    host: String,
    port: u16,
    timeout: Duration,
    tls: Option<Tls>,
    login: Option<(String, String)>,
    client_id: String,
    topics: Topics,
    closed_early: AtomicU32,
}

fn own_client_id() -> String {
    format!("iron{:016x}", RandomState::new().hash_one(std::process::id()))
}

fn refusal(code: ConnectReturnCode) -> &'static str {
    match code {
        ConnectReturnCode::Success => "accepted",
        ConnectReturnCode::RefusedProtocolVersion => "the broker does not speak MQTT 3.1.1",
        ConnectReturnCode::BadClientId => "the broker refuses this client_id",
        ConnectReturnCode::ServiceUnavailable => "the broker is not available",
        ConnectReturnCode::BadUserNamePassword => "wrong user or password",
        ConnectReturnCode::NotAuthorized => "not authorized: check the user, its password, and the broker's access list",
    }
}

fn yield_after(closed_early: u32) -> Duration {
    if closed_early == 0 {
        return Duration::ZERO;
    }
    Duration::from_secs(1 << closed_early.min(6)).min(LONGEST_YIELD)
}

impl MqttSession {
    pub fn new(
        link: Link,
        wait: Duration,
        settings: &Settings,
        login: Option<(String, String)>,
        readers: Vec<Reader>,
    ) -> Result<MqttSession, String> {
        let tls = match settings.security {
            Security::None => None,
            Security::Tls => Some(Tls::to(&settings.host, settings.server_certificate)?),
        };
        Ok(MqttSession {
            link,
            host: settings.host.clone(),
            port: settings.port,
            timeout: wait,
            tls,
            login,
            client_id: settings.client_id.clone().unwrap_or_else(own_client_id),
            topics: Topics::new(readers),
            closed_early: AtomicU32::new(0),
        })
    }

    async fn step<T, E: Display>(&self, step: &str, work: impl Future<Output = Result<T, E>>) -> Result<T, Notice> {
        let failed = |cause: &str| (CONNECTION_REFUSED, format!("step={step} cause={}", quoted(cause)));
        match timeout(self.timeout, work).await {
            Ok(done) => done.map_err(|e| failed(&e.to_string())),
            Err(_) => Err(failed("no answer")),
        }
    }

    async fn stream(&self) -> Result<Box<dyn Stream>, Notice> {
        let tcp = self.step("tcp", TcpStream::connect((self.host.as_str(), self.port))).await?;
        let unsent_dies_with_the_connection = tcp.set_nodelay(true).and_then(|()| tcp.set_zero_linger());
        unsent_dies_with_the_connection.map_err(|e| (CONNECTION_REFUSED, format!("step=tcp cause={}", quoted(&e.to_string()))))?;
        let Some(tls) = &self.tls else { return Ok(Box::new(tcp)) };
        match self.step::<_, Lost>("tls", async { Ok(tls.handshake(tcp).await) }).await? {
            Ok(stream) => Ok(Box::new(stream)),
            Err(Failed::Untrusted(seen, cause)) => Err((SERVER_NOT_TRUSTED, format!("sha256={seen} cause={}", quoted(&cause)))),
            Err(Failed::Handshake(cause)) => Err((CONNECTION_REFUSED, format!("step=tls cause={}", quoted(&cause)))),
        }
    }

    async fn log_in(&self, wire: &mut Wire) -> Result<(), Lost> {
        let mut connect = Connect::new(self.client_id.as_str());
        connect.keep_alive = KEEP_ALIVE_SECONDS;
        connect.clean_session = true;
        if let Some((user, password)) = &self.login {
            connect.set_login(user, password);
        }
        wire.send(&[Packet::Connect(connect)]).await?;
        match wire.receive().await?.as_slice() {
            [Packet::ConnAck(ConnAck { code: ConnectReturnCode::Success, .. }), ..] => Ok(()),
            [Packet::ConnAck(ConnAck { code, .. }), ..] => Err(Lost::Broken(refusal(*code).to_string())),
            _ => Err(Lost::Broken("the answer is not MQTT 3.1.1".to_string())),
        }
    }

    async fn subscribe(&self, mut wire: Wire) -> Result<Connected, Lost> {
        let names = self.topics.names();
        let mut waiting: BTreeMap<u16, &[String]> = (1..).zip(names.chunks(TOPICS_PER_REQUEST)).collect();
        let requests: Vec<Packet> = waiting
            .iter()
            .map(|(&pkid, names)| {
                let filters = names.iter().map(|name| SubscribeFilter::new(name.clone(), QoS::AtMostOnce));
                Packet::Subscribe(Subscribe { pkid, ..Subscribe::new_many(filters) })
            })
            .collect();
        wire.send(&requests).await?;
        let (mut refused, mut early) = (Vec::new(), BTreeMap::new());
        while !waiting.is_empty() {
            for packet in wire.receive().await? {
                match packet {
                    Packet::SubAck(ack) => {
                        let asked = waiting.remove(&ack.pkid).filter(|asked| asked.len() == ack.return_codes.len());
                        let asked = asked.ok_or_else(|| Lost::Broken("an answer to no subscription".to_string()))?;
                        let failed = asked.iter().zip(&ack.return_codes).filter(|(_, code)| **code == SubscribeReasonCode::Failure);
                        refused.extend(failed.map(|(name, _)| name.clone()));
                    }
                    Packet::Publish(message) if names.contains(&message.topic) => {
                        early.insert(message.topic.clone(), message);
                    }
                    _ => {}
                }
            }
        }
        Ok(Connected { wire, refused, early })
    }

    async fn open(&self) -> Result<Connected, Notice> {
        let mut wire = Wire::over(self.stream().await?);
        self.step("login", self.log_in(&mut wire)).await?;
        self.step("subscribe", self.subscribe(wire)).await
    }

    async fn hand_over(&self, live: &mut Live<'_>) -> bool {
        let (outcomes, notices) = live.watch.take_changes();
        for ((what, detail), payload) in notices {
            if !self.link.notice_payload(what, detail, payload).await {
                return false;
            }
        }
        let now = Instant::now();
        for &(point, outcome) in &outcomes {
            live.held.pushed(point, outcome, Duration::ZERO, now);
        }
        outcomes.is_empty() || self.link.reading(now, outcomes).await
    }

    async fn taken_in(&self, by: Instant) -> bool {
        let seen = Seen::default();
        let marked = async {
            self.link.emit(Event::Checkpoint(seen.clone())).await && {
                seen.wait().await;
                true
            }
        };
        timeout_at(by, marked).await == Ok(true)
    }

    async fn publish(&self, live: &mut Live<'_>, request: WriteRequest) -> Result<(), Lost> {
        if !request.confirmed_by.is_empty() {
            let doubted = live.watch.asked_to_change(&request.confirmed_by);
            let ready = self.hand_over(live).await && self.taken_in(request.until.min(Instant::now() + self.timeout)).await;
            let late = Instant::now() > request.until;
            if !ready || late {
                live.watch.not_asked_after_all(&doubted);
                let _ = request.answer.send(if late { Execution::Expired } else { Execution::Down });
                return Ok(());
            }
        } else if Instant::now() > request.until {
            let _ = request.answer.send(Execution::Expired);
            return Ok(());
        }
        let until = request.until.min(Instant::now() + self.timeout);
        let publish = Publish::new(request.topic, QoS::AtMostOnce, request.payload);
        let sent = timeout_at(until, live.wire.send(&[Packet::Publish(publish), Packet::PingReq])).await;
        let failed = sent.unwrap_or_else(|_| Err(Lost::Broken("a command could not be sent".to_string())));
        if failed.is_err() {
            let _ = request.answer.send(Execution::Unknown);
            return failed;
        }
        live.pings.sent += 1;
        live.awaiting = Some(Awaiting { answer: request.answer, pong: live.pings.sent, confirmed_by: request.confirmed_by, until });
        Ok(())
    }

    fn received(live: &mut Live<'_>, packets: Vec<Packet>) {
        let now = Instant::now();
        live.held.heard(now);
        for packet in packets {
            match packet {
                Packet::Publish(message) => {
                    live.watch.message(&message.topic, &message.payload, message.retain, now);
                    if let Some(awaiting) = &live.awaiting {
                        live.watch.asked_to_change(&awaiting.confirmed_by);
                    }
                }
                Packet::PingResp => {
                    live.pings.answered += 1;
                    if let Some(taken) = live.awaiting.take_if(|a| a.pong <= live.pings.answered) {
                        let _ = taken.answer.send(Execution::ReadBackFailed);
                    }
                }
                _ => {}
            }
        }
    }

    async fn tick(&self, live: &mut Live<'_>) -> Result<bool, Lost> {
        let now = Instant::now();
        if live.awaiting.as_ref().is_some_and(|a| a.until <= now) {
            return Err(Lost::Broken("the broker did not answer after a command".to_string()));
        }
        if live.pings.next <= now {
            live.pings.next = now + PING_EVERY;
            let sent = timeout(self.timeout, live.wire.send(&[Packet::PingReq])).await;
            sent.unwrap_or_else(|_| Err(Lost::Broken("the broker takes nothing any more".to_string())))?;
            live.pings.sent += 1;
        }
        live.watch.expire(now);
        if !self.hand_over(live).await {
            return Ok(false);
        }
        let now = Instant::now();
        let due = if live.held.dead(now) { Vec::new() } else { live.held.due(now) };
        Ok(due.is_empty() || self.link.reading(now, due).await)
    }

    async fn work(&self, open: Connected, writes: &mut Inbox<WriteRequest>) -> Result<End, Lost> {
        let now = Instant::now();
        let silence = PING_EVERY + self.timeout;
        let mut live = Live {
            wire: open.wire,
            held: Held::new(self.topics.readers.iter().map(|r| r.scan_rate), silence, now),
            watch: Watch::new(&self.topics, now),
            pings: Pings { sent: 0, answered: 0, next: now + PING_EVERY },
            awaiting: None,
        };
        for topic in &open.refused {
            live.watch.refused(topic);
        }
        for (topic, message) in &open.early {
            live.watch.message(topic, &message.payload, message.retain, now);
        }
        let mut writable = true;
        loop {
            if !self.tick(&mut live).await? {
                return Ok(End::Closed);
            }
            let wakes = [Some(live.held.wake_at()), Some(live.pings.next), live.watch.wake_at(), live.awaiting.as_ref().map(|a| a.until)];
            let wake = wakes.into_iter().flatten().min().unwrap_or(now);
            tokio::select! {
                biased;
                () = self.link.events.closed() => return Ok(End::Closed),
                request = writes.next(), if writable && live.awaiting.is_none() => match request {
                    Some(request) => self.publish(&mut live, request).await?,
                    None => writable = false,
                },
                packets = live.wire.receive() => Self::received(&mut live, packets?),
                () = tokio::time::sleep_until(wake) => {
                    if live.held.dead(Instant::now()) {
                        return Err(Lost::Broken(format!("the broker is silent for {}s", silence.as_secs())));
                    }
                }
            }
        }
    }

    fn lost(&self, why: Lost, lasted: Duration) -> Notice {
        let early = why == Lost::Closed && lasted < SETTLED;
        self.closed_early.store(if early { self.closed_early.load(Ordering::SeqCst).saturating_add(1) } else { 0 }, Ordering::SeqCst);
        if why != Lost::Closed {
            return (CONNECTION_LOST, format!("cause={}", quoted(&why.to_string())));
        }
        let hint = if early { " hint=\"if this repeats, another client connects with this client_id\"" } else { "" };
        (CLOSED_BY_BROKER, format!("client_id={}{hint}", quoted(&self.client_id)))
    }
}

impl Session for MqttSession {
    type Write = WriteRequest;
    type Open = Connected;
    const HOLDS_VALUES: bool = true;

    fn link(&self) -> &Link {
        &self.link
    }

    async fn connect(&self) -> Option<Connected> {
        tokio::time::sleep(yield_after(self.closed_early.load(Ordering::SeqCst))).await;
        match self.open().await {
            Ok(connected) => Some(connected),
            Err((what, detail)) => {
                self.link.notice(what, detail).await;
                None
            }
        }
    }

    async fn serve(&self, open: Connected, writes: &mut Inbox<WriteRequest>) -> End {
        self.link.health.answered();
        let started = Instant::now();
        match self.work(open, writes).await {
            Ok(end) => end,
            Err(why) => {
                let (what, detail) = self.lost(why, started.elapsed());
                if self.link.notice(what, detail).await {
                    End::Failed
                } else {
                    End::Closed
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_drv_074_a_client_that_keeps_being_thrown_out_comes_back_ever_more_slowly() {
        let waits: Vec<u64> = (0..8).map(|n| yield_after(n).as_secs()).collect();
        assert_eq!(waits, [0, 2, 4, 8, 16, 32, 60, 60]);
    }

    #[test]
    fn req_drv_074_the_default_client_id_is_unique_and_one_every_broker_accepts() {
        let id = own_client_id();
        assert!(id.len() <= 23 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "{id}");
        assert_ne!(id, own_client_id());
    }
}
