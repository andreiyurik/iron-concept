mod common;

use std::sync::Mutex;

use common::{timeouts, FakeTelegram, TOKEN};
use iron_notify::{Channel, HttpPing, Outcome, Ping, Telegram};
use log::{LevelFilter, Log, Metadata, Record};

const PING_SECRET: &str = "ping-check-6f1c2a9e-secret";

struct Capture {
    lines: Mutex<Vec<String>>,
}

impl Log for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        let line = format!("{} {} {}", record.level(), record.target(), record.args());
        self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(line);
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture { lines: Mutex::new(Vec::new()) };

#[test]
fn req_ntf_020_no_log_record_at_any_level_carries_the_token_or_the_ping_url() {
    log::set_logger(&CAPTURE).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let tg = FakeTelegram::start();
    let mut telegram = Telegram::new(&tg.base(), Some(TOKEN.to_string()), timeouts(), false);
    assert_eq!(telegram.send("42", "hello"), Outcome::Delivered);
    log::set_max_level(LevelFilter::Trace);
    let mut ping = HttpPing::new(&format!("{}/ping/{PING_SECRET}", tg.base()), timeouts(), false);
    assert_eq!(ping.ping(), Ok(()));
    let paths: Vec<String> = tg.take().into_iter().map(|r| r.path).collect();
    assert!(paths.iter().any(|p| p.contains(TOKEN)) && paths.iter().any(|p| p.contains(PING_SECRET)), "{paths:?}");
    let lines = CAPTURE.lines.lock().unwrap().clone();
    assert!(lines.iter().any(|l| l.contains("ureq")), "the logger saw the HTTP client's records: {lines:#?}");
    for line in &lines {
        assert!(!line.contains(TOKEN) && !line.contains(PING_SECRET), "a log record carries a secret: {line}");
    }
}
