use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::BytesMut;
use rumqttc::mqttbytes::v4::{ConnAck, Connect, ConnectReturnCode, LastWill, Packet, Publish, SubAck, Subscribe, SubscribeReasonCode};
use rumqttc::mqttbytes::{Error, QoS};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

pub const USER: &str = "iron";
pub const PASSWORD: &str = "correct horse";
pub const FORBIDDEN: &str = "secret/topic";
const LARGEST: usize = 4 * 1024 * 1024;

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}

pub struct Peer {
    stream: Box<dyn Stream>,
    inbound: BytesMut,
}

impl Peer {
    fn over(stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) -> Peer {
        Peer { stream: Box::new(stream), inbound: BytesMut::new() }
    }

    pub async fn send(&mut self, packet: Packet) -> Option<()> {
        let mut bytes = BytesMut::new();
        packet.write(&mut bytes, LARGEST).unwrap();
        self.stream.write_all(&bytes).await.ok()
    }

    pub async fn send_in_pieces(&mut self, packet: Packet, size: usize) -> Option<()> {
        let mut bytes = BytesMut::new();
        packet.write(&mut bytes, LARGEST).unwrap();
        for piece in bytes.chunks(size) {
            self.stream.write_all(piece).await.ok()?;
            self.stream.flush().await.ok()?;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        Some(())
    }

    pub async fn next(&mut self) -> Option<Packet> {
        loop {
            match Packet::read(&mut self.inbound, LARGEST) {
                Ok(packet) => return Some(packet),
                Err(Error::InsufficientBytes(_)) => {}
                Err(e) => panic!("not MQTT: {e}"),
            }
            if self.stream.read_buf(&mut self.inbound).await.ok()? == 0 {
                return None;
            }
        }
    }
}

struct Client {
    id: String,
    serial: u64,
    topics: Vec<String>,
    outbox: mpsc::UnboundedSender<Packet>,
}

#[derive(Default)]
struct State {
    clients: Vec<Client>,
    retained: BTreeMap<String, Publish>,
    connects: Vec<Connect>,
    subscribes: Vec<Subscribe>,
    publishes: Vec<Publish>,
    serial: u64,
    pingless: bool,
    in_pieces: bool,
}

impl State {
    fn route(&mut self, mut message: Publish) {
        if message.retain {
            self.retained.insert(message.topic.clone(), message.clone());
        }
        message.retain = false;
        for client in self.clients.iter().filter(|c| c.topics.contains(&message.topic)) {
            let _ = client.outbox.send(Packet::Publish(message.clone()));
        }
    }
}

#[derive(Clone)]
pub struct Broker {
    pub port: u16,
    state: Arc<Mutex<State>>,
}

impl Broker {
    pub async fn start() -> Broker {
        Broker::listen(None).await
    }

    pub async fn sealed() -> (Broker, [u8; 32]) {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let certificate = CertificateDer::from(made.cert.der().to_vec());
        let fingerprint = <sha2::Sha256 as sha2::Digest>::digest(&certificate).into();
        let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .unwrap();
        (Broker::listen(Some(TlsAcceptor::from(Arc::new(config)))).await, fingerprint)
    }

