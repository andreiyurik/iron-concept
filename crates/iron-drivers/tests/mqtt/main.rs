use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_config::protocol::mqtt::{self, Security, Settings};
use iron_config::protocol::opcua::Fingerprint;
use iron_config::protocol::{self, Protocol};
use iron_domain::command::Execution;
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::mqtt::{
    MqttDriver, CLOSED_BY_BROKER, CONNECTION_LOST, CONNECTION_REFUSED, DEVICE_OFFLINE, PAYLOAD_UNREADABLE, SERVER_NOT_TRUSTED,
    SUBSCRIPTION_REFUSED, TOPIC_SILENT,
};
use iron_drivers::{Connection, Driver, Event, Point, Site, Target};
use iron_testkit::mqtt::{Broker, Device, FORBIDDEN, PASSWORD, USER};
use rumqttc::mqttbytes::QoS;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

const MOSQUITTO_ENV: &str = "IRON_MOSQUITTO";
const PATIENCE: Duration = Duration::from_secs(40);
const STATE: &str = "mqtt://broker/plant/pump/state?true=ON&false=OFF";
const COMMAND: &str = "mqtt://broker/plant/pump/set?true=ON&false=OFF";
const LEVEL: &str = "mqtt://broker/plant/level?field=level";

fn password(name: &str) -> Option<String> {
    match name {
        "IRON_MQTT_PASSWORD_BROKER" => Some(PASSWORD.to_string()),
        "IRON_MQTT_PASSWORD_WRONG" => Some("a wrong password".to_string()),
        _ => None,
    }
}

fn address(uri: &str) -> protocol::Address {
    Protocol::of_scheme("mqtt").unwrap().parse(uri).unwrap()
}

struct Plant {
    alias: &'static str,
    settings: Settings,
    timeout: Millis,
    scan_rate: Duration,
}

impl Plant {
    fn on(port: u16) -> Plant {
        let literal = mqtt::literal("127.0.0.1");
        let settings = Settings { port, ..literal.settings.mqtt().unwrap().clone() };
        Plant { alias: "broker", settings, timeout: Millis::from_secs(1), scan_rate: Duration::from_millis(200) }
    }

    fn sealed(port: u16, pinned: Option<Fingerprint>) -> Plant {
        let plant = Plant::on(port);
        let settings = Settings { security: Security::Tls, server_certificate: pinned, user: Some(USER.to_string()), ..plant.settings };
        Plant { settings, ..plant }
    }

    fn driver(&self, points: &[(&str, TagType)]) -> MqttDriver {
        let points: Vec<Point> = points.iter().map(|&(uri, ty)| Point { address: address(uri), ty, scan_rate: self.scan_rate }).collect();
        let connection = iron_config::model::Connection { timeout: self.timeout, ..mqtt::literal("127.0.0.1") };
        let site = Site { data_dir: PathBuf::new(), secret: password };
        let backoff = Backoff::new(Duration::from_millis(50), Duration::from_millis(100), 1);
        MqttDriver::new(&Alias::parse(self.alias).unwrap(), &connection, &self.settings, &points, &site).with_backoff(backoff)
    }

    fn watch(&self, points: &[(&str, TagType)]) -> Watched {
        Watched::over(&self.driver(points))
    }
}

struct Watched {
    connection: Connection,
    events: mpsc::Receiver<Event>,
}

impl Watched {
    fn over(driver: &MqttDriver) -> Watched {
        Watched::with_room_for(64, driver)
    }

    fn with_room_for(events: usize, driver: &MqttDriver) -> Watched {
        let (sender, events) = mpsc::channel(events);
        Watched { connection: driver.start(sender).unwrap(), events }
    }

    async fn event(&mut self) -> Event {
        let event = self.events.recv().await.expect("the driver stopped");
        if let Event::Checkpoint(seen) = &event {
            seen.mark();
        }
        event
    }

