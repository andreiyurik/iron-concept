mod common;

use common::{
    at, closed_port, ms, telegram, telegram_for_a_bot_that_hangs, timeouts, CountingPing, FakeTelegram, Reply, Request, Site, TempDir, DB,
    HOUR, MINUTE, NOTIFICATIONS, SECOND, T0, TOKEN,
};
use iron_domain::alarm_state::Action;
use iron_domain::path::TagPath;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_domain::{TagValue, Value};
use iron_notify::{Channel, Dispatch, Event, HttpPing, Outcome, Ping, Settings, Telegram};
use serde_json::Value as Json;
use std::sync::atomic::Ordering;

fn chats(requests: &[Request]) -> Vec<String> {
    let mut chats: Vec<String> = requests.iter().map(Request::chat).collect();
    chats.sort();
    chats
}

fn visible(html: &str) -> String {
    html.replace("<b>", "").replace("</b>", "").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

fn tag(site: &Site, name: &str) -> Value {
    site.dispatch.system_tags().into_iter().find(|t| t.tag.as_str() == name).map(|t| t.value).unwrap()
}

fn with_liveness(extra: &str) -> String {
    format!("{NOTIFICATIONS}liveness:\n{extra}")
}

#[test]
fn req_ntf_003_009_010_an_annunciated_alarm_reaches_its_first_step_complete_and_escaped() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("deliver", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    let entries = site.active("high", T0);
    site.pump(T0);
    let requests = tg.take();
    assert_eq!(requests.len(), 1);
    let r = &requests[0];
    assert_eq!(r.path, format!("/bot{TOKEN}/sendMessage"));
    assert_eq!(r.body["chat_id"], Json::from(42));
    assert_eq!(r.body["parse_mode"], "HTML");
    assert_eq!(r.body["link_preview_options"]["is_disabled"], true);
    let text = r.text();
    let seq = format!("2023-11-14 22:13:20 UTC  #{}", entries[0].seq);
    for part in [
        "<b>P1 ACTIVE</b>",
        "zone_1.temp  high",
        "Too hot: &lt;b&gt;vent&lt;/b&gt; &amp; &quot;cool&quot; now",
        "Value 181.5 (limit 180)",
        &seq,
    ] {
        assert!(text.contains(part), "'{part}' missing from {text}");
    }
    assert!(!text.contains("http"), "no URL unless one is configured: {text}");
    assert_eq!(site.dispatch.health("telegram").unwrap().delivered, 1);

    site.active("low_low", T0 + 2 * SECOND);
    site.pump(T0 + 2 * SECOND);
    assert_eq!(tg.count(), 0, "priority 3 has no policy: annunciated in the UI, sent to no one");

    site.active("low", T0 + 3 * SECOND);
    site.pump(T0 + 3 * SECOND);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["42"]);
    assert!(requests[0].text().contains("<b>P2 ACTIVE</b>"));

    let linked = format!("{NOTIFICATIONS}link: https://iron.example.farm/?view=alarms&area=zone_1\n");
    let mut site = Site::new("linked", &linked, telegram(&tg.base()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    let text = tg.take()[0].text();
    assert!(text.ends_with("\nhttps://iron.example.farm/?view=alarms&amp;area=zone_1"), "{text}");
}

#[test]
fn req_ntf_004_005_an_unacknowledged_alarm_escalates_and_an_acknowledgment_tells_everyone_reached() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("escalate", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(chats(&tg.take()), vec!["42"]);
    site.pump(T0 + 5 * MINUTE - 1);
    assert_eq!(tg.count(), 0, "not due yet");
    site.pump(T0 + 5 * MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["-100777"]);
    let text = requests[0].text();
    assert!(text.contains("<b>P1 UNACKNOWLEDGED FOR 5 min</b>") && text.contains("Value 181.5 (limit 180)"), "{text}");

    site.act("high", Action::Acknowledge, T0 + 6 * MINUTE);
    site.pump(T0 + 6 * MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["-100777", "42"]);
    assert!(requests.iter().all(|r| r.text().contains("<b>P1 ACKNOWLEDGED by ana</b>")));
    site.pump(T0 + 2 * HOUR);
    assert_eq!(tg.count(), 0, "an ended episode queues nothing more");
}

#[test]
fn req_ntf_005_006_a_return_to_normal_suspends_and_a_reactivation_resumes_from_the_original_start() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("chatter", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    tg.take();
    site.rtn("high", T0 + MINUTE);
    site.pump(T0 + MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["42"]);
    assert!(requests[0].text().contains("<b>P1 RETURNED TO NORMAL</b>"));
    site.pump(T0 + 10 * MINUTE);
    assert_eq!(tg.count(), 0, "no one is woken for an alarm that has cleared");

    site.active("high", T0 + 11 * MINUTE);
    site.pump(T0 + 11 * MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["-100777", "42"]);
    let boss = requests.iter().find(|r| r.chat() == "-100777").unwrap().text();
    assert!(boss.contains("UNACKNOWLEDGED FOR 11 min"), "the episode kept its start: {boss}");
    let op = requests.iter().find(|r| r.chat() == "42").unwrap().text();
    assert!(op.contains("<b>P1 ACTIVE</b>"), "{op}");

    site.rtn("high", T0 + 12 * MINUTE);
    site.active("high", T0 + 13 * MINUTE);
    site.pump(T0 + 13 * MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["-100777", "42"], "a chattering alarm keeps reaching everyone already woken");
}

#[test]
fn req_ntf_005_shelving_ends_the_episode_without_escalation_or_follow_up() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("shelve", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    site.active("low", T0);
    site.pump(T0);
    assert_eq!(chats(&tg.take()), vec!["42"]);
    site.act("low", Action::Shelve { duration: ms(HOUR), reason: "sensor work".into() }, T0 + MINUTE);
    site.pump(T0 + MINUTE);
    site.pump(T0 + 30 * MINUTE);
    assert_eq!(tg.count(), 0);
}

#[test]
fn req_ntf_004_an_episode_survives_a_restart_and_a_step_due_meanwhile_is_queued_at_once() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("restart", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(chats(&tg.take()), vec!["42"]);
    site.reopen(telegram(&tg.base()));
    site.pump(T0 + 10 * MINUTE);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["-100777"], "the activation is not routed again; the step is");
    assert!(requests[0].text().contains("UNACKNOWLEDGED FOR 10 min"));
}

#[test]
fn req_ntf_007_lost_alarm_events_and_floods_go_to_the_first_step_of_every_policy() {
    let tg = FakeTelegram::start();
    let config = "recipients:\n  op:\n    telegram: 42\n  night:\n    telegram: 43\n  boss:\n    telegram: -100777\npolicies:\n  critical:\n    - notify: [op]\n    - after: 5m\n      notify: [boss]\n  low:\n    - after: 1h\n      notify: [night]\n";
    let mut site = Site::new("system", config, telegram(&tg.base()), Settings::default());
    site.lost(T0);
    site.pump(T0);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["42", "43"]);
    assert!(requests.iter().all(|r| r.text().contains("<b>P1 ALARM EVENTS LOST</b>") && r.text().contains("edge_1")));

    for i in 0..11 {
        let at = T0 + MINUTE + i * SECOND;
        site.active("high", at);
        site.rtn("high", at + 1);
    }
    site.pump(T0 + 2 * MINUTE);
    let texts: Vec<String> = tg.take().iter().filter(|r| r.chat() == "43").map(Request::text).collect();
    assert_eq!(texts.len(), 1, "night has no step for priority 1; it receives only the flood");
    assert!(texts[0].contains("<b>P1 ALARM FLOOD</b>"), "{texts:?}");
}