    async fn listen(tls: Option<TlsAcceptor>) -> Broker {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let broker = Broker { port: listener.local_addr().unwrap().port(), state: Arc::default() };
        let serving = broker.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (serving, tls) = (serving.clone(), tls.clone());
                tokio::spawn(async move {
                    let peer = match tls {
                        None => Peer::over(tcp),
                        Some(tls) => {
                            let Ok(stream) = tls.accept(tcp).await else { return };
                            Peer::over(stream)
                        }
                    };
                    serving.serve(peer).await;
                });
            }
        });
        broker
    }

    async fn serve(&self, mut peer: Peer) -> Option<()> {
        let Some(Packet::Connect(connect)) = peer.next().await else { return None };
        self.state.lock().unwrap().connects.push(connect.clone());
        if connect.login.as_ref().is_some_and(|login| login.password != PASSWORD) {
            return peer.send(Packet::ConnAck(ConnAck::new(ConnectReturnCode::BadUserNamePassword, false))).await;
        }
        peer.send(Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false))).await?;
        let (outbox, mut out) = mpsc::unbounded_channel();
        let serial = {
            let mut state = self.state.lock().unwrap();
            state.serial += 1;
            state.clients.retain(|c| c.id != connect.client_id);
            let serial = state.serial;
            state.clients.push(Client { id: connect.client_id.clone(), serial, topics: Vec::new(), outbox });
            serial
        };
        let mut will = connect.last_will;
        loop {
            tokio::select! {
                packet = out.recv() => match packet {
                    Some(packet) if self.state.lock().unwrap().in_pieces => peer.send_in_pieces(packet, 3).await?,
                    Some(packet) => peer.send(packet).await?,
                    None => break,
                },
                packet = peer.next() => match packet {
                    Some(Packet::Disconnect) => {
                        will = None;
                        break;
                    }
                    Some(packet) => self.received(serial, packet),
                    None => break,
                },
            }
        }
        let mut state = self.state.lock().unwrap();
        state.clients.retain(|c| c.serial != serial);
        if let Some(LastWill { topic, message, qos, retain }) = will {
            state.route(Publish { retain, ..Publish::from_bytes(topic, qos, message) });
        }
        None
    }

    fn received(&self, serial: u64, packet: Packet) {
        let mut state = self.state.lock().unwrap();
        let answers = match packet {
            Packet::PingReq if state.pingless => Vec::new(),
            Packet::PingReq => vec![Packet::PingResp],
            Packet::Publish(message) => {
                state.publishes.push(message.clone());
                state.route(message);
                Vec::new()
            }
            Packet::Subscribe(asked) => {
                state.subscribes.push(asked.clone());
                let mut answers: Vec<Packet> = Vec::new();
                let mut codes = Vec::new();
                for filter in &asked.filters {
                    if filter.path == FORBIDDEN {
                        codes.push(SubscribeReasonCode::Failure);
                        continue;
                    }
                    codes.push(SubscribeReasonCode::Success(QoS::AtMostOnce));
                    answers.extend(state.retained.get(&filter.path).cloned().map(Packet::Publish));
                }
                answers.push(Packet::SubAck(SubAck::new(asked.pkid, codes)));
                if let Some(client) = state.clients.iter_mut().find(|c| c.serial == serial) {
                    client.topics.extend(asked.filters.into_iter().map(|f| f.path));
                }
                answers
            }
            _ => Vec::new(),
        };
        if let Some(client) = state.clients.iter().find(|c| c.serial == serial) {
            for answer in answers {
                let _ = client.outbox.send(answer);
            }
        }
    }

    pub fn answers_pings(&self, answers: bool) {
        self.state.lock().unwrap().pingless = !answers;
    }

    pub fn sends_in_pieces(&self) {
        self.state.lock().unwrap().in_pieces = true;
    }

    pub fn throw_out_everyone(&self) {
        self.state.lock().unwrap().clients.clear();
    }

    pub fn connects(&self) -> Vec<Connect> {
        self.state.lock().unwrap().connects.clone()
    }

    pub fn subscribed(&self) -> Vec<String> {
        self.state.lock().unwrap().subscribes.iter().flat_map(|s| s.filters.iter().map(|f| f.path.clone())).collect()
    }

    pub fn published_on(&self, topic: &str) -> Vec<Publish> {
        self.state.lock().unwrap().publishes.iter().filter(|p| p.topic == topic).cloned().collect()
    }
}

pub struct Device(Peer);

impl Device {
    pub async fn connect(port: u16, id: &str, will: Option<(&str, &str)>) -> Device {
        let mut connect = Connect::new(id);
        connect.set_login(USER, PASSWORD);
        connect.last_will = will.map(|(topic, message)| LastWill::new(topic, message, QoS::AtMostOnce, true));
        let mut peer = Peer::over(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap());
        peer.send(Packet::Connect(connect)).await.unwrap();
        assert!(matches!(peer.next().await, Some(Packet::ConnAck(ConnAck { code: ConnectReturnCode::Success, .. }))));
        Device(peer)
    }

    pub async fn says(&mut self, topic: &str, payload: &str) {
        self.0.send(Packet::Publish(Publish::new(topic, QoS::AtMostOnce, payload))).await.unwrap();
    }

    pub async fn says_and_the_broker_keeps_it(&mut self, topic: &str, payload: &str) {
        let message = Publish { retain: true, ..Publish::new(topic, QoS::AtMostOnce, payload) };
        self.0.send(Packet::Publish(message)).await.unwrap();
        self.0.send(Packet::PingReq).await.unwrap();
        while self.0.next().await.expect("the broker closed the device") != Packet::PingResp {}
    }

    pub async fn listens(&mut self, topic: &str) {
        self.0.send(Packet::Subscribe(Subscribe { pkid: 1, ..Subscribe::new(topic, QoS::AtLeastOnce) })).await.unwrap();
        while !matches!(self.0.next().await.expect("the broker closed the device"), Packet::SubAck(_)) {}
    }

    pub async fn hears(&mut self) -> Publish {
        loop {
            if let Packet::Publish(message) = self.0.next().await.expect("the broker closed the device") {
                return message;
            }
        }
    }
}