    async fn until<T>(&mut self, what: &str, found: impl Fn(&Event) -> Option<T>) -> T {
        let mut last = None;
        let searching = async {
            loop {
                let event = self.event().await;
                if let Some(t) = found(&event) {
                    return t;
                }
                last = Some(event);
            }
        };
        tokio::time::timeout(PATIENCE, searching).await.unwrap_or_else(|_| panic!("no {what}; last event {last:?}"))
    }

    async fn outcome(&mut self, point: usize, wanted: Outcome) {
        let is = |e: &Event| matches!(e, Event::Reading { outcomes, .. } if outcomes.contains(&(point, wanted))).then_some(());
        self.until(&format!("{wanted:?} for point {point}"), is).await;
    }

    async fn outcome_after(&mut self, seen: &[Event], point: usize, wanted: Outcome) {
        if !seen.iter().any(|e| matches!(e, Event::Reading { outcomes, .. } if outcomes.contains(&(point, wanted)))) {
            self.outcome(point, wanted).await;
        }
    }

    async fn notice(&mut self, wanted: &'static str) -> String {
        self.until(wanted, |e| match e {
            Event::Notice { what, detail, payload, .. } if *what == wanted => {
                Some(payload.as_ref().map_or_else(|| detail.clone(), |payload| format!("{detail} payload={payload}")))
            }
            _ => None,
        })
        .await
    }

    async fn while_writing(&mut self, target: &dyn Target, value: Value, until: Instant) -> (Execution, Vec<Event>) {
        let mut seen = Vec::new();
        let writing = target.write(value, until);
        tokio::pin!(writing);
        loop {
            tokio::select! {
                biased;
                event = self.event() => seen.push(event),
                execution = &mut writing => return (execution, seen),
            }
        }
    }
}

fn number(n: f64) -> Outcome {
    Outcome::Value(Value::Number(n))
}

fn soon() -> Instant {
    Instant::now() + PATIENCE
}

const ON: Value = Value::Bool(true);

