mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::{eventually, fixture, get, known, post, Fixture};
use iron_notify::Timeouts;
use iron_runtime::dev::{self, Event, Events};
use iron_runtime::{Options, Secret};
use iron_testkit::telegram::FakeTelegram;

const TOKEN: &str = "123456789:AAH-dev-reload-TOKEN_value";

const TAGS: &str = r#"
plant:
  level:
    source: sim://step:10:90:300ms
    type: float64
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high: { limit: 80, priority: 1, message: "Level high" }
"#;

const NOTIFICATIONS: &str = "recipients:
  op:
    telegram: 42
policies:
  critical:
    - notify: [op]
";

fn options(f: &Fixture, bot: &FakeTelegram) -> Options {
    let mut o = Options::new(&f.project);
    o.listen = "127.0.0.1:0".parse().unwrap();
    o.data_dir = Some(f.data.clone());
    o.notify.telegram_token = Secret::new(TOKEN);
    o.notify.ping_url = None;
    o.notify.telegram_api = bot.base();
    o.notify.proxy_from_env = false;
    o.notify.timeouts = Timeouts { connect: Duration::from_secs(2), total: Duration::from_secs(2) };
    o
}

fn notifier_threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .map(|tasks| {
            tasks
                .flatten()
                .filter(|t| std::fs::read_to_string(t.path().join("comm")).is_ok_and(|name| name.trim() == "iron-notify"))
                .count()
        })
        .unwrap_or(1)
}

async fn threads_settle_at(expected: usize) {
    eventually(&format!("{expected} notification thread(s)"), || async { (notifier_threads() == expected).then_some(()) }).await;
}

async fn reloaded(f: &Fixture, a: SocketAddr, unit: &str, generation: u64) {
    std::fs::write(f.project.join("config/tags/plant.yaml"), TAGS.replace("unit: \"%\"", &format!("unit: \"{unit}\""))).unwrap();
    eventually("the reload", || async { (get(a, "/api/v1/dev").await.json_or_dropped()["generation"] == generation).then_some(()) }).await;
    known(a, "plant.level").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_025_under_iron_dev_each_reload_reattaches_one_notifier_and_none_is_left_behind() {
    let f = fixture("dev-notify", &[("config/tags/plant.yaml", TAGS), ("config/notifications.yaml", NOTIFICATIONS)]);
    let bot = FakeTelegram::start();
    let events: Events = Arc::new(|_: &Event| {});
    let dev = dev::start(options(&f, &bot), events).await.unwrap();
    let a = dev.address;
    assert!(dev.notifying.is_some());
    eventually("the alarm at the bot", || async { bot.take().into_iter().find(|r| r.text().contains("P1 ACTIVE")) }).await;
    threads_settle_at(1).await;
    reloaded(&f, a, "L", 2).await;
    reloaded(&f, a, "m3", 3).await;
    threads_settle_at(1).await;
    let answer = post(a, "/api/v1/alarms/plant.level/high/acknowledge", "{}").await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    eventually("the acknowledgment at the bot after two reloads", || async {
        bot.take().into_iter().find(|r| r.text().contains("ACKNOWLEDGED"))
    })
    .await;
    dev.shutdown().await.unwrap();
    threads_settle_at(0).await;
}
