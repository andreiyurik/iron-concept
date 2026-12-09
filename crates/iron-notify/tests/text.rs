use iron_domain::alarm_state::{Change, Lifecycle};
use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::AlarmTransition;
use iron_notify::backoff;
use iron_notify::message::{self, Subject};
use iron_notify::text::{escape, shorten, utc, Text, MAX_UNITS, TELEGRAM_LIMIT};
use serde_json::Value as Json;

fn vectors() -> Json {
    let path = format!("{}/../../conformance/notifications.yaml", env!("CARGO_MANIFEST_DIR"));
    oneyaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn cases<'a>(v: &'a Json, section: &str) -> &'a Vec<Json> {
    let cases = v[section].as_array().unwrap();
    assert!(!cases.is_empty(), "{section}");
    cases
}

#[test]
fn req_ntf_010_configured_text_is_escaped_for_the_html_parse_mode() {
    let v = vectors();
    for case in cases(&v, "escape") {
        assert_eq!(escape(case["text"].as_str().unwrap()), case["sent"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn req_ntf_011_configured_text_is_shortened_before_escaping_and_a_message_fits_the_limit() {
    let v = vectors();
    for case in cases(&v, "shorten") {
        let max = usize::try_from(case["max"].as_u64().unwrap()).unwrap();
        assert_eq!(shorten(case["text"].as_str().unwrap(), max), case["shown"].as_str().unwrap(), "{case}");
    }
    let huge = "&<".repeat(10_000);
    let long_tag = TagPath::parse(&format!("a.{}", "t".repeat(4_998))).unwrap();
    let subject = Subject { tag: &long_tag, alarm: &"a".repeat(5_000), priority: 1, message: &huge, limit: Some(1.0) };
    let change = Change::Event { transition: AlarmTransition::Active, ts: Timestamp::EPOCH, late: false };
    let link = "https://example.farm/".to_string() + &"x".repeat(5_000);
    let text = message::alarm(&subject, &change, Lifecycle::UnackActive, "Value 2 (limit 1)", Timestamp::EPOCH, 1, Some(&link));
    assert!(text.units <= MAX_UNITS, "{}", text.units);
    assert!(text.html.contains("&amp;&lt;") && !text.html.contains("&<"), "escaped after shortening, never cut inside an entity");
    assert!(text.html.contains('…'));

    let mut astral = Text::default();
    astral.plain("😀 é a");
    assert_eq!(astral.units, 6, "measured in UTF-16 code units, the unit of Telegram's entity offsets");
    let emoji = "😀".repeat(5_000);
    let short_tag = TagPath::parse("a.t").unwrap();
    let subject = Subject { tag: &short_tag, alarm: "a", priority: 1, message: &emoji, limit: None };
    let text = message::alarm(&subject, &change, Lifecycle::UnackActive, "", Timestamp::EPOCH, 1, None);
    assert!(text.units <= MAX_UNITS && MAX_UNITS < TELEGRAM_LIMIT, "{}", text.units);
}

#[test]
fn req_ntf_009_times_are_shown_in_utc() {
    let v = vectors();
    for case in cases(&v, "utc") {
        assert_eq!(utc(Timestamp::from_epoch_ms(case["ms"].as_i64().unwrap())), case["shown"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn req_ntf_017_backoff_doubles_from_one_second_to_five_minutes() {
    let v = vectors();
    for case in cases(&v, "backoff") {
        let failures = u32::try_from(case["failures"].as_u64().unwrap()).unwrap();
        assert_eq!(backoff(failures).as_ms(), case["wait_ms"].as_i64().unwrap(), "{case}");
    }
}