async fn values_and_quality(port: u16) {
    let online = ("plant/pump/LWT", "offline");
    let mut pump = Device::connect(port, "pump", Some(online)).await;
    pump.says_and_the_broker_keeps_it("plant/pump/LWT", "online").await;
    pump.says_and_the_broker_keeps_it("plant/pump/state", "ON").await;
    let state = format!("{STATE}&availability=plant/pump/LWT&max_age=none");
    let points = [(state.as_str(), TagType::Bool), (LEVEL, TagType::Float32), ("mqtt://broker/plant/level?field=ph", TagType::Float32)];
    let mut watched = Plant::on(port).watch(&points);
    watched.outcome(0, Outcome::Uncertain(ON)).await;
    assert!(watched.connection.health().online());
    pump.says("plant/pump/state", "ON").await;
    watched.outcome(0, Outcome::Value(ON)).await;
    watched.outcome(1, Outcome::Silent).await;
    pump.says("plant/level", r#"{"level":4.5,"ph":7}"#).await;
    watched.outcome(1, number(4.5)).await;
    watched.outcome(2, number(7.0)).await;
    watched.outcome(1, number(4.5)).await;
    pump.says("plant/level", r#"{"level":"4.5 m","ph":7.5}"#).await;
    let detail = watched.notice(PAYLOAD_UNREADABLE).await;
    assert!(detail.starts_with(r#"topic=plant/level field=level cause="not a number""#), "{detail}");
    watched.outcome(1, Outcome::Undecodable).await;
    watched.outcome(2, number(7.5)).await;
    drop(pump);
    assert_eq!(watched.notice(DEVICE_OFFLINE).await, "topic=plant/pump/LWT");
    watched.outcome(0, Outcome::Silent).await;
}

async fn a_command(port: u16) {
    let mut pump = Device::connect(port, "pump", None).await;
    pump.listens("plant/pump/set").await;
    let driver = Plant::on(port).driver(&[(STATE, TagType::Bool)]);
    let state = address(STATE);
    let target = driver.write_handle().target_confirmed_by(&address(COMMAND), TagType::Bool, &[&state]).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    pump.says("plant/pump/state", "ON").await;
    watched.outcome(0, Outcome::Value(ON)).await;
    let (execution, seen) = watched.while_writing(&*target, ON, soon()).await;
    assert_eq!(execution, Execution::ReadBackFailed, "the broker has it; what the device did is not known");
    let doubted = seen.iter().position(|e| matches!(e, Event::Reading { outcomes, .. } if outcomes == &[(0, Outcome::Uncertain(ON))]));
    let handled = seen.iter().position(|e| matches!(e, Event::Checkpoint(_)));
    assert!(doubted.is_some() && doubted < handled, "the earlier state must be in doubt before the command goes out: {seen:?}");
    let heard = pump.hears().await;
    assert_eq!((&heard.payload[..], heard.retain, heard.dup, heard.qos), (&b"ON"[..], false, false, QoS::AtMostOnce));
    pump.says("plant/pump/state", "ON").await;
    watched.outcome(0, Outcome::Value(ON)).await;
}

async fn commands_nonstop(port: u16) {
    let mut pump = Device::connect(port, "pump", None).await;
    let driver = Plant::on(port).driver(&[(LEVEL, TagType::Float32)]);
    let mut watched = Watched::with_room_for(4096, &driver);
    watched.outcome(0, Outcome::Silent).await;
    let handle = driver.write_handle();
    let written = Arc::new(AtomicUsize::new(0));
    let mut writers = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let (target, written) = (handle.target(&address(COMMAND), TagType::Bool).unwrap(), Arc::clone(&written));
        writers.spawn(async move {
            loop {
                if target.write(ON, soon()).await == Execution::ReadBackFailed {
                    written.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
    }
    let mut level = 0;
    while level < 5 || written.load(Ordering::SeqCst) < 50 {
        level += 1;
        let said = Instant::now();
        pump.says("plant/level", &format!(r#"{{"level":{level}}}"#)).await;
        watched.outcome(0, number(f64::from(level))).await;
        assert!(said.elapsed() < Duration::from_secs(10), "commands held a value back for {:?}", said.elapsed());
    }
}

#[tokio::test]
async fn req_drv_008_nonstop_commands_hold_no_mqtt_value_back() {
    commands_nonstop(Broker::start().await.port).await;
}

#[tokio::test]
async fn req_drv_068_069_070_values_words_retained_messages_and_the_last_will_decide_the_quality() {
    values_and_quality(Broker::start().await.port).await;
}

#[tokio::test]
async fn req_drv_071_072_a_command_is_published_once_and_confirmed_only_by_what_the_device_says_after_it() {
    let broker = Broker::start().await;
    a_command(broker.port).await;
    let sent: Vec<_> = broker.published_on("plant/pump/set").iter().map(|p| (p.payload.clone(), p.qos, p.retain, p.dup)).collect();
    assert_eq!(sent, [("ON".into(), QoS::AtMostOnce, false, false)]);
}

#[tokio::test]
async fn req_drv_068_tags_on_one_topic_share_a_subscription_and_a_split_packet_is_put_together() {
    let broker = Broker::start().await;
    broker.sends_in_pieces();
    let mut watched = Plant::on(broker.port).watch(&[(LEVEL, TagType::Float32), ("mqtt://broker/plant/level?field=ph", TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    let mut device = Device::connect(broker.port, "level", None).await;
    let padding = "x".repeat(400);
    device.says("plant/level", &format!(r#"{{"pad":"{padding}","level":1.5,"ph":7}}"#)).await;
    watched.outcome(0, number(1.5)).await;
    watched.outcome(1, number(7.0)).await;
    assert_eq!(broker.subscribed(), ["plant/level"]);
}

#[tokio::test]
async fn req_drv_069_a_silent_device_is_bad_at_its_limit_whatever_the_scan_rate() {
    let broker = Broker::start().await;
    let plant = Plant { scan_rate: Duration::from_secs(3600), ..Plant::on(broker.port) };
    let mut watched = plant.watch(&[("mqtt://broker/plant/level?max_age=2s", TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    Device::connect(broker.port, "level", None).await.says("plant/level", "3").await;
    watched.outcome(0, number(3.0)).await;
    let heard = Instant::now();
    assert_eq!(watched.notice(TOPIC_SILENT).await, "topic=plant/level max_age=2s");
    watched.outcome(0, Outcome::Silent).await;
    assert!(heard.elapsed() < Duration::from_secs(4), "{:?}", heard.elapsed());
    assert!(watched.connection.health().online(), "the broker is fine");
}

#[tokio::test]
async fn req_drv_074_a_broker_that_stops_answering_is_found_out_and_connected_again() {
    let broker = Broker::start().await;
    let mut device = Device::connect(broker.port, "level", None).await;
    let plant = Plant { scan_rate: Duration::from_secs(3600), ..Plant::on(broker.port) };
    let mut watched = plant.watch(&[(LEVEL, TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    device.says("plant/level", r#"{"level":1}"#).await;
    watched.outcome(0, number(1.0)).await;
    broker.answers_pings(false);
    let started = Instant::now();
    assert_eq!(watched.notice(CONNECTION_LOST).await, "cause=\"the broker is silent for 11s\"");
    assert!(started.elapsed() < Duration::from_secs(13));
    watched.outcome(0, Outcome::Unreachable).await;
    broker.answers_pings(true);
    watched.outcome(0, Outcome::Silent).await;
    device.says("plant/level", r#"{"level":2}"#).await;
    watched.outcome(0, number(2.0)).await;
}

#[tokio::test]
async fn req_drv_071_a_command_the_broker_does_not_answer_is_unknown_and_never_sent_again() {
    let broker = Broker::start().await;
    let driver = Plant::on(broker.port).driver(&[(STATE, TagType::Bool)]);
    let target = driver.write_handle().target(&address(COMMAND), TagType::Bool).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    broker.answers_pings(false);
    let sent = Instant::now();
    let (execution, seen) = watched.while_writing(&*target, ON, soon()).await;
    assert_eq!(execution, Execution::Unknown);
    assert!(sent.elapsed() < Duration::from_secs(3), "known only after {:?}", sent.elapsed());
    broker.answers_pings(true);
    watched.outcome_after(&seen, 0, Outcome::Unreachable).await;
    watched.outcome(0, Outcome::Silent).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(broker.published_on("plant/pump/set").len(), 1);
}

#[tokio::test]
async fn req_drv_072_a_state_that_comes_before_the_broker_took_the_command_stays_in_doubt() {
    let broker = Broker::start().await;
    let mut pump = Device::connect(broker.port, "pump", None).await;
    pump.listens("plant/pump/set").await;
    let driver = Plant::on(broker.port).driver(&[(STATE, TagType::Bool)]);
    let state = address(STATE);
    let target = driver.write_handle().target_confirmed_by(&address(COMMAND), TagType::Bool, &[&state]).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    broker.answers_pings(false);
    let saying = async {
        pump.hears().await;
        pump.says("plant/pump/state", "ON").await;
    };
    let ((execution, seen), ()) = tokio::join!(watched.while_writing(&*target, ON, soon()), saying);
    assert_eq!(execution, Execution::Unknown);
    let said: Vec<&(usize, Outcome)> =
        seen.iter().filter_map(|e| if let Event::Reading { outcomes, .. } = e { Some(outcomes) } else { None }).flatten().collect();
    assert!(said.contains(&&(0, Outcome::Uncertain(ON))) && !said.contains(&&(0, Outcome::Value(ON))), "{said:?}");
}

#[tokio::test]
async fn req_drv_072_a_reader_that_is_slow_to_take_the_doubt_loses_nothing_and_the_command_waits_for_it() {
    let broker = Broker::start().await;
    let driver = Plant { scan_rate: Duration::from_secs(3600), ..Plant::on(broker.port) }.driver(&[(STATE, TagType::Bool)]);
    let state = address(STATE);
    let target = driver.write_handle().target_confirmed_by(&address(COMMAND), TagType::Bool, &[&state]).unwrap();
    let mut watched = Watched::with_room_for(1, &driver);
    watched.outcome(0, Outcome::Silent).await;
    Device::connect(broker.port, "pump", None).await.says("plant/pump/state", "ON").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let writing = tokio::spawn(async move { target.write(ON, soon()).await });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(broker.published_on("plant/pump/set").is_empty(), "the edge does not know of the doubt yet");
    watched.outcome(0, Outcome::Value(ON)).await;
    watched.outcome(0, Outcome::Uncertain(ON)).await;
    assert!(matches!(watched.event().await, Event::Checkpoint(_)));
    assert_eq!(writing.await.unwrap(), Execution::ReadBackFailed);
}

#[tokio::test]
async fn req_drv_071_nothing_of_a_command_is_left_to_leave_after_its_deadline() {
    let broker = Broker::start().await;
    let driver = Plant { timeout: Millis::from_secs(8), ..Plant::on(broker.port) }.driver(&[(STATE, TagType::Bool)]);
    let target = driver.write_handle().target(&address(COMMAND), TagType::Bool).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    broker.answers_pings(false);
    let sent = Instant::now();
    let (execution, seen) = watched.while_writing(&*target, ON, sent + Duration::from_millis(500)).await;
    assert_eq!(execution, Execution::Unknown);
    watched.outcome_after(&seen, 0, Outcome::Unreachable).await;
    assert!(sent.elapsed() < Duration::from_secs(3), "the connection lived on for {:?}", sent.elapsed());
}

#[tokio::test]
async fn req_drv_071_the_answer_to_an_earlier_ping_does_not_prove_that_a_command_arrived() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let late = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut bytes = [0; 512];
        assert_ne!(tcp.read(&mut bytes).await.unwrap(), 0);
        tcp.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        assert_ne!(tcp.read(&mut bytes).await.unwrap(), 0);
        tcp.write_all(&[0x90, 3, 0, 1, 0]).await.unwrap();
        let n = tcp.read(&mut bytes).await.unwrap();
        assert_eq!(&bytes[..n], [0xc0, 0], "the ping of the keep-alive");
        assert_ne!(tcp.read(&mut bytes).await.unwrap(), 0);
        tcp.write_all(&[0xd0, 0]).await.unwrap();
        tokio::time::sleep(PATIENCE).await;
    });
    let driver = Plant { timeout: Millis::from_secs(3), ..Plant::on(port) }.driver(&[(STATE, TagType::Bool)]);
    let target = driver.write_handle().target(&address(COMMAND), TagType::Bool).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    let connected = Instant::now();
    while connected.elapsed() < Duration::from_millis(10_300) {
        let _ = tokio::time::timeout(Duration::from_millis(50), watched.event()).await;
    }
    let (execution, _) = watched.while_writing(&*target, ON, soon()).await;
    assert_eq!(execution, Execution::Unknown);
    late.abort();
}

#[tokio::test]
async fn req_drv_033_a_command_while_the_broker_does_not_answer_the_connection_is_refused_at_once_and_never_published() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let plant = Plant { timeout: Millis::from_secs(5), ..Plant::on(listener.local_addr().unwrap().port()) };
    let driver = plant.driver(&[(STATE, TagType::Bool)]);
    let target = driver.write_handle().target(&address(COMMAND), TagType::Bool).unwrap();
    let _watched = Watched::over(&driver);
    let (_silent, _) = listener.accept().await.unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(1), target.write(ON, soon())).await;
    assert_eq!(answer.expect("the command is held for the connection"), Execution::Down);
}

#[tokio::test]
async fn req_drv_071_a_command_that_waits_past_its_deadline_is_not_published() {
    let broker = Broker::start().await;
    let driver = Plant::on(broker.port).driver(&[(STATE, TagType::Bool)]);
    let state = address(STATE);
    let target = driver.write_handle().target_confirmed_by(&address(COMMAND), TagType::Bool, &[&state]).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    Device::connect(broker.port, "pump", None).await.says("plant/pump/state", "ON").await;
    watched.outcome(0, Outcome::Value(ON)).await;
    let writing = tokio::spawn(async move { target.write(ON, Instant::now() + Duration::from_millis(300)).await });
    tokio::time::sleep(Duration::from_millis(600)).await;
    watched.outcome(0, Outcome::Uncertain(ON)).await;
    watched.outcome(0, Outcome::Value(ON)).await;
    assert_eq!(writing.await.unwrap(), Execution::Expired);
    assert!(broker.published_on("plant/pump/set").is_empty());
}

#[tokio::test]
async fn req_drv_073_only_the_pinned_certificate_and_the_right_password_connect() {
    let (broker, fingerprint) = Broker::sealed().await;
    let points = [(STATE, TagType::Bool)];
    let pinned = Fingerprint(fingerprint);
    Plant::sealed(broker.port, Some(pinned)).watch(&points).outcome(0, Outcome::Silent).await;
    let login = broker.connects()[0].login.clone().unwrap();
    assert_eq!((login.username.as_str(), login.password.as_str()), (USER, PASSWORD));
    let connected = broker.connects().len();
    let mut stranger = Plant::sealed(broker.port, Some(Fingerprint([7; 32]))).watch(&points);
    let detail = stranger.notice(SERVER_NOT_TRUSTED).await;
    assert!(detail.starts_with(&format!("sha256={pinned} cause=\"not the certificate named")), "{detail}");
    stranger.outcome(0, Outcome::Unreachable).await;
    let detail = Plant::sealed(broker.port, None).watch(&points).notice(SERVER_NOT_TRUSTED).await;
    assert!(detail.starts_with(&format!("sha256={pinned} cause=")), "a self-signed certificate is not a public one: {detail}");
    assert_eq!(broker.connects().len(), connected, "no password was sent to a broker that is not trusted");
    let wrong = Plant { alias: "wrong", ..Plant::sealed(broker.port, Some(pinned)) };
    assert_eq!(wrong.watch(&points).notice(CONNECTION_REFUSED).await, "step=login cause=\"wrong user or password\"");
    let missing = Plant { alias: "missing", ..Plant::sealed(broker.port, Some(pinned)) }.driver(&points);
    assert_eq!(missing.start(mpsc::channel(1).0).err().unwrap(), "IRON_MQTT_PASSWORD_MISSING is not set");
}

#[tokio::test]
async fn req_drv_074_another_client_with_the_same_id_is_named_and_not_fought() {
    let broker = Broker::start().await;
    let plant = Plant::on(broker.port);
    let settings = Settings { client_id: Some("scada".to_string()), ..plant.settings };
    let mut watched = Plant { settings, ..plant }.watch(&[(STATE, TagType::Bool)]);
    watched.outcome(0, Outcome::Silent).await;
    let _other = Device::connect(broker.port, "scada", None).await;
    let detail = watched.notice(CLOSED_BY_BROKER).await;
    assert_eq!(detail, "client_id=scada hint=\"if this repeats, another client connects with this client_id\"");
    watched.outcome(0, Outcome::Unreachable).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(broker.connects().len(), 2, "IRON waits before it comes back");
    watched.outcome(0, Outcome::Silent).await;
    let clean = broker.connects().iter().all(|c| c.clean_session);
    assert!(clean, "nothing is kept for IRON while it is away");
}

#[tokio::test]
async fn req_drv_074_a_topic_the_broker_forbids_is_bad_and_named_while_others_are_read() {
    let broker = Broker::start().await;
    let forbidden = format!("mqtt://broker/{FORBIDDEN}");
    let mut watched = Plant::on(broker.port).watch(&[(&forbidden, TagType::Float32), (LEVEL, TagType::Float32)]);
    assert!(watched.notice(SUBSCRIPTION_REFUSED).await.starts_with("topic=secret/topic hint="));
    watched.outcome(0, Outcome::Refused).await;
    Device::connect(broker.port, "level", None).await.says("plant/level", r#"{"level":1}"#).await;
    watched.outcome(1, number(1.0)).await;
}

#[tokio::test]
async fn req_drv_074_a_flood_on_one_topic_delays_neither_a_command_nor_another_tag_and_ends_with_the_newest_value() {
    let broker = Broker::start().await;
    let driver = Plant::on(broker.port).driver(&[("mqtt://broker/plant/flood", TagType::Float64), (LEVEL, TagType::Float32)]);
    let target = driver.write_handle().target(&address(COMMAND), TagType::Bool).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, Outcome::Silent).await;
    let mut noisy = Device::connect(broker.port, "noisy", None).await;
    let mut quiet = Device::connect(broker.port, "quiet", None).await;
    let flooding = tokio::spawn(async move {
        for n in 1..=50_000 {
            noisy.says("plant/flood", &n.to_string()).await;
        }
        noisy
    });
    watched
        .until("flood", |e| matches!(e, Event::Reading { outcomes, .. } if matches!(outcomes[0], (0, Outcome::Value(_)))).then_some(()))
        .await;
    quiet.says("plant/level", r#"{"level":9}"#).await;
    let (execution, seen) = watched.while_writing(&*target, ON, soon()).await;
    assert_eq!(execution, Execution::ReadBackFailed);
    watched.outcome_after(&seen, 1, number(9.0)).await;
    watched.outcome_after(&seen, 0, number(50_000.0)).await;
    let _noisy = flooding.await.unwrap();
    assert!(watched.connection.health().online());
}

#[tokio::test]
async fn req_drv_068_a_packet_larger_than_the_limit_ends_the_connection_with_its_cause() {
    let broker = Broker::start().await;
    let mut watched = Plant::on(broker.port).watch(&[(LEVEL, TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    let huge = "x".repeat(iron_drivers::mqtt::LARGEST_PACKET + 1);
    Device::connect(broker.port, "level", None).await.says("plant/level", &huge).await;
    let detail = watched.notice(CONNECTION_LOST).await;
    assert!(detail.contains("payload size limit exceeded"), "{detail}");
    watched.outcome(0, Outcome::Silent).await;
}

#[tokio::test]
async fn req_drv_074_a_broker_thrown_out_session_is_subscribed_again() {
    let broker = Broker::start().await;
    let mut watched = Plant::on(broker.port).watch(&[(LEVEL, TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    broker.throw_out_everyone();
    watched.outcome(0, Outcome::Unreachable).await;
    watched.outcome(0, Outcome::Silent).await;
    Device::connect(broker.port, "level", None).await.says("plant/level", r#"{"level":1}"#).await;
    watched.outcome(0, number(1.0)).await;
}

pub struct Mosquitto {
    pub port: u16,
    pub process: tokio::process::Child,
}

impl Mosquitto {
    pub async fn start(program: &std::ffi::OsStr, port: u16) -> Mosquitto {
        let process = tokio::process::Command::new(program).arg("-p").arg(port.to_string()).kill_on_drop(true).spawn().unwrap();
        for _ in 0..200 {
            if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_ok() {
                return Mosquitto { port, process };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("mosquitto did not listen on {port}");
    }
}

#[tokio::test]
async fn req_drv_008_068_069_070_071_072_074_interoperate_with_mosquitto() {
    let Some(program) = std::env::var_os(MOSQUITTO_ENV) else {
        eprintln!("skipped: set {MOSQUITTO_ENV} to the mosquitto program to run this test");
        return;
    };
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let mut mosquitto = Mosquitto::start(&program, port).await;
    a_command(mosquitto.port).await;
    values_and_quality(mosquitto.port).await;
    commands_nonstop(mosquitto.port).await;
    let mut watched = Plant::on(port).watch(&[(LEVEL, TagType::Float32)]);
    watched.outcome(0, Outcome::Silent).await;
    mosquitto.process.kill().await.unwrap();
    watched.outcome(0, Outcome::Unreachable).await;
    let _restarted = Mosquitto::start(&program, port).await;
    watched.outcome(0, Outcome::Silent).await;
}