#[test]
fn req_ntf_008_an_entry_is_routed_once_and_entries_missed_by_a_crash_are_caught_up() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("once", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    let entries = site.active("high", T0);
    site.tell(&entries, Some(181.5));
    site.pump(T0);
    let requests = tg.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].text().matches("P1 ACTIVE").count(), 1, "told twice, queued once");

    site.active("low", T0 + SECOND);
    site.reopen(telegram(&tg.base()));
    assert_eq!(site.dispatch.catch_up(&site.journal).unwrap(), 1, "only the entry committed after the last routed one");
    site.pump(T0 + 2 * SECOND);
    let requests = tg.take();
    assert_eq!(requests.len(), 1);
    let text = requests[0].text();
    assert!(text.contains("<b>P2 ACTIVE</b>") && text.contains("No current value (limit 5)"), "{text}");

    site.reopen(telegram(&tg.base()));
    assert_eq!(site.dispatch.catch_up(&site.journal).unwrap(), 0);
    site.pump(T0 + 3 * SECOND);
    assert_eq!(tg.count(), 0);
}

#[test]
fn req_ntf_012_queued_messages_survive_a_link_outage_and_a_restart_and_keep_their_order() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("outage", NOTIFICATIONS, telegram(&closed_port()), Settings::default());
    site.active("high", T0);
    site.active("low", T0 + 1);
    site.pump(T0 + 1);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(health.failing && health.queued == 2, "{health:?}");
    site.reopen(telegram(&tg.base()));
    site.pump(T0 + MINUTE);
    let requests = tg.take();
    assert_eq!(requests.len(), 1, "one request in flight per recipient; waiting messages are combined");
    let text = requests[0].text();
    let (p1, p2) = (text.find("P1 ACTIVE").unwrap(), text.find("P2 ACTIVE").unwrap());
    assert!(p1 < p2, "queued order is kept: {text}");
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 0);
    site.pump(T0 + 2 * MINUTE);
    assert_eq!(tg.count(), 0, "a delivered message is never sent again");
}

