#[allow(dead_code)]
mod servers;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use iron_config::model::Connection as Declared;
use iron_config::protocol::opcua::{self, Fingerprint, Security, Settings};
use iron_config::protocol::{self, Protocol};
use iron_domain::command::{DeviceRefusal, Execution};
use iron_domain::path::Alias;
use iron_domain::poll::Outcome;
use iron_domain::{TagType, Value};
use iron_drivers::backoff::Backoff;
use iron_drivers::opcua::{
    OpcuaDriver, CONNECTION_LOST, CONNECTION_REFUSED, NODE_STATUS, NO_ENDPOINT, SERVER_NOT_TRUSTED, SUBSCRIPTION_DEAD,
};
use iron_drivers::{Connection, Driver, Event, Point, Site};
use iron_testkit::dir::TempDir;
use iron_testkit::port::free_port;
use opcua_types::StatusCode;
use servers::{start, Kind, Relay, SourceClock, PASSWORD, USER};
use tokio::sync::mpsc;
use tokio::time::Instant;

const ASYNCUA_ENV: &str = "IRON_ASYNCUA_PYTHON";
const PATIENCE: Duration = Duration::from_secs(60);

fn identity_dir() -> &'static Path {
    static DIR: OnceLock<TempDir> = OnceLock::new();
    DIR.get_or_init(|| TempDir::new("opcua-client")).path()
}

fn password(name: &str) -> Option<String> {
    match name {
        "IRON_OPCUA_PASSWORD_PLC" => Some(PASSWORD.to_string()),
        "IRON_OPCUA_PASSWORD_WRONG" => Some("a wrong password".to_string()),
        _ => None,
    }
}

fn address(node: &str) -> protocol::Address {
    Protocol::of_scheme("opcua").unwrap().parse(&format!("opcua://plc/ns=2;s={node}")).unwrap()
}

struct Plc {
    alias: &'static str,
    connection: Declared,
    settings: Settings,
    scan_rate: Duration,
}

impl Plc {
    fn open(port: u16) -> Plc {
        let settings = Settings {
            host: "127.0.0.1".to_string(),
            port,
            path: "iron/test".to_string(),
            security: Security::None,
            server_certificate: None,
            user: None,
        };
        let connection = Declared { timeout: iron_domain::time::Millis::from_secs(2), ..opcua::literal("127.0.0.1") };
        Plc { alias: "plc", connection, settings, scan_rate: Duration::from_millis(500) }
    }

    fn sealed(port: u16, security: Security, certificate: Fingerprint, user: Option<&str>) -> Plc {
        let plc = Plc::open(port);
        let settings = Settings { security, server_certificate: Some(certificate), user: user.map(str::to_string), ..plc.settings };
        Plc { settings, ..plc }
    }

