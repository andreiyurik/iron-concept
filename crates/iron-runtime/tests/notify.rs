mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{current, eventually, fixture, get, now_ms, Fixture, NOTIFICATIONS, NOTIFY_TAGS};
use iron_notify::{Channel, Outcome, Timeouts};
use iron_runtime::{ChannelFactory, Error, Options, Secret, Site, DELIVERY_ALARM, NOTIFY_FILE};
use iron_testkit::telegram::{FakeTelegram, Reply, Request};
use serde_json::Value;

const TOKEN: &str = "123456789:AAH-runtime-test-TOKEN_value";
const FAILING: &str = "_iron.server.notify.telegram.failing";
const QUEUED: &str = "_iron.server.notify.telegram.queued";
const SETTLE: Duration = Duration::from_millis(1_500);

fn site_files() -> Fixture {
    fixture("notify", &[("config/tags/plant.yaml", NOTIFY_TAGS), ("config/notifications.yaml", NOTIFICATIONS)])
}

fn options(f: &Fixture, bot: &FakeTelegram) -> Options {
    let mut o = common::options(f);
    o.notify.telegram_token = Secret::new(TOKEN);
    o.notify.ping_url = None;
    o.notify.telegram_api = bot.base();
    o.notify.proxy_from_env = false;
    o.notify.timeouts = Timeouts { connect: Duration::from_secs(60), total: Duration::from_secs(60) };
    o.notify.settings.failing_alarm_after = iron_testkit::time::ms(1_500);
    o
}

