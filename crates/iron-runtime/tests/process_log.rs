mod common;

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use common::{plant, start};
use iron_notify::{Channel, HttpPing, Outcome, Ping, Telegram, Timeouts};
use iron_runtime::process_log::{self, LevelFilter, Output};
use iron_testkit::telegram::FakeTelegram;

const TOKEN: &str = "123456789:AAHprocess-log-token_VALUE";
const PING_SECRET: &str = "ping-check-3c9d7e41-secret";
const CONFIGURED_SECRET: &str = "987654321:AAHconfigured-secret";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn text(&self) -> String {
        process_log::flush();
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

fn captured() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| {
        let captured = Captured::default();
        process_log::install(LevelFilter::Trace, Output::Writer(Box::new(captured.clone())), vec![CONFIGURED_SECRET.to_string()]).unwrap();
        captured
    })
}

fn timeouts() -> Timeouts {
    Timeouts { connect: Duration::from_secs(2), total: Duration::from_secs(2) }
}

#[test]
fn req_dep_017_req_ntf_020_the_installed_process_log_at_trace_never_prints_the_token_or_the_ping_url() {
    let log = captured();
    let tg = FakeTelegram::start();
    let mut telegram = Telegram::new(&tg.base(), Some(TOKEN.to_string()), timeouts(), false);
    log::set_max_level(LevelFilter::Trace);
    assert_eq!(telegram.send("42", "hello"), Outcome::Delivered);
    log::set_max_level(LevelFilter::Trace);
    let mut ping = HttpPing::new(&format!("{}/ping/{PING_SECRET}", tg.base()), timeouts(), false);
    assert_eq!(ping.ping(), Ok(()));
    let paths: Vec<String> = tg.take().into_iter().map(|r| r.path).collect();
    assert!(paths.iter().any(|p| p.contains(TOKEN)) && paths.iter().any(|p| p.contains(PING_SECRET)), "{paths:?}");
    let text = log.text();
    assert!(text.contains("debug runtime: process log installed level=trace"), "the capture works: {text}");
    assert!(!text.contains(TOKEN) && !text.contains(PING_SECRET), "a line carries a secret:\n{text}");
    for line in text.lines() {
        let subsystem = line.split_once(' ').map_or("", |(_, rest)| rest.split(':').next().unwrap_or(""));
        assert!(["runtime", "sqlite", "edge", "notify", "server", "historian"].contains(&subsystem), "a foreign record: {line}");
    }
}

#[test]
fn req_dep_015_req_dep_017_a_panic_is_one_error_line_with_thread_and_location_and_no_configured_secret() {
    let log = captured();
    let worker = std::thread::Builder::new()
        .name("doomed-worker".into())
        .spawn(|| panic!("the probe panicked on purpose with {CONFIGURED_SECRET}"))
        .unwrap();
    assert!(worker.join().is_err());
    let text = log.text();
    let line = text.lines().find(|l| l.contains("thread=doomed-worker")).unwrap_or_else(|| panic!("no panic line:\n{text}"));
    assert!(line.starts_with("error runtime: panic thread=doomed-worker at="), "{line}");
    assert!(line.contains("process_log.rs:") && line.contains("message=\"the probe panicked on purpose with <secret>\""), "{line}");
    assert!(!text.contains(CONFIGURED_SECRET), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_015_start_and_stop_are_logged_with_a_configuration_summary_and_never_per_sample() {
    let log = captured();
    let f = plant("process-log");
    let site = start(&f).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    site.shutdown().await.unwrap();
    let text = log.text();
    let data = f.data.display().to_string();
    let started = text.lines().find(|l| l.contains("site started") && l.contains(&data)).unwrap_or_else(|| panic!("{text}"));
    assert!(started.starts_with("info runtime: site started site=plant version="), "{started}");
    for field in ["tags=4", "connections=1", "alarms=1", "sources=simulator", "listen=127.0.0.1:", "notifications=off"] {
        assert!(started.contains(field), "{field} in {started}");
    }
    let historian = format!("info sqlite: store created path={} profile=record schema=", f.data.join("historian.db").display());
    assert!(text.contains(&historian), "{text}");
    assert!(text.contains("info runtime: site stopping reason=shutdown"), "{text}");
    assert!(text.contains("info runtime: site stopped; stores closed"), "{text}");
    for line in text.lines() {
        assert!(!line.contains("plant.temperature") && !line.contains("plant.level"), "a per-sample line: {line}");
    }
}