    fn driver(&self, points: &[(&str, TagType)]) -> OpcuaDriver {
        let points: Vec<Point> = points.iter().map(|&(node, ty)| Point { address: address(node), ty, scan_rate: self.scan_rate }).collect();
        let site = Site { data_dir: identity_dir().to_path_buf(), secret: password };
        let backoff = Backoff::new(Duration::from_millis(100), Duration::from_millis(500), 1);
        OpcuaDriver::new(&Alias::parse(self.alias).unwrap(), &self.connection, &self.settings, &points, &site).with_backoff(backoff)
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
    fn over(driver: &OpcuaDriver) -> Watched {
        static ONE_IDENTITY_IS_MADE: Mutex<()> = Mutex::new(());
        let _made = ONE_IDENTITY_IS_MADE.lock();
        let (sender, events) = mpsc::channel(4096);
        Watched { connection: driver.start(sender).unwrap(), events }
    }

    async fn until<T>(&mut self, what: &str, found: impl Fn(&Event) -> Option<T>) -> T {
        let mut last = None;
        let searching = async {
            loop {
                let event = self.events.recv().await.expect("the driver stopped");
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

    async fn notice(&mut self, wanted: &'static str) -> String {
        self.until(wanted, |e| match e {
            Event::Notice { what, detail, .. } if *what == wanted => Some(detail.clone()),
            _ => None,
        })
        .await
    }

    async fn above(&mut self, point: usize, floor: f64) -> f64 {
        self.until("higher number", |e| match e {
            Event::Reading { outcomes, .. } => outcomes.iter().find_map(|&(i, o)| match o {
                Outcome::Value(Value::Number(n)) if i == point && n > floor => Some(n),
                _ => None,
            }),
            _ => None,
        })
        .await
    }
}

fn soon() -> Instant {
    Instant::now() + PATIENCE
}

fn number(n: f64) -> Outcome {
    Outcome::Value(Value::Number(n))
}

async fn values_and_status_codes(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-values");
    let server = start(kind, dir.path(), free_port()).await;
    let nodes = [
        ("Steady", TagType::Int16),
        ("Level", TagType::Float64),
        ("Faulty", TagType::Int16),
        ("Doubtful", TagType::Int16),
        ("Missing", TagType::Int16),
        ("Name", TagType::Int16),
    ];
    let mut watched = Plc::open(server.port).watch(&nodes);
    let first = watched.above(1, 0.0).await;
    watched.above(1, first).await;
    assert!(watched.connection.health().online());
    for (point, wanted) in [
        (0, number(42.0)),
        (0, number(42.0)),
        (2, Outcome::Refused),
        (3, Outcome::Uncertain(Value::Number(5.0))),
        (4, Outcome::Refused),
        (5, Outcome::Undecodable),
    ] {
        watched.outcome(point, wanted).await;
    }
    drop(watched);
    let mut watched = Plc::open(server.port).watch(&nodes[4..5]);
    assert_eq!(watched.notice(NODE_STATUS).await, "node=\"ns=2;s=Missing\" status=BadNodeIdUnknown");
    drop(watched);
    server.stop().await;
}

async fn a_silent_server_is_a_dead_subscription(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-dead");
    let server = start(kind, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    let mut watched = Plc::open(relay.port).watch(&[("Steady", TagType::Int16)]);
    watched.outcome(0, number(42.0)).await;
    relay.freeze(true);
    let detail = watched.notice(SUBSCRIPTION_DEAD).await;
    assert_eq!(detail, "silent_for=13s");
    watched.outcome(0, Outcome::Unreachable).await;
    relay.freeze(false);
    watched.outcome(0, number(42.0)).await;
    drop(watched);
    server.stop().await;
}

async fn a_restarted_server_is_subscribed_again(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-restart");
    let port = free_port();
    let server = start(kind, dir.path(), port).await;
    let mut watched = Plc::open(port).watch(&[("Level", TagType::Float64)]);
    watched.above(0, 0.0).await;
    server.stop().await;
    watched.outcome(0, Outcome::Unreachable).await;
    assert!(!watched.connection.health().online());
    let server = start(kind, dir.path(), port).await;
    let first = watched.above(0, 0.0).await;
    watched.above(0, first).await;
    drop(watched);
    server.stop().await;
}

async fn security(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-security");
    let server = start(kind, dir.path(), free_port()).await;
    let steady = [("Steady", TagType::Int16)];
    for security in [Security::Basic256Sha256, Security::Aes128Sha256RsaOaep, Security::Aes256Sha256RsaPss] {
        let plc = Plc::sealed(server.port, security, server.certificate, Some(USER));
        plc.watch(&steady).outcome(0, number(42.0)).await;
    }
    let stranger = Fingerprint([7; 32]);
    let mut watched = Plc::sealed(server.port, Security::Basic256Sha256, stranger, Some(USER)).watch(&steady);
    assert_eq!(watched.notice(SERVER_NOT_TRUSTED).await, format!("sha256={}", server.certificate));
    watched.outcome(0, Outcome::Unreachable).await;
    let mut unpinned = Plc::sealed(server.port, Security::Basic256Sha256, stranger, Some(USER));
    unpinned.settings.server_certificate = None;
    assert_eq!(unpinned.watch(&steady).notice(SERVER_NOT_TRUSTED).await, format!("sha256={}", server.certificate));

    let wrong = Plc { alias: "wrong", ..Plc::sealed(server.port, Security::Basic256Sha256, server.certificate, Some(USER)) };
    let detail = wrong.watch(&steady).notice(CONNECTION_REFUSED).await;
    assert!(detail.starts_with("status=Bad") && detail.contains("client.der"), "{detail}");
    server.stop().await;
}

async fn commands(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-write");
    let server = start(kind, dir.path(), free_port()).await;
    let driver = Plc::sealed(server.port, Security::Basic256Sha256, server.certificate, Some(USER)).driver(&[("Setpoint", TagType::Int16)]);
    let writes = driver.write_handle();
    let target = |node: &str, ty: TagType| writes.target(&address(node), ty).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, number(1.0)).await;
    let seventeen = Value::Number(17.0);
    let written = target("Setpoint", TagType::Int16).write(seventeen, soon()).await;
    assert_eq!(written, Execution::ReadBack { observed: seventeen, matches: true });
    watched.outcome(0, number(17.0)).await;
    assert_eq!(target("Setpoint", TagType::Float64).write(seventeen, soon()).await, Execution::Refused(DeviceRefusal::TypeMismatch));
    assert_eq!(target("Missing", TagType::Int16).write(seventeen, soon()).await, Execution::Refused(DeviceRefusal::NodeIdUnknown));
    let read_only = target("ReadOnly", TagType::Int16).write(seventeen, soon()).await;
    assert!(matches!(read_only, Execution::Refused(DeviceRefusal::NotWritable | DeviceRefusal::UserAccessDenied)), "{read_only:?}");
    server.stop().await;
    watched.outcome(0, Outcome::Unreachable).await;
    assert_eq!(target("Setpoint", TagType::Int16).write(seventeen, soon()).await, Execution::Down);
}

#[tokio::test]
async fn req_drv_040_047_a_subscription_delivers_values_and_the_quality_of_each_status_code() {
    values_and_status_codes(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_012_a_silent_server_is_a_dead_subscription_and_is_subscribed_again() {
    a_silent_server_is_a_dead_subscription(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_049_a_restarted_server_is_connected_and_subscribed_again() {
    a_restarted_server_is_subscribed_again(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_044_046_only_the_pinned_certificate_and_the_right_password_connect() {
    security(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_048_a_command_is_written_once_and_read_back() {
    commands(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_033_a_command_while_the_server_does_not_answer_the_connection_is_refused_at_once_and_never_written() {
    let dir = TempDir::new("opcua-late");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    relay.freeze(true);
    let driver = Plc::sealed(relay.port, Security::Basic256Sha256, server.certificate, Some(USER)).driver(&[("Setpoint", TagType::Int16)]);
    let setpoint = driver.write_handle().target(&address("Setpoint"), TagType::Int16).unwrap();
    let mut watched = Watched::over(&driver);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let answer = tokio::time::timeout(Duration::from_secs(1), setpoint.write(Value::Number(17.0), soon())).await;
    relay.freeze(false);
    watched.outcome(0, number(1.0)).await;
    assert_eq!(answer.expect("the command is held for the connection"), Execution::Down);
    server.stop().await;
}

#[tokio::test]
async fn req_drv_033_a_write_nobody_answers_is_unknown_and_the_connection_is_opened_again() {
    let dir = TempDir::new("opcua-unanswered");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    let driver = Plc::sealed(relay.port, Security::Basic256Sha256, server.certificate, Some(USER)).driver(&[("Setpoint", TagType::Int16)]);
    let setpoint = driver.write_handle().target(&address("Setpoint"), TagType::Int16).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(0, number(1.0)).await;
    relay.freeze(true);
    assert_eq!(setpoint.write(Value::Number(17.0), soon()).await, Execution::Unknown);
    let closed = Instant::now();
    assert_eq!(watched.notice(CONNECTION_LOST).await, "cause=\"a write was not answered\"");
    assert!(closed.elapsed() < Duration::from_secs(4), "closed for the write, not for the silence that follows");
    relay.freeze(false);
    watched.outcome(0, Outcome::Unreachable).await;
    watched
        .until("value after the connection is open again", |e| {
            matches!(e, Event::Reading { outcomes, .. } if matches!(outcomes[0].1, Outcome::Value(_))).then_some(())
        })
        .await;
    server.stop().await;
}

#[tokio::test]
async fn req_drv_081_an_opc_ua_connection_that_is_given_up_is_reset_so_no_command_leaves_later() {
    let dir = TempDir::new("opcua-reset");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    let mut watched = Plc::open(relay.port).watch(&[("Steady", TagType::Int16)]);
    watched.outcome(0, number(42.0)).await;
    drop(watched);
    assert!(relay.reset_by_the_client().await, "a graceful close would leave the kernel resending what was not received");
    server.stop().await;
}

async fn a_held_value_is_offered_again_as_unchanged_and_read_again_on_demand(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-again");
    let server = start(kind, dir.path(), free_port()).await;
    let plc = Plc::sealed(server.port, Security::Basic256Sha256, server.certificate, Some(USER));
    let driver = plc.driver(&[("Setpoint", TagType::Int16)]);
    let mut watched = Watched::over(&driver);
    watched.outcome(0, number(1.0)).await;
    let offered = |e: &Event| match e {
        Event::Reading { sampled: None, outcomes, .. } => Some(outcomes.clone()),
        _ => None,
    };
    for _ in 0..3 {
        assert_eq!(watched.until("held value", offered).await, [(0, number(1.0))]);
    }
    let read_again = driver.write_handle().read_again(&address("Setpoint")).expect("a subscribed value can be read again");
    let asked = Instant::now();
    read_again();
    let read = |e: &Event| match e {
        Event::Reading { sampled: Some(at), outcomes, .. } if *at >= asked => Some(outcomes.clone()),
        _ => None,
    };
    let outcomes = watched.until("value read after it was asked for", read).await;
    assert_eq!(outcomes, [(0, number(1.0))]);
    server.stop().await;
}

#[tokio::test]
async fn req_cmd_033_an_opc_ua_value_is_offered_again_as_unchanged_and_read_again_on_demand() {
    a_held_value_is_offered_again_as_unchanged_and_read_again_on_demand(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_cmd_033_a_changed_feedback_node_is_read_as_of_the_request_and_many_changes_do_not_pile_up_reads() {
    let dir = TempDir::new("opcua-changes");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let delay = Duration::from_millis(100);
    let relay = Relay::answering_after(delay, server.port).await;
    let driver = Plc::open(relay.port).driver(&[("Steady", TagType::Int16), ("Level", TagType::Float64)]);
    let read_again = driver.write_handle().read_again(&address("Steady")).unwrap();
    let mut watched = Watched::over(&driver);
    let sent = |e: &Event| if let Event::Reading { sampled, .. } = e { *sampled } else { None };
    let first = watched.until("the first read", sent).await;
    assert!(first.elapsed() >= delay, "the first read is as old as its request");
    let held =
        |e: &Event| matches!(e, Event::Reading { sampled: None, outcomes, .. } if outcomes.contains(&(0, number(42.0)))).then_some(());
    watched.until("held value", held).await;
    let level_is_only_notified =
        |e: &Event| matches!(e, Event::Reading { sampled: None, outcomes, .. } if outcomes[0].0 == 1).then_some(());
    watched.until("a change of a node that is no feedback", level_is_only_notified).await;
    while watched.events.try_recv().is_ok() {}
    read_again();
    let read = watched.until("the read asked for", sent).await;
    assert!(read.elapsed() >= delay, "a read is as old as its request");
    let (mut changes, mut reads) = (0, 0);
    for value in 100..130 {
        server.set("Steady", value, SourceClock::AheadBySeconds(0));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let last = Outcome::Value(Value::Number(129.0));
    let read = tokio::time::timeout(PATIENCE, async {
        loop {
            let Some(Event::Reading { sampled, outcomes, .. }) = watched.events.recv().await else { continue };
            assert!(sampled.is_none() || outcomes[0].0 == 0, "only the feedback node is read again: {outcomes:?}");
            if outcomes[0].0 == 0 {
                changes += usize::from(sampled.is_none());
                reads += usize::from(sampled.is_some());
            }
            if sampled.is_some() && outcomes == [(0, last)] {
                return;
            }
        }
    });
    read.await.expect("the last change is read");
    assert!((1..=changes).contains(&reads), "{reads} reads for {changes} notifications");
    server.stop().await;
}

fn read_of(event: &Event, point: usize, wanted: f64) -> Option<Instant> {
    match event {
        Event::Reading { sampled, outcomes, .. } if outcomes[..] == [(point, number(wanted))] => *sampled,
        _ => None,
    }
}

#[tokio::test]
async fn req_drv_040_a_node_whose_last_read_is_not_its_last_notified_value_is_read_until_they_agree() {
    let dir = TempDir::new("opcua-agree");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let driver = Plc::open(server.port).driver(&[("Steady", TagType::Int16)]);
    let read_again = driver.write_handle().read_again(&address("Steady")).unwrap();
    let mut watched = Watched::over(&driver);
    let held = |e: &Event| matches!(e, Event::Reading { sampled: None, .. }).then_some(());
    watched.until("held value", held).await;
    let asked = Instant::now();
    read_again();
    watched.until("the last read before the change", |e| read_of(e, 0, 42.0).filter(|&sent| sent >= asked)).await;
    server.set_between_samples("Steady", 43);
    read_again();
    watched.until("a value the server never samples", |e| read_of(e, 0, 43.0)).await;
    server.set_between_samples("Steady", 42);
    watched.until("the value the server saw no change from", |e| read_of(e, 0, 42.0)).await;
    let quiet = Instant::now() + Duration::from_secs(2);
    while let Ok(event) = tokio::time::timeout_at(quiet, watched.events.recv()).await {
        assert!(!matches!(event, Some(Event::Reading { sampled: Some(_), .. })), "nothing is read once both agree: {event:?}");
    }
    server.set_between_samples("Steady", 44);
    read_again();
    watched.until("a value newer than the notification on its way", |e| read_of(e, 0, 44.0)).await;
    server.deliver_late("Steady", 41, SourceClock::AheadBySeconds(0));
    watched.outcome(0, number(41.0)).await;
    for _ in 0..2 {
        watched.until("the newer value again and again", |e| read_of(e, 0, 44.0)).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn req_drv_040_a_feedback_node_that_never_rests_starves_no_other_node_of_a_slow_server() {
    let dir = TempDir::new("opcua-noisy");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let relay = Relay::answering_after(Duration::from_millis(150), server.port).await;
    let plc = Plc { scan_rate: Duration::from_millis(100), ..Plc::open(relay.port) };
    let driver = plc.driver(&[("Level", TagType::Float64), ("Steady", TagType::Int16)]);
    let _read_again = driver.write_handle().read_again(&address("Level")).unwrap();
    let mut watched = Watched::over(&driver);
    watched.outcome(1, number(42.0)).await;
    let end = Instant::now() + Duration::from_secs(6);
    let (mut offered, mut reads) = (0, 0);
    while let Ok(event) = tokio::time::timeout_at(end, watched.events.recv()).await {
        let Some(Event::Reading { sampled, outcomes, .. }) = event else { continue };
        offered += usize::from(sampled.is_none() && outcomes.contains(&(1, number(42.0))));
        reads += usize::from(sampled.is_some() && outcomes[0].0 == 0);
    }
    assert!(offered >= 15, "an unchanged neighbour was offered {offered} times in 6 s");
    assert!(reads >= 5, "the noisy node itself was read {reads} times in 6 s");
    server.stop().await;
}

async fn commands_nonstop(kind: &Kind<'_>) {
    let dir = TempDir::new("opcua-nonstop");
    let server = start(kind, dir.path(), free_port()).await;
    let plc = Plc::sealed(server.port, Security::Basic256Sha256, server.certificate, Some(USER));
    let driver = plc.driver(&[("Level", TagType::Float64)]);
    let mut watched = Watched::over(&driver);
    let mut last = watched.above(0, 0.0).await;
    let handle = driver.write_handle();
    let written = Arc::new(AtomicUsize::new(0));
    let mut writers = tokio::task::JoinSet::new();
    for n in 0..8 {
        let (target, written) = (handle.target(&address("Setpoint"), TagType::Int16).unwrap(), Arc::clone(&written));
        writers.spawn(async move {
            loop {
                if matches!(target.write(Value::Number(f64::from(n)), soon()).await, Execution::ReadBack { .. }) {
                    written.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
    }
    let mut values = 0;
    while values < 5 || written.load(Ordering::SeqCst) < 20 {
        values += 1;
        let asked = Instant::now();
        last = watched.above(0, last).await;
        assert!(asked.elapsed() < Duration::from_secs(10), "commands stopped the values for {:?}", asked.elapsed());
    }
    drop(writers);
    server.stop().await;
}

#[tokio::test]
async fn req_drv_008_nonstop_commands_stop_no_opc_ua_value() {
    commands_nonstop(&Kind::InProcess).await;
}

#[tokio::test]
async fn req_drv_047_a_node_that_disappears_while_monitored_is_asked_for_again() {
    let dir = TempDir::new("opcua-gone");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let delay = Duration::from_millis(100);
    let relay = Relay::answering_after(delay, server.port).await;
    let driver = Plc::open(relay.port).driver(&[("Steady", TagType::Int16)]).asking_again_every(Duration::from_secs(1));
    let mut watched = Watched::over(&driver);
    watched.outcome(0, number(42.0)).await;
    server.remove("Steady");
    watched.outcome(0, Outcome::Refused).await;
    server.put_back("Steady", 43);
    let read = watched.until("the node that is back", |e| read_of(e, 0, 43.0)).await;
    assert!(read.elapsed() >= delay, "the read of a node that is back is as old as its request");
    server.stop().await;
}

#[tokio::test]
async fn req_drv_025_a_server_that_refuses_the_subscription_never_counts_as_answered_so_attempts_slow_down() {
    let dir = TempDir::new("opcua-refuses");
    let server = start(&Kind::WithoutSubscriptions, dir.path(), free_port()).await;
    let backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(60), 1);
    let mut watched = Watched::over(&Plc::open(server.port).driver(&[("Steady", TagType::Int16)]).with_backoff(backoff));
    assert_eq!(watched.notice(CONNECTION_REFUSED).await, "status=BadTooManySubscriptions");
    tokio::time::sleep(Duration::from_secs(8)).await;
    let mut attempts = 1;
    while let Ok(event) = watched.events.try_recv() {
        attempts += usize::from(matches!(event, Event::Notice { what: CONNECTION_REFUSED, .. }));
    }
    assert!((3..=9).contains(&attempts), "{attempts} attempts in 8 s");
    assert!(!watched.connection.health().online());
    server.stop().await;
}

#[tokio::test]
async fn req_drv_012_a_slow_scan_rate_delays_neither_the_first_value_nor_the_verdict_on_a_silent_server() {
    let dir = TempDir::new("opcua-slow");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    let mut watched = Plc { scan_rate: Duration::from_secs(3600), ..Plc::open(relay.port) }.watch(&[("Steady", TagType::Int16)]);
    let started = Instant::now();
    watched.outcome(0, number(42.0)).await;
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    relay.freeze(true);
    assert_eq!(watched.notice(SUBSCRIPTION_DEAD).await, "silent_for=14s");
    watched.outcome(0, Outcome::Unreachable).await;
    server.stop().await;
}

#[tokio::test]
async fn req_drv_044_an_endpoint_the_server_does_not_offer_is_named_with_what_it_does_offer() {
    let dir = TempDir::new("opcua-offers");
    let server = start(&Kind::InProcess, dir.path(), free_port()).await;
    let mut plc = Plc::open(server.port);
    plc.settings.user = Some(USER.to_string());
    let detail = plc.watch(&[("Steady", TagType::Int16)]).notice(NO_ENDPOINT).await;
    assert!(detail.starts_with("wanted=none/None/user offered="), "{detail}");
    assert!(detail.contains("None/None/anonymous") && detail.contains("Basic256Sha256/SignAndEncrypt/anonymous+user"), "{detail}");
    server.stop().await;
}

#[tokio::test]
async fn req_drv_041_a_point_of_another_protocol_is_refused_never_dropped() {
    let alias = Alias::parse("plc").unwrap();
    let site = Site { data_dir: identity_dir().to_path_buf(), secret: password };
    let start = |connection: &Declared, address| {
        let point = Point { address, ty: TagType::Bool, scan_rate: Duration::from_secs(1) };
        iron_drivers::open(&alias, connection, &[point], &site).start(mpsc::channel(1).0).err().unwrap()
    };
    let refusal = start(&Protocol::Modbus.literal("127.0.0.1"), address("Level"));
    assert!(refusal.ends_with("is not a modbus:// address"), "{refusal}");
    let foreign = Protocol::Modbus.parse("modbus://plc/coil/1").unwrap();
    assert_eq!(start(&Plc::open(9).connection, foreign), "not an opcua:// address");
}

#[cfg(unix)]
#[test]
fn req_drv_044_the_client_key_is_readable_by_its_owner_only_and_a_broken_pair_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("opcua-identity");
    let own = dir.join(iron_drivers::opcua::DIRECTORY);
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join(iron_drivers::opcua::CERTIFICATE_FILE), "not a certificate").unwrap();
    let error = iron_drivers::opcua::load_or_create(dir.path()).err().unwrap();
    assert!(error.contains("client.der") && error.contains("restore the pair or remove both files"), "{error}");
    std::fs::remove_dir_all(&own).unwrap();
    iron_drivers::opcua::load_or_create(dir.path()).unwrap();
    let mode = std::fs::metadata(own.join(iron_drivers::opcua::KEY_FILE)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test]
async fn req_drv_008_012_044_047_048_049_interoperate_with_asyncua() {
    let Some(python) = std::env::var_os(ASYNCUA_ENV).map(PathBuf::from) else {
        eprintln!("skipped: set {ASYNCUA_ENV} to a Python with asyncua installed to run this test");
        return;
    };
    let kind = Kind::Asyncua(&python);
    values_and_status_codes(&kind).await;
    a_restarted_server_is_subscribed_again(&kind).await;
    security(&kind).await;
    commands(&kind).await;
    a_held_value_is_offered_again_as_unchanged_and_read_again_on_demand(&kind).await;
    commands_nonstop(&kind).await;
    a_silent_server_is_a_dead_subscription(&kind).await;
}

#[tokio::test]
async fn req_drv_047_a_node_the_server_will_not_monitor_is_read_every_scan() {
    let dir = TempDir::new("opcua-limit");
    let server = start(&Kind::MonitoringOneNode, dir.path(), free_port()).await;
    let mut watched = Plc::open(server.port).watch(&[("Setpoint", TagType::Int16), ("Steady", TagType::Int16)]);
    let wanted = "node=\"ns=2;s=Steady\" status=BadTooManyMonitoredItems read_every_scan=true";
    let said = |e: &Event| matches!(e, Event::Notice { what: NODE_STATUS, detail, .. } if detail == wanted).then_some(());
    watched.until("the reason the node is read", said).await;
    for value in [42, 43, 42] {
        server.set_status_between_samples("Steady", value, StatusCode::BadSensorFailure);
        watched.outcome(1, Outcome::Refused).await;
        server.set_between_samples("Steady", value);
        let healed = Instant::now();
        watched.until("the value as it is now", |e| read_of(e, 1, f64::from(value))).await;
        assert!(healed.elapsed() < Duration::from_secs(10), "a bad status does not end the reading: {:?}", healed.elapsed());
    }
    server.stop().await;
}

#[tokio::test]
async fn req_drv_012_a_server_that_may_stay_silent_for_minutes_hides_neither_a_change_nor_its_own_end() {
    let dir = TempDir::new("opcua-rarely");
    let server = start(&Kind::PublishingRarely, dir.path(), free_port()).await;
    let relay = Relay::to(server.port).await;
    let mut watched = Plc::open(relay.port).watch(&[("Setpoint", TagType::Int16), ("Steady", TagType::Int16)]);
    watched.outcome(1, number(42.0)).await;
    server.set_between_samples("Steady", 43);
    let changed = Instant::now();
    let followed = |e: &Event| match e {
        Event::Notice { what, detail, .. } => panic!("{what} {detail}"),
        _ => read_of(e, 1, 43.0),
    };
    watched.until("the change the subscription never told", followed).await;
    assert!(changed.elapsed() < Duration::from_secs(15), "{:?}", changed.elapsed());
    relay.freeze(true);
    let frozen = Instant::now();
    assert_eq!(watched.notice(CONNECTION_LOST).await, "status=BadTimeout");
    assert!(frozen.elapsed() < Duration::from_secs(15), "{:?}", frozen.elapsed());
    watched.outcome(1, Outcome::Unreachable).await;
    server.stop().await;
}