#[test]
fn req_ntf_013_a_full_queue_drops_the_oldest_of_the_lowest_priority_and_says_so() {
    let tg = FakeTelegram::start();
    let settings = Settings { queue_limit: 3, ..Settings::default() };
    let mut site = Site::new("overflow", NOTIFICATIONS, telegram(&closed_port()), settings);
    site.active("low", T0);
    site.rtn("low", T0 + 1);
    site.active("high", T0 + 2);
    site.rtn("high", T0 + 3);
    site.pump(T0 + 3);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert_eq!((health.queued, health.dropped), (3, 1));
    assert_eq!(tag(&site, "_iron.server.notify.telegram.dropped"), Value::Number(1.0));
    assert_eq!(tag(&site, "_iron.server.notify.telegram.queued"), Value::Number(3.0));
    assert!(site.dispatch.take_events().contains(&Event::Dropped { channel: "telegram".into(), priority: 2 }));

    site.reopen(telegram(&tg.base()));
    site.pump(T0 + MINUTE);
    let text = tg.take()[0].text();
    assert!(text.starts_with("<b>1 earlier notification to you was dropped: the notification queue was full.</b>"), "{text}");
    assert!(!text.contains("P2 ACTIVE") && text.contains("P2 RETURNED TO NORMAL") && text.contains("P1 ACTIVE"), "{text}");
    site.active("high", T0 + 2 * MINUTE);
    site.pump(T0 + 2 * MINUTE);
    assert!(!tg.take()[0].text().contains("dropped"), "the notice is given once");

    let settings = Settings { queue_limit: 1, ..Settings::default() };
    let mut site = Site::new("overflow_new", NOTIFICATIONS, telegram(&closed_port()), settings);
    site.active("high", T0);
    site.active("low", T0 + 1);
    site.pump(T0 + 1);
    assert_eq!(site.dispatch.health("telegram").unwrap().dropped, 1);
    site.reopen(telegram(&tg.base()));
    site.pump(T0 + MINUTE);
    let text = tg.take()[0].text();
    assert!(text.contains("P1 ACTIVE") && !text.contains("P2 ACTIVE"), "the new, lower-priority message is the one dropped: {text}");
}

#[test]
fn req_ntf_011_014_waiting_messages_are_combined_in_order_within_the_length_limit_and_none_is_lost() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("combine", NOTIFICATIONS, telegram(&closed_port()), Settings::default());
    let mut seqs = Vec::new();
    for i in 0..40 {
        let at = T0 + i * 20 * SECOND;
        seqs.extend(site.active("high", at).iter().map(|e| e.seq));
        seqs.extend(site.rtn("high", at + SECOND).iter().map(|e| e.seq));
    }
    site.pump(T0 + 15 * MINUTE);
    let queued = site.dispatch.health("telegram").unwrap().queued;
    assert!(queued > 80, "{queued}");
    site.reopen(telegram(&tg.base()));
    let mut now = T0 + HOUR;
    while site.dispatch.health("telegram").is_none_or(|h| h.queued > 0 || h.delivered == 0) {
        site.pump(now);
        now = site.next_wake(now).unwrap_or(now).max(now + 1);
        assert!(now < T0 + 2 * HOUR, "the queue drains");
    }
    let requests = tg.take();
    let op: Vec<String> = requests.iter().filter(|r| r.chat() == "42").map(Request::text).collect();
    assert!(op.len() >= 3 && op.len() < 20, "a backlog reaches the phone as a few messages: {}", op.len());
    for text in &op {
        assert!(visible(text).encode_utf16().count() <= 4096, "{} UTF-16 units", visible(text).encode_utf16().count());
    }
    let all = op.join("\n");
    let mut shown: Vec<i64> = all.split('#').skip(1).filter_map(|s| s.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).collect();
    let in_order = shown.clone();
    shown.sort_unstable();
    assert_eq!(in_order, shown, "combined in queue order");
    let first = *seqs.first().unwrap();
    assert!(shown.contains(&first) && shown.contains(seqs.last().unwrap()), "nothing is left out");
}

#[test]
fn req_ntf_015_deliveries_to_one_chat_are_paced() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("pace", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(tg.take().len(), 1);
    site.rtn("high", T0 + 100);
    site.pump(T0 + 100);
    site.pump(T0 + 999);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 1000);
    assert_eq!(chats(&tg.take()), vec!["42"]);

    site.active("high", T0 + 2 * SECOND);
    site.pump(T0 + 5 * MINUTE);
    assert!(chats(&tg.take()).contains(&"-100777".to_string()));
    site.act("high", Action::Acknowledge, T0 + 5 * MINUTE + 100);
    site.pump(T0 + 5 * MINUTE + 100);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 5 * MINUTE + 1_000);
    assert_eq!(chats(&tg.take()), vec!["42"], "a private chat waits 1 s, the group longer");
    site.pump(T0 + 5 * MINUTE + 2_999);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 5 * MINUTE + 3_000);
    assert_eq!(chats(&tg.take()), vec!["-100777"]);
}

