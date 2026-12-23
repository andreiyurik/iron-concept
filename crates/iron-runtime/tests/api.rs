mod common;

use common::{eventually, get, known, now_ms, plant, plant_alarms, post, request, start};
use iron_domain::history::{Item, Width};
use iron_domain::path::TagPath;
use iron_historian::{SqliteHistorian, Storage};
use iron_server::{AlarmJournal, Record};
use iron_testkit::time::{at, ms};
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread")]
async fn req_api_002_a_foreign_host_is_refused_and_loopback_hosts_are_served() {
    let f = plant("host");
    let site = start(&f).await;
    let a = site.address;
    let wrong_port = format!("127.0.0.1:{}", a.port().wrapping_add(1));
    for host in ["evil.example", "evil.example:4000", "192.168.1.10:4000", "127.0.0.1.evil.example", "localhost:x", &wrong_port, "[::1]x"] {
        let answer = request(a, "GET", "/api/v1/health", &[("Host", host)], None).await;
        assert_eq!(answer.status, 421, "{host}");
        assert_eq!(answer.json()["error"]["code"], "host", "{host}");
    }
    let port = a.port().to_string();
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}"), "localhost".to_string(), format!("[::1]:{port}")] {
        let answer = request(a, "GET", "/api/v1/health", &[("Host", &host)], None).await;
        assert_eq!(answer.status, 200, "{host}");
        assert_eq!(answer.json(), json!({ "status": "ok", "api": 1 }));
    }
    let absolute = request(a, "GET", &format!("http://{a}/api/v1/health"), &[], None).await;
    assert_eq!((absolute.status, absolute.json()["error"]["code"].clone()), (400, json!("absolute_uri")));
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_003_a_post_needs_json_and_a_foreign_origin_is_refused() {
    let f = plant("origin");
    let site = start(&f).await;
    let a = site.address;
    eventually("the level alarm", || async {
        let listed = get(a, "/api/v1/alarms").await.json();
        (plant_alarms(&listed)[0]["state"] == "UNACK_ACTIVE").then_some(())
    })
    .await;
    let path = "/api/v1/alarms/plant.level/high/acknowledge";
    let plain = request(a, "POST", path, &[("Content-Type", "text/plain")], Some("{}")).await;
    assert_eq!((plain.status, plain.json()["error"]["code"].clone()), (415, json!("content_type")));
    let foreign = request(a, "POST", path, &[("Content-Type", "application/json"), ("Origin", "http://evil.example")], Some("{}")).await;
    assert_eq!((foreign.status, foreign.json()["error"]["code"].clone()), (403, json!("origin")));
    let upgrade = request(
        a,
        "GET",
        "/api/v1/ws",
        &[
            ("Origin", "http://evil.example"),
            ("Upgrade", "websocket"),
            ("Connection", "Upgrade"),
            ("Sec-WebSocket-Version", "13"),
            ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ],
        None,
    )
    .await;
    assert_eq!(upgrade.status, 403);
    let alarms = get(a, "/api/v1/alarms").await.json();
    assert_eq!(plant_alarms(&alarms)[0]["unacknowledged"], true, "a refused request changed nothing");
    let own = format!("http://{a}");
    let same = request(a, "POST", path, &[("Content-Type", "application/json"), ("Origin", &own)], Some("{}")).await;
    assert_eq!(same.status, 200, "{}", same.body);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_004_tags_lists_every_configured_tag() {
    let f = plant("tags");
    let site = start(&f).await;
    let tags = get(site.address, "/api/v1/tags").await.json();
    assert_eq!(tags["site"], "plant");
    let paths: Vec<&str> = tags["tags"].as_array().unwrap().iter().map(|t| t["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["plant.doubled", "plant.level", "plant.pump", "plant.temperature"]);
    let level = &tags["tags"][1];
    assert_eq!(
        level,
        &json!({
            "path": "plant.level", "area": "plant", "type": "float64", "unit": "%", "description": null,
            "range": [0.0, 100.0], "decimals": 1, "origin": "source", "simulated": true,
            "alarms": [{ "name": "high", "priority": 2, "message": "Level high", "limit": 80.0 }]
        })
    );
    assert_eq!(tags["tags"][0]["origin"], "derived");
    assert_eq!(tags["tags"][3]["description"], "Reactor temperature");
    assert_eq!(tags["tags"][2]["unit"], Value::Null);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_005_current_answers_the_engine_state_and_null_for_unknown() {
    let f = plant("current");
    let site = start(&f).await;
    let a = site.address;
    let level = known(a, "plant.level").await;
    assert_eq!(level["quality"], "GOOD");
    assert_eq!(level["clock_suspect"], false);
    assert!(level["ts"].as_i64().unwrap() <= now_ms());
    let all = get(a, "/api/v1/current").await.json();
    let names: Vec<&String> = all["tags"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["plant.doubled", "plant.level", "plant.pump", "plant.temperature"]);
    assert_eq!(all["tags"]["plant.pump"], Value::Null, "a tag never acquired is unknown");
    let missing = get(a, "/api/v1/current?tag=plant.nothing").await;
    assert_eq!((missing.status, missing.json()["error"]["code"].clone()), (404, json!("unknown_tag")));
    let invented = get(a, "/api/v1/current?tag=_iron.local.invented").await;
    assert_eq!((invented.status, invented.json()["error"]["code"].clone()), (404, json!("unknown_tag")), "only system tags that exist");
    let encoded = get(a, "/api/v1/current?tag=plant%2Elevel").await.json();
    assert_eq!(encoded["tags"].as_object().unwrap().keys().collect::<Vec<_>>(), ["plant.level"]);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_006_history_answers_exactly_the_historian_items_and_buckets() {
    let f = plant("history");
    let site = start(&f).await;
    let a = site.address;
    let first = known(a, "plant.temperature").await["ts"].as_i64().unwrap();
    let (from, to) = (first - 1000, first + 1500);
    let reader = SqliteHistorian::open(
        &f.data.join("historian.db"),
        iron_domain::history::Retention::default(),
        iron_domain::history::InForce { default: ms(120_000), tags: Default::default() },
    )
    .unwrap();
    let tag = TagPath::parse("plant.temperature").unwrap();
    eventually("a sample stored at or after the end of the window, so every sample inside it is stored", || async {
        let after = reader.raw(&tag, at(to), at(to + 60_000)).unwrap();
        after.iter().any(|item| matches!(item, Item::Value { carried: false, .. })).then_some(())
    })
    .await;
    let answer = get(a, &format!("/api/v1/history?tag=plant.temperature&from={from}&to={to}")).await.json();
    assert_eq!((answer["tag"].clone(), answer["width"].clone()), (json!("plant.temperature"), json!("raw")));
    let items = answer["items"].as_array().unwrap();
    let stored = reader.raw(&tag, at(from), at(to)).unwrap();
    assert!(stored.len() > 5, "the simulator fed the historian: {}", stored.len());
    assert_eq!(items.len(), stored.len());
    for (item, s) in items.iter().zip(&stored) {
        let Item::Value { sample, carried } = s else { panic!("only values here: {s:?}") };
        assert_eq!(item["kind"], "value");
        assert_eq!(item["ts"], sample.ts.epoch_ms());
        assert_eq!(item["value"].as_f64(), sample.value);
        assert_eq!(item["quality"], "GOOD");
        assert_eq!(item["carried"], *carried);
    }
    let (day_from, day_to) = (Width::OneMinute.floor(at(from)).epoch_ms() - 600_000, to);
    let rollup = get(a, &format!("/api/v1/history?tag=plant.temperature&from={day_from}&to={day_to}&width=1m")).await.json();
    let buckets = rollup["buckets"].as_array().unwrap();
    let expected = reader.rollups(&tag, Width::OneMinute, at(day_from), at(day_to)).unwrap();
    assert_eq!(buckets.len(), expected.len());
    for (b, e) in buckets.iter().zip(&expected) {
        assert_eq!(
            (b["start"].as_i64(), b["covered"].as_i64(), b["count"].as_u64()),
            (Some(e.start.epoch_ms()), Some(e.covered.as_ms()), Some(e.count))
        );
    }
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_007_history_refuses_unbounded_or_malformed_queries() {
    let f = plant("bounds");
    let site = start(&f).await;
    let a = site.address;
    let now = now_ms();
    for (query, status, code) in [
        (format!("tag=plant.level&from={now}&to={now}"), 400, "bad_query"),
        (format!("tag=plant.level&from={}&to={now}", now - 86_400_001), 400, "range_too_long"),
        (format!("tag=plant.level&from={}&to={now}&width=1m", now - 60_000 * 10_001), 400, "range_too_long"),
        (format!("tag=plant.level&from={}&to={now}&width=2m", now - 1), 400, "bad_query"),
        (format!("tag=plant.level&to={now}"), 400, "bad_query"),
        (format!("tag=plant.nothing&from={}&to={now}", now - 1), 404, "unknown_tag"),
        (format!("tag=plant.level&from={}&to={}", i64::MIN, i64::MAX), 400, "range_too_long"),
        (format!("tag=plant.level&from={}&to={}&width=1d", i64::MIN, i64::MAX), 400, "range_too_long"),
        (format!("tag=plant.level&from={}&to={}&width=1m", -1, i64::MAX), 400, "range_too_long"),
    ] {
        let answer = get(a, &format!("/api/v1/history?{query}")).await;
        assert_eq!((answer.status, answer.json()["error"]["code"].clone()), (status, json!(code)), "{query}");
    }
    let day = get(a, &format!("/api/v1/history?tag=plant.level&from={}&to={now}", now - 86_400_000)).await;
    assert_eq!(day.status, 200, "exactly one day is allowed");
    known(a, "_iron.local.link.online").await;
    let system = get(a, &format!("/api/v1/history?tag=_iron.local.link.online&from={}&to={}", now - 60_000, now_ms() + 1_000)).await;
    assert_eq!(system.status, 200, "a system tag the server received is readable: {}", system.body);
    let unseen = get(a, &format!("/api/v1/history?tag=_iron.local.nothing&from={}&to={now}", now - 1)).await;
    assert_eq!(unseen.status, 404, "a system tag never received is unknown");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_008_alarms_lists_every_configured_alarm_with_its_state() {
    let f = plant("alarms");
    let site = start(&f).await;
    let a = site.address;
    let listed = get(a, "/api/v1/alarms").await.json();
    assert_eq!(listed["flood"], json!([]));
    let alarms = plant_alarms(&listed);
    assert_eq!(alarms.as_array().unwrap().len(), 1);
    assert!(listed["alarms"].as_array().unwrap().iter().any(|a| a["tag"] == "_iron.server.historian.full" && a["alarm"] == "full"));
    assert_eq!(alarms[0]["tag"], "plant.level");
    assert_eq!(alarms[0]["alarm"], "high");
    assert_eq!(alarms[0]["message"], "Level high");
    let active = eventually("the level alarm", || async {
        let listed = get(a, "/api/v1/alarms").await.json();
        Some(plant_alarms(&listed)[0].clone()).filter(|v| v["active"] == true)
    })
    .await;
    assert_eq!(active["state"], "UNACK_ACTIVE");
    assert_eq!(active["annunciated"], true);
    assert!(active["since"].as_i64().is_some_and(|ts| ts > 0), "{active}");
    assert_eq!(active["shelved_until"], Value::Null);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_009_req_sec_019_without_a_session_alarm_actions_go_to_the_journal_as_local_admin_under_sim() {
    let f = plant("act");
    let site = start(&f).await;
    let a = site.address;
    eventually("the level alarm", || async {
        let listed = get(a, "/api/v1/alarms").await.json();
        (plant_alarms(&listed)[0]["state"] == "UNACK_ACTIVE").then_some(())
    })
    .await;
    let base = "/api/v1/alarms/plant.level/high";
    let ack = post(a, &format!("{base}/acknowledge"), "{}").await;
    assert_eq!(ack.status, 200, "{}", ack.body);
    assert_eq!(ack.json()["alarm"]["state"], "ACK_ACTIVE");
    let again = post(a, &format!("{base}/acknowledge"), "{}").await;
    assert_eq!((again.status, again.json()["error"]["code"].clone()), (409, json!("not_unacknowledged")));
    let shelved = post(a, &format!("{base}/shelve"), r#"{"duration_ms":60000,"reason":"sensor fouled"}"#).await;
    assert_eq!(shelved.status, 200, "{}", shelved.body);
    assert!(shelved.json()["alarm"]["shelved_until"].as_i64().is_some());
    assert_eq!(shelved.json()["alarm"]["annunciated"], false);
    let no_reason = post(a, &format!("{base}/unshelve"), "[]").await;
    assert_eq!(no_reason.status, 400);
    let unshelved = post(a, &format!("{base}/unshelve"), "{}").await;
    assert_eq!(unshelved.status, 200);
    let unknown = post(a, "/api/v1/alarms/plant.level/low/acknowledge", "{}").await;
    assert_eq!((unknown.status, unknown.json()["error"]["code"].clone()), (404, json!("unknown_alarm")));
    let bad = post(a, &format!("{base}/shelve"), r#"{"reason":"no duration"}"#).await;
    assert_eq!(bad.status, 400);
    let nonsense = post(a, &format!("{base}/explode"), "{}").await;
    assert_eq!(nonsense.status, 400);
    site.shutdown().await.unwrap();
    let project = iron_config::check(&iron_config::load(&f.project).unwrap()).project;
    let journal = AlarmJournal::open(&f.data.join("alarms.db"), &project).unwrap();
    let actions: Vec<(String, String, String)> = journal
        .entries(0, 1000)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.record {
            Record::Alarm { change, actor: Some(actor), .. } => {
                Some((change.kind().to_string(), actor.identity, actor.role.name().to_string()))
            }
            _ => None,
        })
        .collect();
    let local = |kind: &str| (kind.to_string(), "local".to_string(), "admin".to_string());
    assert_eq!(actions, [local("acknowledged"), local("shelved"), local("unshelved")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_003_the_single_process_edge_is_local_and_owns_every_area() {
    let f = plant("edge");
    let site = start(&f).await;
    let online = known(site.address, "_iron.local.link.online").await;
    assert_eq!(online["value"], true);
    assert!(known(site.address, "plant.temperature").await.is_object(), "the edge acquires the plant area");
    site.shutdown().await.unwrap();
}

const MIMIC: &str = "<?xml version=\"1.0\"?>
<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\">
  <title>Plant overview</title><!-- <script>alert(1)</script> -->
  <text data-iron-tag=\"plant.level\" data-iron-format=\"%.0f %%\">--</text>
  <text>&lt;script&gt;alert(1)&lt;/script&gt;</text>
</svg>";

fn with_mimic(what: &str, svg: &str) -> common::Fixture {
    common::fixture(
        what,
        &[
            ("config/tags/plant.yaml", common::TAGS),
            ("config/connections.yaml", &common::connections(9)),
            ("config/mimics/overview.svg", svg),
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_023_mimics_are_listed_and_served_as_the_sanitized_svg() {
    let f = with_mimic("mimics", MIMIC);
    let site = start(&f).await;
    let a = site.address;
    let listed = get(a, "/api/v1/mimics").await.json();
    assert_eq!(listed, json!({ "mimics": [{ "name": "overview", "title": "Plant overview" }] }));
    let one = get(a, "/api/v1/mimics/overview").await;
    assert_eq!((one.status, one.header("content-type").as_deref()), (200, Some("image/svg+xml")));
    assert!(one.body.contains("data-iron-tag=\"plant.level\""), "{}", one.body);
    assert!(!one.body.contains("<?xml") && !one.body.contains("<script") && !one.body.contains("alert(1)</script"), "{}", one.body);
    let missing = get(a, "/api/v1/mimics/nothing").await;
    assert_eq!((missing.status, missing.json()["error"]["code"].clone()), (404, json!("unknown_mimic")));
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_023_a_project_without_mimics_lists_none() {
    let f = plant("no-mimics");
    let site = start(&f).await;
    assert_eq!(get(site.address, "/api/v1/mimics").await.json(), json!({ "mimics": [] }));
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_031_dashboards_are_served_whole_with_defaults_and_faceplates_filled() {
    let dashboard = "title: Plant\nwidgets:\n  - { type: heading, text: All }\n  - { type: faceplate, area: plant }\n";
    let own = "widgets: [{ type: trend, tags: [plant.level] }]\n";
    let f = common::fixture(
        "dashboards",
        &[
            ("config/tags/plant.yaml", common::TAGS),
            ("config/connections.yaml", &common::connections(9)),
            ("config/dashboards/overall.yaml", dashboard),
            ("config/dashboards/plant.yaml", own),
        ],
    );
    let site = start(&f).await;
    let trend = json!({ "type": "trend", "tags": ["plant.level"], "span": "1h", "title": null, "width": "half" });
    let widgets = json!([
        { "type": "heading", "text": "All", "title": null, "width": "full" },
        { "type": "faceplate", "area": "plant", "widgets": [trend], "title": null, "width": "half" },
    ]);
    let want = json!({ "dashboards": [
        { "name": "overall", "title": "Plant", "widgets": widgets },
        { "name": "plant", "title": null, "widgets": [trend] },
    ] });
    assert_eq!(get(site.address, "/api/v1/dashboards").await.json(), want);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_vis_009_a_mimic_with_script_handler_or_external_reference_never_reaches_a_browser() {
    for (name, hostile) in [
        ("script", "<script>alert(1)</script>"),
        ("handler", "<rect onload=\"alert(1)\" width=\"1\" height=\"1\"/>"),
        ("external", "<image href=\"https://evil.example/x.png\" width=\"1\" height=\"1\"/>"),
    ] {
        let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{hostile}</svg>");
        let f = with_mimic(&format!("hostile-{name}"), &svg);
        assert!(iron_runtime::start(common::options(&f)).await.is_err(), "{name}: the site started with a hostile mimic");
    }
}