fn failing_bot() -> FakeTelegram {
    let bot = FakeTelegram::start();
    for _ in 0..1_000 {
        bot.reply(Reply::Status(500, r#"{"ok":false,"error_code":500,"description":"Internal Server Error"}"#.into()));
    }
    bot
}

fn activations(requests: &[Request]) -> usize {
    requests.iter().map(|r| r.text().matches("P1 ACTIVE</b>").count()).sum()
}

async fn delivery_alarm(address: SocketAddr) -> Option<Value> {
    let listed = get(address, "/api/v1/alarms").await.json();
    listed["alarms"].as_array()?.iter().find(|a| a["tag"] == FAILING && a["alarm"] == DELIVERY_ALARM).cloned()
}

async fn tag_is(address: SocketAddr, tag: &str, value: Value) {
    eventually(&format!("{tag} = {value}"), || {
        let value = value.clone();
        async move { (current(address, tag).await["value"] == value).then_some(()) }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_025_026_an_alarm_raised_from_a_sim_tag_reaches_the_bot_and_the_health_tags_are_published() {
    let f = site_files();
    let bot = FakeTelegram::start();
    let site = iron_runtime::start(options(&f, &bot)).await.unwrap();
    let a = site.address;
    assert!(site.notifying.as_deref().is_some_and(|s| s.contains("telegram") && s.contains("1 recipient")), "{:?}", site.notifying);
    let sent = eventually("the alarm message at the bot", || async {
        let requests = bot.take();
        requests.into_iter().find(|r| r.text().contains("plant.level") && r.text().contains("P1 ACTIVE"))
    })
    .await;
    assert_eq!(sent.path, format!("/bot{TOKEN}/sendMessage"));
    assert_eq!(sent.chat(), "42");
    assert!(sent.text().contains("Level high"), "{}", sent.text());
    tag_is(a, QUEUED, Value::from(0.0)).await;
    tag_is(a, FAILING, Value::Bool(false)).await;
    let history = get(a, &format!("/api/v1/history?tag={FAILING}&from={}&to={}", now_ms() - 60_000, now_ms() + 1_000)).await;
    assert_eq!(history.status, 200, "{}", history.body);
    assert!(!history.json()["items"].as_array().unwrap().is_empty(), "the historian stored the health tag");
    let alarm = delivery_alarm(a).await.expect("the delivery alarm is listed with the configured alarms");
    assert_eq!((alarm["state"].clone(), alarm["priority"].clone()), (Value::from("NORMAL"), Value::from(1)));
    site.shutdown().await.unwrap();
    assert!(!f.data.join(format!("{NOTIFY_FILE}-wal")).exists(), "notify.db was closed cleanly");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(f.data.join(NOTIFY_FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "notify.db is its owner's only (REQ-DEP-004)");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_025_without_notifications_yaml_there_is_no_queue_thread_or_health_tag() {
    let f = fixture("no-notify", &[("config/tags/plant.yaml", NOTIFY_TAGS)]);
    let bot = FakeTelegram::start();
    let mut o = options(&f, &bot);
    o.notify.telegram_token = None;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    assert_eq!(site.notifying, None);
    common::known(a, "plant.level").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(get(a, &format!("/api/v1/current?tag={QUEUED}")).await.status, 404, "no notify tag was ever published");
    assert!(delivery_alarm(a).await.is_none());
    site.shutdown().await.unwrap();
    assert!(!f.data.join(NOTIFY_FILE).exists());
    assert_eq!(bot.count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_024_a_telegram_recipient_without_a_token_refuses_to_start_with_a_located_diagnostic() {
    let f = site_files();
    let bot = FakeTelegram::start();
    let mut o = options(&f, &bot);
    o.notify.telegram_token = Secret::new("   ");
    assert_eq!(o.notify.telegram_token, None, "a blank token is no token");
    let report = match iron_runtime::start(o.clone()).await {
        Err(e @ Error::Invalid(_)) => {
            assert_eq!(e.exit_code(), 1);
            e.to_string()
        }
        Err(other) => panic!("expected a diagnostic, got {other:?}"),
        Ok(_) => panic!("started without a token"),
    };
    assert!(report.contains("config/notifications.yaml:3:5"), "{report}");
    assert!(report.contains("IRON-E092") && report.contains("REQ-NTF-024"), "{report}");
    assert!(report.contains("hint: Set the bot's token") && report.contains("IRON_TELEGRAM_TOKEN"), "{report}");
    assert!(!f.data.exists(), "nothing was created before the refusal");
    o.notify.telegram_token = Secret::new(TOKEN);
    o.notify.ping_url = Secret::new("https://hc.example/ping/secret-uuid");
    let shown = format!("{o:?}");
    assert!(!shown.contains(TOKEN) && !shown.contains("secret-uuid"), "options never print a secret: {shown}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_012_025_a_message_queued_while_the_bot_failed_is_delivered_once_after_a_restart() {
    let f = site_files();
    let bot = failing_bot();
    let site = iron_runtime::start(options(&f, &bot)).await.unwrap();
    let a = site.address;
    eventually("an attempt that failed", || async { (activations(&bot.take()) > 0).then_some(()) }).await;
    tag_is(a, QUEUED, Value::from(1.0)).await;
    tag_is(a, FAILING, Value::Bool(true)).await;
    site.shutdown().await.unwrap();
    bot.clear();
    bot.take();
    let mut o = options(&f, &bot);
    o.sets = vec!["plant.level=step:10:10:1s".to_string()];
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    tag_is(a, QUEUED, Value::from(0.0)).await;
    eventually("the queued message at the bot", || async { (bot.count() >= 1).then_some(()) }).await;
    tokio::time::sleep(SETTLE).await;
    let delivered = bot.take();
    assert_eq!(activations(&delivered), 1, "the queued alarm arrived exactly once: {delivered:#?}");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_019_027_a_down_bot_raises_the_delivery_alarm_which_survives_a_restart_and_clears_on_delivery() {
    let f = site_files();
    let bot = failing_bot();
    let site = iron_runtime::start(options(&f, &bot)).await.unwrap();
    let a = site.address;
    tag_is(a, FAILING, Value::Bool(true)).await;
    let alarm = eventually("the delivery alarm", || async { delivery_alarm(a).await.filter(|d| d["active"] == true) }).await;
    assert_eq!(alarm["state"], "UNACK_ACTIVE");
    assert_eq!(alarm["priority"], 1);
    assert!(alarm["operator_action"].as_str().unwrap_or_default().contains("_iron.server.notify.telegram"), "{alarm}");
    assert!(current(a, QUEUED).await["value"].as_f64().unwrap_or_default() >= 1.0);
    site.shutdown().await.unwrap();
    bot.take();
    let mut o = options(&f, &bot);
    o.notify.settings.failing_alarm_after = iron_testkit::time::ms(60_000);
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    eventually("a failed attempt after the restart", || async { (bot.count() > 0).then_some(()) }).await;
    let watched_until = Instant::now() + SETTLE;
    while Instant::now() < watched_until {
        let alarm = delivery_alarm(a).await.unwrap();
        assert_eq!(alarm["active"], true, "a restart while delivery still fails keeps the alarm: {alarm}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bot.clear();
    let alarm = eventually("the delivery alarm to clear", || async { delivery_alarm(a).await.filter(|d| d["active"] == false) }).await;
    assert_eq!(alarm["state"], "UNACK_RTN", "it still waits for an acknowledgment");
    tag_is(a, FAILING, Value::Bool(false)).await;
    tag_is(a, QUEUED, Value::from(0.0)).await;
    let texts: Vec<String> = bot.take().iter().map(Request::text).collect();
    assert!(texts.iter().any(|t| t.contains("plant.level")), "{texts:#?}");
    assert!(
        texts.iter().all(|t| !t.contains(FAILING) && !t.contains("delivery")),
        "the delivery alarm is never sent over the channel it is about: {texts:#?}"
    );
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_028_shutdown_does_not_wait_for_a_hung_bot() {
    let f = site_files();
    let bot = FakeTelegram::start();
    bot.reply(Reply::Hang);
    let mut o = options(&f, &bot);
    o.notify.timeouts = Timeouts::default();
    let site: Site = iron_runtime::start(o).await.unwrap();
    eventually("a request in flight", || async { (bot.count() > 0).then_some(()) }).await;
    let began = Instant::now();
    site.shutdown().await.unwrap();
    let took = began.elapsed();
    let request_timeout = Timeouts::default().total;
    assert!(took < request_timeout - Duration::from_secs(5), "shutdown waited for the hung request: {took:?}");
}

struct Panicking;

impl Channel for Panicking {
    fn name(&self) -> &'static str {
        "telegram"
    }

    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn send(&mut self, _: &str, _: &str) -> Outcome {
        panic!("injected failure in the telegram channel")
    }

    fn min_interval(&self, _: &str) -> iron_domain::time::Millis {
        iron_testkit::time::ms(1_000)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_029_a_failed_delivery_thread_raises_the_delivery_alarm_and_marks_the_health_tags_bad() {
    let f = site_files();
    let bot = FakeTelegram::start();
    let mut o = options(&f, &bot);
    o.notify.telegram_override = Some(ChannelFactory(Arc::new(|| Box::new(Panicking) as Box<dyn Channel>)));
    o.notify.settings.failing_alarm_after = iron_testkit::time::ms(3_600_000);
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let alarm = eventually("the delivery alarm", || async { delivery_alarm(a).await.filter(|d| d["active"] == true) }).await;
    assert_eq!(alarm["state"], "UNACK_ACTIVE");
    let failing = eventually("failing to turn BAD", || async { Some(current(a, FAILING).await).filter(|s| s["quality"] == "BAD") }).await;
    assert_eq!(failing["value"], true);
    assert_eq!(current(a, QUEUED).await["quality"], "BAD");
    common::known(a, "plant.level").await;
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_028_the_alarm_of_a_refused_rule_reaches_the_bot() {
    let command = r#"
plant:
  valve:
    target: modbus://plc_01/holding/0x0010
    type: float32
    unit: "%"
    limits: [0, 100]
    max_step: 10
    feedback_tag: plant.valve_position
    protection: "end-stops"
    rules:
      open: { when: "plant.valve_position < 50", value: 90 }
"#;
    let position = r#"
plant:
  valve_position:
    source: modbus://plc_01/holding/0x0040
    simulate: "step:0:0:1s"
    type: float32
    unit: "%"
    range: [0, 100]
"#;
    let connections = common::connections(9);
    let files = [
        ("config/tags/valve.yaml", position),
        ("config/commands/valve.yaml", command),
        ("config/connections.yaml", &connections),
        ("config/notifications.yaml", NOTIFICATIONS),
    ];
    let f = fixture("notify-rule", &files);
    let bot = FakeTelegram::start();
    let site = iron_runtime::start(options(&f, &bot)).await.unwrap();
    eventually("the rule's alarm at the bot", || async {
        bot.take().into_iter().find(|r| r.text().contains("The rule plant.valve.open acted") && r.text().contains("P1 ACTIVE"))
    })
    .await;
    site.shutdown().await.unwrap();
}
