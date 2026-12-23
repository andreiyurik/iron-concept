use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_config::protocol::opcua::Fingerprint;
use opcua_crypto::{SecurityPolicy, X509};
use opcua_server::address_space::{AccessLevel, NodeType, VariableBuilder};
use opcua_server::diagnostics::NamespaceMetadata;
use opcua_server::node_manager::memory::{simple_node_manager, SimpleNodeManager};
use opcua_server::{ServerBuilder, ServerUserToken, ANONYMOUS_USER_TOKEN_ID};
use opcua_types::{AttributeId, DataTypeId, DataValue, DateTime, MessageSecurityMode, NodeId, ObjectId, StatusCode, Variant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

pub const USER: &str = "operator";
pub const PASSWORD: &str = "correct horse";
const URI: &str = "urn:iron:plant";
const SPACE: u16 = 2;
const BELOW_WHAT_THE_SYSTEM_HANDS_OUT: u16 = 20_000;
const PORTS_PER_PROCESS: u16 = 100;

pub enum Kind<'a> {
    InProcess,
    WithoutSubscriptions,
    Asyncua(&'a Path),
}

enum Running {
    InProcess(opcua_server::ServerHandle, Arc<SimpleNodeManager>, tokio::task::JoinHandle<()>),
    Asyncua(tokio::process::Child),
}

#[derive(Debug, Clone, Copy)]
pub enum SourceClock {
    AheadBySeconds(i64),
    Missing,
}

impl SourceClock {
    fn stamp(self, value: i16) -> DataValue {
        let source_timestamp = match self {
            SourceClock::AheadBySeconds(seconds) => Some(DateTime::from(DateTime::now().ticks() + seconds * 10_000_000)),
            SourceClock::Missing => None,
        };
        DataValue { source_timestamp, ..sample(value, StatusCode::Good) }
    }
}

pub struct Server {
    pub port: u16,
    pub certificate: Fingerprint,
    running: Running,
}

impl Server {
    pub fn remove(&self, name: &'static str) {
        let Running::InProcess(handle, nodes, _) = &self.running else { panic!("only the in-process server removes nodes") };
        let node = NodeId::new(SPACE, name);
        nodes.set_value(handle.subscriptions(), &node, None, sample(0i16, StatusCode::BadNodeIdUnknown)).unwrap();
        assert!(nodes.address_space().write().delete(&node, true).is_some());
    }

    pub fn set(&self, name: &'static str, value: i16, clock: SourceClock) {
        let Running::InProcess(handle, nodes, _) = &self.running else { panic!("only the in-process server is told values") };
        nodes.set_value(handle.subscriptions(), &NodeId::new(SPACE, name), None, clock.stamp(value)).unwrap();
    }

    pub fn set_between_samples(&self, name: &'static str, value: i16) {
        let Running::InProcess(_, nodes, _) = &self.running else { panic!("only the in-process server is told values") };
        let mut address_space = nodes.address_space().write();
        let Some(NodeType::Variable(node)) = address_space.find_mut(&NodeId::new(SPACE, name)) else { panic!("no variable {name}") };
        let now = DateTime::now();
        node.set_value_direct(value, StatusCode::Good, &now, &now).unwrap();
    }

    pub fn deliver_late(&self, name: &'static str, value: i16, clock: SourceClock) {
        let Running::InProcess(handle, ..) = &self.running else { panic!("only the in-process server is told values") };
        let node = NodeId::new(SPACE, name);
        handle.subscriptions().notify_data_change([(clock.stamp(value), &node, AttributeId::Value)].into_iter());
    }

    pub fn put_back(&self, name: &'static str, value: i16) {
        let Running::InProcess(_, nodes, _) = &self.running else { panic!("only the in-process server restores nodes") };
        let node = VariableBuilder::new(&NodeId::new(SPACE, name), name, name).data_type(DataTypeId::Int16).value(value);
        assert!(node.organized_by(ObjectId::ObjectsFolder).insert(&mut *nodes.address_space().write()));
    }

    pub async fn stop(self) {
        match self.running {
            Running::InProcess(handle, _, task) => {
                handle.cancel();
                let _ = tokio::time::timeout(Duration::from_secs(20), task).await;
            }
            Running::Asyncua(mut child) => child.kill().await.unwrap(),
        }
    }
}

pub fn free_port() -> u16 {
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let of_this_process = BELOW_WHAT_THE_SYSTEM_HANDS_OUT + PORTS_PER_PROCESS * u16::try_from(std::process::id() % 100).unwrap();
    let mut ports = (0..PORTS_PER_PROCESS).map(|_| of_this_process + TAKEN.fetch_add(1, Ordering::SeqCst) % PORTS_PER_PROCESS);
    ports.find(|port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok()).expect("a free port")
}

pub async fn start(kind: &Kind<'_>, dir: &Path, port: u16) -> Server {
    match kind {
        Kind::InProcess => in_process(dir, port, true).await,
        Kind::WithoutSubscriptions => in_process(dir, port, false).await,
        Kind::Asyncua(python) => asyncua(python, dir, port).await,
    }
}

async fn asyncua(python: &Path, dir: &Path, port: u16) -> Server {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/opcua/asyncua_server.py");
    let mut child = tokio::process::Command::new(python)
        .arg(script)
        .arg(port.to_string())
        .arg(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).await.unwrap();
    let words: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(words[..2], ["ready", "2"], "the asyncua server did not start");
    Server { port, certificate: Fingerprint::parse(words[2]).unwrap(), running: Running::Asyncua(child) }
}

fn sample(value: impl Into<Variant>, status: StatusCode) -> DataValue {
    let now = DateTime::now();
    DataValue {
        value: Some(value.into()),
        status: Some(status),
        source_timestamp: Some(now),
        server_timestamp: Some(now),
        ..Default::default()
    }
}

async fn in_process(dir: &Path, port: u16, subscriptions: bool) -> Server {
    let tokens = [ANONYMOUS_USER_TOKEN_ID, USER];
    let sealed = MessageSecurityMode::SignAndEncrypt;
    let mut builder = ServerBuilder::new();
    if !subscriptions {
        builder.limits_mut().subscriptions.max_subscriptions_per_session = 0;
    }
    let (server, handle) = builder
        .application_name("IRON test server")
        .application_uri("urn:iron:test-server")
        .product_uri("urn:iron:test-server")
        .host("127.0.0.1")
        .port(port)
        .pki_dir(dir)
        .certificate_path("own/cert.der")
        .private_key_path("private/private.pem")
        .create_sample_keypair(true)
        .trust_client_certs(true)
        .discovery_urls(vec!["/iron/test".to_string()])
        .add_user_token(USER, ServerUserToken::user_pass(USER, PASSWORD))
        .add_endpoint("none", ("/iron/test", SecurityPolicy::None, MessageSecurityMode::None, &tokens[..1]))
        .add_endpoint("b256", ("/iron/test", SecurityPolicy::Basic256Sha256, sealed, &tokens[..]))
        .add_endpoint("a128", ("/iron/test", SecurityPolicy::Aes128Sha256RsaOaep, sealed, &tokens[..]))
        .add_endpoint("a256", ("/iron/test", SecurityPolicy::Aes256Sha256RsaPss, sealed, &tokens[..]))
        .with_node_manager(simple_node_manager(NamespaceMetadata { namespace_uri: URI.to_string(), ..Default::default() }, "plant"))
        .build()
        .unwrap();
    let space = handle.get_namespace_index(URI).unwrap();
    assert_eq!(space, SPACE);
    let nodes = handle.node_managers().get_of_type::<SimpleNodeManager>().unwrap();
    let initial = {
        let mut address_space = nodes.address_space().write();
        let initial = [
            ("Level", DataTypeId::Double, sample(0.0, StatusCode::Good)),
            ("Steady", DataTypeId::Int16, sample(42i16, StatusCode::Good)),
            ("Setpoint", DataTypeId::Int16, sample(1i16, StatusCode::Good)),
            ("ReadOnly", DataTypeId::Int16, sample(1i16, StatusCode::Good)),
            ("Faulty", DataTypeId::Int16, sample(1i16, StatusCode::BadSensorFailure)),
            ("Doubtful", DataTypeId::Int16, sample(5i16, StatusCode::UncertainLastUsableValue)),
            ("Name", DataTypeId::String, sample("pump", StatusCode::Good)),
        ];
        for (name, ty, value) in &initial {
            let mut variable = VariableBuilder::new(&NodeId::new(space, *name), *name, *name)
                .data_type(*ty)
                .value(value.value.clone().unwrap_or_default())
                .organized_by(ObjectId::ObjectsFolder);
            if *name == "Setpoint" {
                variable = variable
                    .access_level(AccessLevel::CURRENT_READ | AccessLevel::CURRENT_WRITE)
                    .user_access_level(AccessLevel::CURRENT_READ | AccessLevel::CURRENT_WRITE);
            }
            assert!(variable.insert(&mut *address_space));
        }
        initial
    };
    for (name, _, value) in initial {
        nodes.set_value(handle.subscriptions(), &NodeId::new(space, name), None, value).unwrap();
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.unwrap();
    let certificate = X509::from_der(&std::fs::read(dir.join("own/cert.der")).unwrap()).unwrap();
    let subscriptions = handle.subscriptions().clone();
    let kept = Arc::clone(&nodes);
    let task = tokio::spawn(async move {
        let ticking = async {
            let mut level = 0.0;
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                level += 1.0;
                nodes.set_value(&subscriptions, &NodeId::new(space, "Level"), None, sample(level, StatusCode::Good)).unwrap();
            }
        };
        tokio::select! {
            ended = server.run_with(listener) => ended.unwrap(),
            () = ticking => {}
        }
    });
    Server { port, certificate: Fingerprint(certificate.sha256_fingerprint()), running: Running::InProcess(handle, kept, task) }
}

pub struct Relay {
    pub port: u16,
    frozen: watch::Sender<bool>,
    resets: Arc<AtomicUsize>,
}

impl Relay {
    pub async fn to(target: u16) -> Relay {
        Relay::answering_after(Duration::ZERO, target).await
    }

    pub async fn answering_after(delay: Duration, target: u16) -> Relay {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (frozen, watching) = watch::channel(false);
        let resets = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&resets);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, target)).await else { continue };
                let ((from_client, to_client), (from_server, to_server)) = (client.into_split(), server.into_split());
                let (counted, from_client) = (Arc::clone(&counted), forward(from_client, to_server, watching.clone(), Duration::ZERO));
                tokio::spawn(async move {
                    if from_client.await {
                        counted.fetch_add(1, Ordering::SeqCst);
                    }
                });
                tokio::spawn(forward(from_server, to_client, watching.clone(), delay));
            }
        });
        Relay { port, frozen, resets }
    }

    pub async fn reset_by_the_client(&self) -> bool {
        for _ in 0..200 {
            if self.resets.load(Ordering::SeqCst) > 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    pub fn freeze(&self, frozen: bool) {
        self.frozen.send_replace(frozen);
    }
}

async fn forward(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, mut frozen: watch::Receiver<bool>, delay: Duration) -> bool {
    let mut bytes = [0; 4096];
    loop {
        let n = match from.read(&mut bytes).await {
            Ok(n) => n,
            Err(e) => return e.kind() == ErrorKind::ConnectionReset,
        };
        tokio::time::sleep(delay).await;
        if n == 0 || frozen.wait_for(|f| !f).await.is_err() || to.write_all(&bytes[..n]).await.is_err() {
            return false;
        }
    }
}