#[test]
fn req_ntf_016_flood_control_holds_the_chat_for_retry_after() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("retry_after", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    tg.reply(Reply::Status(
        429,
        r#"{"ok":false,"error_code":429,"description":"Too Many Requests: retry after 7","parameters":{"retry_after":7}}"#.into(),
    ));
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(tg.take().len(), 1);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(health.failing && health.last_error.as_deref().unwrap().contains("Too Many Requests"), "{health:?}");
    site.pump(T0 + 6_999);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 7_000);
    assert_eq!(tg.take().len(), 1);
    assert!(!site.dispatch.health("telegram").unwrap().failing);

    tg.reply(Reply::Status(429, r#"{"ok":false,"error_code":429,"description":"Too Many Requests"}"#.into()));
    site.rtn("high", T0 + 9_000);
    site.pump(T0 + 9_000);
    site.pump(T0 + 9_999);
    assert_eq!(tg.take().len(), 1, "without retry_after it backs off like a server error");
    site.pump(T0 + 10_000);
    assert_eq!(tg.take().len(), 1);
}

#[test]
fn req_ntf_017_server_errors_and_timeouts_back_off_a_bad_token_keeps_the_queue_and_a_bad_chat_is_undeliverable() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("backoff", NOTIFICATIONS, telegram_for_a_bot_that_hangs(&tg.base()), Settings::default());
    for _ in 0..3 {
        tg.reply(Reply::Status(502, r#"{"ok":false,"error_code":502,"description":"Bad Gateway"}"#.into()));
    }
    site.active("high", T0);
    let mut attempts = Vec::new();
    for at in [0, 999, 1_000, 2_999, 3_000, 6_999, 7_000, 8_000] {
        site.pump(T0 + at);
        attempts.push(tg.take().len());
    }
    assert_eq!(attempts, vec![1, 0, 1, 0, 1, 0, 1, 0], "1 s, then 2 s, then 4 s");
    assert!(!site.dispatch.health("telegram").unwrap().failing);

    tg.reply(Reply::Hang);
    site.rtn("high", T0 + 10_000);
    site.pump(T0 + 10_000);
    assert_eq!(tg.take().len(), 1);
    let error = site.dispatch.health("telegram").unwrap().last_error.clone().unwrap();
    assert!(error.contains("timeout") || error.contains("imed out"), "{error}");
    tg.reply(Reply::Close);
    site.pump(T0 + 11_000);
    assert_eq!(tg.take().len(), 1);
    site.pump(T0 + 12_999);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 13_000);
    assert_eq!(tg.take().len(), 1);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 0);

    tg.reply(Reply::Status(401, r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#.into()));
    site.active("high", T0 + 20_000);
    site.pump(T0 + 20_000);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(health.failing && health.queued == 1 && health.undeliverable == 0, "a wrong token keeps the messages: {health:?}");
    site.pump(T0 + 21_000);
    assert_eq!(tg.take().len(), 2);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 0);

    tg.reply(Reply::Status(400, r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#.into()));
    site.rtn("high", T0 + 30_000);
    site.pump(T0 + 30_000);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert_eq!((health.queued, health.undeliverable), (0, 1));
    assert!(health.failing && health.last_error.as_deref().unwrap().contains("chat not found"), "{health:?}");
    assert!(site.dispatch.take_events().iter().any(|e| matches!(e, Event::Undeliverable { messages: 1, .. })));

    tg.reply(Reply::Status(
        400,
        r#"{"ok":false,"error_code":400,"description":"Bad Request: group chat was upgraded to a supergroup chat","parameters":{"migrate_to_chat_id":-1009998887}}"#.into(),
    ));
    site.active("high", T0 + 40_000);
    site.pump(T0 + 40_000);
    let error = site.dispatch.health("telegram").unwrap().last_error.clone().unwrap();
    assert!(error.contains("the group is now chat -1009998887"), "{error}");
}

#[test]
fn req_ntf_018_019_failing_delivery_is_visible_and_raises_the_local_delivery_alarm() {
    let tg = FakeTelegram::start();
    let ping = CountingPing::default();
    let config = with_liveness("  ping_every: 5m\n");
    let mut site = Site::with_ping("failing", &config, telegram(&tg.base()), Some(Box::new(ping.clone())), Settings::default());
    for _ in 0..200 {
        tg.reply(Reply::Status(503, r#"{"ok":false,"error_code":503,"description":"Service Unavailable"}"#.into()));
    }
    site.pump(T0);
    assert_eq!(tag(&site, "_iron.server.notify.telegram.failing"), Value::Bool(false), "nothing attempted yet");
    site.active("high", T0);
    site.pump(T0);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(health.failing && health.failing_since == Some(at(T0)) && !health.delivery_alarm, "{health:?}");
    assert_eq!(tag(&site, "_iron.server.notify.telegram.failing"), Value::Bool(true));
    assert_eq!(tag(&site, "_iron.server.notify.telegram.queued"), Value::Number(1.0));
    let mut now = T0 + 1;
    while now < T0 + 10 * MINUTE {
        site.pump(now);
        now = site.next_wake(now).unwrap().clamp(now + 1, T0 + 10 * MINUTE);
    }
    assert!(!site.dispatch.health("telegram").unwrap().delivery_alarm);
    site.dispatch.take_events();
    site.pump(T0 + 10 * MINUTE);
    assert!(site.dispatch.health("telegram").unwrap().delivery_alarm);
    let events = site.dispatch.take_events();
    assert!(events.contains(&Event::DeliveryAlarm { channel: "telegram".into(), raised: true }), "{events:?}");
    assert!(events.iter().any(|e| e.is_error() && e.to_string().contains("delivery alarm raised")));
    let pings_before = ping.calls.lock().unwrap().len();
    site.pump(T0 + 15 * MINUTE);
    assert_eq!(ping.calls.lock().unwrap().len(), pings_before, "the dead-man's switch is not fed while delivery fails");

    tg.clear();
    tg.take();
    let mut now = T0 + 15 * MINUTE;
    while site.dispatch.health("telegram").unwrap().failing {
        now = site.next_wake(now).unwrap().max(now + 1);
        site.pump(now);
    }
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(!health.delivery_alarm && health.failing_since.is_none(), "{health:?}");
    assert!(site.dispatch.take_events().contains(&Event::DeliveryAlarm { channel: "telegram".into(), raised: false }));
    let texts: Vec<String> = tg.take().iter().map(Request::text).collect();
    assert!(texts.iter().all(|t| !t.to_lowercase().contains("delivery")), "the delivery alarm is never routed to the channel it is about");

    let mut site = Site::new("no_token", NOTIFICATIONS, Box::new(Telegram::new(&tg.base(), None, timeouts(), false)), Settings::default());
    site.pump(T0);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert!(health.failing && health.last_error.as_deref() == Some("IRON_TELEGRAM_TOKEN is not set"), "{health:?}");
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(tg.count(), 0);
    site.pump(T0 + 10 * MINUTE);
    assert!(site.dispatch.health("telegram").unwrap().delivery_alarm);
}

#[test]
fn req_ntf_019_the_delivery_alarm_is_never_routed_to_a_channel() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("system", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    let tag = iron_config::model::delivery_alarm_tag("telegram").unwrap();
    let info = iron_config::model::AlarmInfo {
        priority: 1,
        message: "delivery fails".into(),
        suppressed_when: None,
        cause: None,
        consequence: None,
        operator_action: None,
        adjustable: false,
    };
    site.journal.add_system_alarm(&tag, iron_config::model::DELIVERY_ALARM, info).unwrap();
    let raised = DataMessage::Alarm(AlarmEvent {
        tag,
        alarm: iron_config::model::DELIVERY_ALARM.into(),
        transition: AlarmTransition::Active,
        ts: at(T0),
    });
    let entries = site.journal.apply(&[raised], &[], at(T0)).unwrap();
    assert!(entries.iter().any(|e| e.annunciate), "the system alarm is annunciated in the journal");
    site.tell(&entries, None);
    site.pump(T0);
    site.pump(T0 + MINUTE);
    assert_eq!(tg.count(), 0);
    assert!(site.dispatch.take_events().iter().all(|e| !matches!(e, Event::Unrouted { .. })));
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 0);
}

#[test]
fn req_his_018_the_historian_full_alarm_is_notified_like_any_priority_1_alarm() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("full", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    let raised = DataMessage::Alarm(AlarmEvent {
        tag: iron_config::model::historian_full_tag(),
        alarm: iron_config::model::HISTORIAN_FULL_ALARM.into(),
        transition: AlarmTransition::Active,
        ts: at(T0),
    });
    let entries = site.journal.apply(&[raised], &[], at(T0)).unwrap();
    site.tell(&entries, None);
    site.pump(T0);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["42"]);
    let text = requests[0].text();
    assert!(text.contains("<b>P1 ACTIVE</b>") && text.contains("data disk is nearly full"), "{text}");
}

#[test]
fn req_alm_024_a_lost_connection_is_told_in_words_a_person_understands_and_escalates() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("offline", NOTIFICATIONS, telegram(&tg.base()), Settings::default());
    let (connection, _) = iron_config::system_alarms::system_alarms(&site.project)
        .into_iter()
        .find(|(key, _)| key.alarm == iron_config::system_alarms::OFFLINE_ALARM)
        .unwrap();
    let raised =
        DataMessage::Alarm(AlarmEvent { tag: connection.tag, alarm: connection.alarm, transition: AlarmTransition::Active, ts: at(T0) });
    let entries = site.journal.apply(&[raised], &[], at(T0)).unwrap();
    site.tell(&entries, None);
    site.pump(T0);
    let first = tg.take();
    site.pump(T0 + 5 * MINUTE);
    let second = tg.take();
    assert_eq!((chats(&first), chats(&second)), (vec!["42".to_string()], vec!["-100777".to_string()]));
    for (request, what) in [(&first[0], "P1 ACTIVE"), (&second[0], "P1 UNACKNOWLEDGED FOR 5 min")] {
        let text = visible(&request.text());
        for part in [what, "No connection to ip_10_0_0_5: its values are unknown, and commands to it do not arrive"] {
            assert!(text.contains(part), "'{part}' missing from {text}");
        }
    }
}

#[test]
fn req_ntf_018_the_published_health_tags_are_the_ones_the_manifest_names() {
    let site = Site::new("names", NOTIFICATIONS, telegram(&closed_port()), Settings::default());
    let published: Vec<TagPath> = site.dispatch.system_tags().into_iter().map(|TagValue { tag, .. }| tag).collect();
    let named = iron_config::model::notify_health_tags(site.project.notifications.as_ref().unwrap());
    assert_eq!(published, named);
}

#[test]
fn req_ntf_020_the_token_and_the_ping_url_never_appear_in_errors_events_or_files() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("secret", NOTIFICATIONS, telegram_for_a_bot_that_hangs(&tg.base()), Settings::default());
    tg.reply(Reply::Status(401, format!(r#"{{"ok":false,"error_code":401,"description":"Unauthorized: /bot{TOKEN}/sendMessage"}}"#)));
    tg.reply(Reply::Hang);
    tg.reply(Reply::Close);
    let mut seen = Vec::new();
    site.active("high", T0);
    for at in [0, 1_000, 3_000] {
        site.pump(T0 + at);
        seen.extend(site.dispatch.health("telegram").unwrap().last_error.clone());
    }
    assert!(seen[0].contains("<IRON_TELEGRAM_TOKEN>"), "an echoed token is replaced: {}", seen[0]);
    seen.extend(site.dispatch.take_events().iter().map(ToString::to_string));
    for base in [closed_port(), "http://exa mple.invalid".to_string()] {
        let mut channel = Telegram::new(&base, Some(TOKEN.to_string()), timeouts(), false);
        seen.push(format!("{:?}", channel.send("42", "x")));
        seen.push(format!("{channel:?}"));
    }
    let secret_path = "ping/5f1c2a90-secret-uuid";
    let fixed = ["invalid URL", "host not found", "connection failed", "TLS error", "HTTP protocol error", "request failed"];
    for url in [
        format!("{}/{secret_path}", closed_port()),
        format!("http://exa mple.invalid/{secret_path}"),
        format!("HTTP://127.0.0.1:1/./{secret_path}?a=%7B"),
        format!("http://[::1/{secret_path}"),
    ] {
        let mut ping = HttpPing::new(&url, timeouts(), false);
        let error = ping.ping().unwrap_err();
        assert!(fixed.contains(&error.as_str()) || error.starts_with("connection error (") || error.starts_with("timeout ("), "{error}");
        seen.push(error);
        seen.push(format!("{ping:?}"));
    }
    for text in &seen {
        assert!(!text.contains(TOKEN) && !text.contains("AAHsecret"), "token leaked: {text}");
        assert!(!text.contains(secret_path), "ping URL leaked: {text}");
    }
}

#[test]
fn req_ntf_020_the_queue_on_disk_holds_no_token() {
    let mut site = Site::new("disk", NOTIFICATIONS, telegram(&closed_port()), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    site.pump(T0 + SECOND);
    let bytes = site.dir.bytes();
    assert!(bytes.windows(b"P1 ACTIVE".len()).any(|w| w == b"P1 ACTIVE"), "the queue holds the message");
    assert!(!bytes.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()), "the queue never holds the token");
}

#[test]
fn req_ntf_021_an_alive_message_is_sent_on_schedule_and_a_restart_does_not_repeat_it() {
    let tg = FakeTelegram::start();
    let config = with_liveness("  every: 24h\n  notify: [op]\n");
    let mut site = Site::new("alive", &config, telegram(&tg.base()), Settings::default());
    site.pump(T0);
    let requests = tg.take();
    assert_eq!(chats(&requests), vec!["42"]);
    let text = requests[0].text();
    assert!(text.contains("<b>IRON is running</b>") && text.contains("due by 2023-11-15 22:13:20 UTC"), "{text}");
    site.pump(T0 + 24 * HOUR - 1);
    assert_eq!(tg.count(), 0);
    site.reopen(telegram(&tg.base()));
    site.pump(T0 + HOUR);
    assert_eq!(tg.count(), 0, "a restart within the interval sends nothing");
    assert_eq!(site.next_wake(T0 + HOUR), Some(T0 + 24 * HOUR));
    site.pump(T0 + 24 * HOUR);
    assert_eq!(tg.take().len(), 1);
}

#[test]
fn req_ntf_022_the_dead_mans_switch_is_pinged_on_schedule_and_its_failure_is_visible() {
    let tg = FakeTelegram::start();
    let ping = CountingPing::default();
    let config = with_liveness("  ping_every: 5m\n");
    let mut site = Site::with_ping("ping", &config, telegram(&tg.base()), Some(Box::new(ping.clone())), Settings::default());
    for at in [0, 4 * MINUTE, 5 * MINUTE, 9 * MINUTE] {
        site.pump(T0 + at);
    }
    assert_eq!(ping.calls.lock().unwrap().len(), 2);
    ping.fail.store(true, Ordering::SeqCst);
    site.pump(T0 + 10 * MINUTE);
    assert_eq!(ping.calls.lock().unwrap().len(), 3);
    assert!(site.dispatch.ping_failing());
    assert_eq!(tag(&site, "_iron.server.notify.ping.failing"), Value::Bool(true));
    assert!(site.dispatch.take_events().iter().any(|e| matches!(e, Event::Ping { ok: false, .. })));
    ping.fail.store(false, Ordering::SeqCst);
    site.pump(T0 + 15 * MINUTE);
    assert!(!site.dispatch.ping_failing());
}

#[test]
fn req_ntf_001_without_configuration_nothing_is_sent() {
    let tg = FakeTelegram::start();
    let mut files = iron_config::Files::new();
    files.insert("config/tags/zone_1.yaml".into(), common::TAGS.into());
    let checked = iron_config::check(&files);
    assert!(checked.project.notifications.is_none());
    let dir = TempDir::new("unconfigured");
    let mut dispatch = Dispatch::open(&dir.join(DB), &checked.project, vec![telegram(&tg.base())], None, Settings::default()).unwrap();
    let mut journal = iron_server::AlarmJournal::open_in_memory(&checked.project).unwrap();
    let message = iron_domain::transport::DataMessage::Alarm(iron_domain::transport::AlarmEvent {
        tag: common::temp(),
        alarm: "high".into(),
        transition: iron_domain::transport::AlarmTransition::Active,
        ts: at(T0),
    });
    let entries = journal.apply(&[message], &[], at(T0)).unwrap();
    let mut hook = dispatch.hook();
    for entry in &entries {
        iron_server::Notifier::notify(&mut hook, entry, None, None);
    }
    dispatch.pump(at(T0)).unwrap();
    dispatch.pump(at(T0 + HOUR)).unwrap();
    assert_eq!(tg.count(), 0);
    assert!(!dispatch.health("telegram").unwrap().failing);
}

fn op(requests: &[Request]) -> usize {
    requests.iter().filter(|r| r.chat() == "42").count()
}

struct Scripted(Vec<Outcome>);

impl Channel for Scripted {
    fn name(&self) -> &'static str {
        "telegram"
    }

    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn send(&mut self, _address: &str, _html: &str) -> Outcome {
        if self.0.is_empty() {
            Outcome::Delivered
        } else {
            self.0.remove(0)
        }
    }

    fn min_interval(&self, _address: &str) -> iron_domain::time::Millis {
        ms(1_000)
    }
}

#[test]
fn req_ntf_016_retry_after_is_capped_at_one_hour_and_never_overflows() {
    let tg = FakeTelegram::start();
    let only_op = "recipients:\n  op:\n    telegram: 42\npolicies:\n  critical:\n    - notify: [op]\n";
    let mut site = Site::new("retry_cap", only_op, telegram(&tg.base()), Settings::default());
    for seconds in ["1000000000", "9223372036854775807"] {
        tg.reply(Reply::Status(
            429,
            format!(r#"{{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{{"retry_after":{seconds}}}}}"#),
        ));
    }
    site.active("high", T0);
    site.pump(T0);
    site.pump(T0 + HOUR - 1);
    assert_eq!(op(&tg.take()), 1);
    site.pump(T0 + HOUR);
    site.pump(T0 + 2 * HOUR - 1);
    assert_eq!(op(&tg.take()), 1, "the second, absurd retry_after is capped too");
    site.pump(T0 + 2 * HOUR);
    assert_eq!(op(&tg.take()), 1);

    let error = "Too Many Requests".to_string();
    let channel =
        Scripted(vec![Outcome::RetryAfter { after: ms(i64::MAX), error: error.clone() }, Outcome::RetryAfter { after: ms(-5), error }]);
    let mut site = Site::new("retry_overflow", only_op, Box::new(channel), Settings::default());
    site.active("high", T0);
    site.pump(T0);
    assert_eq!(site.next_wake(T0), Some(T0 + HOUR), "a channel's own value is capped as well");
    site.pump(i64::MAX - 10);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 1, "a negative wait still paces");
    site.pump(i64::MAX - 1);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 1, "time near the end of i64 saturates instead of wrapping");
    site.pump(i64::MAX);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 0);
}

#[test]
fn req_ntf_023_entries_survive_a_failed_store_commit() {
    let tg = FakeTelegram::start();
    let settings = Settings { busy_timeout: std::time::Duration::from_millis(10), ..Settings::default() };
    let mut site = Site::new("busy", NOTIFICATIONS, telegram(&tg.base()), settings);
    let blocker = rusqlite::Connection::open(site.dir.join(DB)).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    site.active("high", T0);
    assert!(site.dispatch.pump(at(T0)).is_err(), "the queue is locked");
    blocker.execute_batch("COMMIT").unwrap();
    site.active("low", T0 + SECOND);
    site.pump(T0 + SECOND);
    let text = tg.take().iter().map(Request::text).collect::<Vec<_>>().join("\n");
    assert!(text.contains("P1 ACTIVE") && text.contains("P2 ACTIVE"), "the entry taken before the failure is not lost: {text}");
}

#[test]
fn req_ntf_008_023_a_full_inbox_stops_collecting_and_the_journal_fills_the_gap() {
    let tg = FakeTelegram::start();
    let settings = Settings { inbox_limit: 2, ..Settings::default() };
    let mut site = Site::new("inbox", NOTIFICATIONS, telegram(&tg.base()), settings);
    site.active("high", T0);
    site.active("low", T0 + 1);
    assert!(!site.dispatch.behind());
    site.rtn("high", T0 + 2);
    site.active("low_low", T0 + 3);
    assert!(site.dispatch.behind(), "the third entry found the inbox full");
    site.pump(T0 + 3);
    assert!(site.dispatch.take_events().contains(&Event::Behind));
    let first = tg.take().iter().map(Request::text).collect::<Vec<_>>().join("\n");
    assert!(first.contains("P1 ACTIVE") && !first.contains("RETURNED"), "{first}");
    assert_eq!(site.dispatch.catch_up(&site.journal).unwrap(), 2);
    assert!(!site.dispatch.behind());
    site.pump(T0 + 2 * SECOND);
    let text = tg.take().iter().map(Request::text).collect::<Vec<_>>().join("\n");
    assert!(text.contains("P1 RETURNED TO NORMAL"), "{text}");
}

#[test]
fn req_ntf_014_017_a_rejected_combined_message_is_retried_one_by_one() {
    let tg = FakeTelegram::start();
    let mut site = Site::new("split", NOTIFICATIONS, telegram(&closed_port()), Settings::default());
    site.active("high", T0);
    site.active("low", T0 + 1);
    site.rtn("high", T0 + 2);
    site.pump(T0 + 2);
    assert_eq!(site.dispatch.health("telegram").unwrap().queued, 3);
    site.reopen(telegram(&tg.base()));
    tg.reject_containing("P2 ACTIVE");
    site.pump(T0 + MINUTE);
    assert_eq!(tg.take().len(), 1);
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert_eq!((health.queued, health.undeliverable), (3, 0), "one bad member does not take the batch down");
    let mut singles = Vec::new();
    for i in 1..=3 {
        site.pump(T0 + MINUTE + i * SECOND);
        singles.extend(tg.take().iter().map(Request::text));
    }
    assert_eq!(singles.len(), 3);
    assert!(singles[0].contains("P1 ACTIVE") && singles[1].contains("P2 ACTIVE") && singles[2].contains("P1 RETURNED"), "{singles:?}");
    let health = site.dispatch.health("telegram").unwrap().clone();
    assert_eq!((health.queued, health.undeliverable, health.delivered), (0, 1, 2));

    site.active("high", T0 + 2 * MINUTE);
    site.rtn("high", T0 + 2 * MINUTE + 1);
    site.pump(T0 + 2 * MINUTE + 1);
    assert_eq!(tg.take().len(), 1, "combining resumes after the rejected batch");
}

#[test]
fn req_ntf_014_017_a_rejected_member_sent_with_the_dropped_notice_is_retried_alone() {
    let tg = FakeTelegram::start();
    let settings = Settings { queue_limit: 1, ..Settings::default() };
    let mut site = Site::new("notice_split", NOTIFICATIONS, telegram(&closed_port()), settings);
    site.active("high", T0);
    site.active("low", T0 + 1);
    site.pump(T0 + 1);
    assert_eq!(site.dispatch.health("telegram").unwrap().dropped, 1);
    site.reopen(telegram(&tg.base()));
    tg.reject_containing("P1 ACTIVE");
    site.pump(T0 + MINUTE);
    let first = tg.take();
    assert!(first.len() == 1 && first[0].text().contains("dropped"), "the notice rides with the member");
    assert_eq!(site.dispatch.health("telegram").unwrap().undeliverable, 0, "the member is not condemned with the notice");
    site.pump(T0 + MINUTE + SECOND);
    let alone = tg.take();
    assert!(alone.len() == 1 && alone[0].text().contains("P1 ACTIVE") && !alone[0].text().contains("dropped"), "{alone:?}");
    assert_eq!(site.dispatch.health("telegram").unwrap().undeliverable, 1);

    tg.reject_containing("never matches");
    site.rtn("high", T0 + 2 * MINUTE);
    site.pump(T0 + 2 * MINUTE);
    let all: Vec<String> = tg.take().iter().map(Request::text).collect();
    let text = all[0].clone();
    assert!(text.starts_with("<b>1 earlier notification") && text.contains("P1 RETURNED TO NORMAL"), "the notice still arrives: {text}");
}

#[test]
fn req_ntf_020_a_token_at_the_description_length_limit_is_never_cut_and_leaked() {
    let tg = FakeTelegram::start();
    let only_op = "recipients:\n  op:\n    telegram: 42\npolicies:\n  critical:\n    - notify: [op]\n";
    let mut site = Site::new("straddle", only_op, telegram(&tg.base()), Settings::default());
    let prefix = "x".repeat(300 - "HTTP 401: ".len() - 10);
    tg.reply(Reply::Status(401, format!(r#"{{"ok":false,"error_code":401,"description":"{prefix}{TOKEN}"}}"#)));
    site.active("high", T0);
    site.pump(T0);
    let error = site.dispatch.health("telegram").unwrap().last_error.clone().unwrap();
    assert!(!error.contains(&TOKEN[..10]) && !error.contains("123456789"), "a cut token leaked: {error}");
    assert!(error.contains("<IRON_TEL"), "{error}");
}
