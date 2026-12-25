mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{eventually, fixture, get, known, plant, plant_alarms, start};
use futures_util::{SinkExt, StreamExt};
use iron_transport::{Mark, SystemClock};
use serde_json::{json, Value};
use tokio::net::{TcpSocket, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

type Socket = WebSocketStream<TcpStream>;

async fn connect(address: SocketAddr, receive_buffer: Option<u32>) -> Socket {
    let socket = TcpSocket::new_v4().unwrap();
    if let Some(size) = receive_buffer {
        socket.set_recv_buffer_size(size).unwrap();
    }
    let stream = socket.connect(address).await.unwrap();
    let (ws, _) = tokio_tungstenite::client_async(format!("ws://{address}/api/v1/ws"), stream).await.unwrap();
    ws
}

async fn receive(ws: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(10), ws.next()).await.expect("a message within 10 s").expect("the socket is open").unwrap()
}

async fn any_message(ws: &mut Socket) -> Value {
    loop {
        match receive(ws).await {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("expected a JSON message, got {other:?}"),
        }
    }
}

async fn json_message(ws: &mut Socket) -> Value {
    loop {
        let message = any_message(ws).await;
        if message["type"] != "alive" {
            return message;
        }
    }
}

async fn closed_with(ws: &mut Socket) -> u16 {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), ws.next()).await.expect("closed within 10 s") {
            Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
            Some(Ok(Message::Close(None))) | None | Some(Err(_)) => return 0,
            Some(Ok(_)) => {}
        }
    }
}

async fn subscribe(ws: &mut Socket, tags: &[&str], alarms: bool) {
    let message = json!({ "type": "subscribe", "tags": tags, "alarms": alarms }).to_string();
    ws.send(Message::text(message)).await.unwrap();
}

async fn unacknowledged(address: SocketAddr) {
    eventually("the level alarm", || async {
        let listed = get(address, "/api/v1/alarms").await.json();
        (plant_alarms(&listed)[0]["state"] == "UNACK_ACTIVE").then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_010_req_rws_007_the_websocket_accepts_nothing_but_subscribe() {
    let f = plant("ws-readonly");
    let site = start(&f).await;
    let a = site.address;
    unacknowledged(a).await;
    let attempts = [
        Message::text(json!({ "type": "acknowledge", "tag": "plant.level", "alarm": "high" }).to_string()),
        Message::text(json!({ "type": "command", "command": "plant.pump_start" }).to_string()),
        Message::text(json!({ "type": "subscribe", "tags": "plant.level" }).to_string()),
        Message::text("not json"),
        Message::binary(vec![1, 2, 3]),
    ];
    for attempt in attempts {
        let mut ws = connect(a, None).await;
        assert_eq!(json_message(&mut ws).await["type"], "hello");
        ws.send(attempt.clone()).await.unwrap();
        assert_eq!(closed_with(&mut ws).await, 1008, "{attempt:?}");
    }
    let listed = get(a, "/api/v1/alarms").await.json();
    assert_eq!(plant_alarms(&listed)[0]["state"], "UNACK_ACTIVE", "nothing sent on the socket changed alarm state");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_011_a_subscription_gets_a_snapshot_then_every_change() {
    let f = plant("ws-snapshot");
    let site = start(&f).await;
    let a = site.address;
    known(a, "plant.temperature").await;
    unacknowledged(a).await;
    let mut ws = connect(a, None).await;
    let hello = json_message(&mut ws).await;
    assert_eq!((hello["type"].clone(), hello["protocol"].clone()), (json!("hello"), json!(1)));
    subscribe(&mut ws, &["plant.temperature", "plant.pump"], true).await;
    let snapshot = json_message(&mut ws).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert!(snapshot["tags"].as_object().unwrap().contains_key("plant.pump"));
    assert_eq!(snapshot["tags"]["plant.pump"], Value::Null, "an unknown tag is null in the snapshot");
    let first = snapshot["tags"]["plant.temperature"]["ts"].as_i64().expect("the temperature has a state");
    assert_eq!(plant_alarms(&snapshot).as_array().unwrap().len(), 1);
    assert_eq!(plant_alarms(&snapshot)[0]["state"], "UNACK_ACTIVE");
    assert_eq!(snapshot["flood"], json!([]));
    let mut seen = vec![first];
    for _ in 0..10 {
        let update = json_message(&mut ws).await;
        assert_eq!(update["type"], "tag", "{update}");
        assert_eq!(update["tag"], "plant.temperature");
        assert_eq!(update["coalesced"], 0);
        seen.push(update["state"]["ts"].as_i64().unwrap());
    }
    let last = *seen.last().unwrap();
    let history = get(a, &format!("/api/v1/history?tag=plant.temperature&from={first}&to={}", last + 1)).await.json();
    let stored: Vec<i64> = history["items"].as_array().unwrap().iter().map(|i| i["ts"].as_i64().unwrap()).collect();
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "each change is newer than the one before: {seen:?}");
    assert!(seen.iter().all(|ts| stored.contains(ts)), "every change is a committed sample: {seen:?} vs {stored:?}");
    assert_eq!(stored.last(), seen.last(), "the latest committed state was delivered");
    subscribe(&mut ws, &["plant.temperature", "plant.nothing"], false).await;
    let mut refused = None;
    for _ in 0..20 {
        let message = json_message(&mut ws).await;
        if message["type"] == "error" {
            refused = Some(message);
            break;
        }
        assert_eq!(message["type"], "tag", "the old subscription keeps flowing: {message}");
    }
    let refused = refused.expect("an error for the unknown tag");
    assert_eq!((refused["code"].clone(), refused["tags"].clone()), (json!("unknown_tag"), json!(["plant.nothing"])));
    assert_eq!(json_message(&mut ws).await["tag"], "plant.temperature", "the current subscription stays as it was");
    subscribe(&mut ws, &["plant.doubled"], false).await;
    let replaced = loop {
        let message = json_message(&mut ws).await;
        if message["type"] == "snapshot" {
            break message;
        }
    };
    assert_eq!(replaced["tags"].as_object().unwrap().keys().collect::<Vec<_>>(), ["plant.doubled"]);
    assert!(replaced.get("alarms").is_none());
    for _ in 0..5 {
        let message = json_message(&mut ws).await;
        assert_eq!(message["tag"], "plant.doubled", "a later subscribe replaces the earlier one: {message}");
    }
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_032_a_socket_with_nothing_to_say_still_says_it_is_alive() {
    let f = plant("ws-alive");
    let site = start(&f).await;
    let mut ws = connect(site.address, None).await;
    assert_eq!(json_message(&mut ws).await["type"], "hello");
    subscribe(&mut ws, &[], false).await;
    assert_eq!(json_message(&mut ws).await["type"], "snapshot");
    let mut previous = 0;
    for _ in 0..3 {
        let message = tokio::time::timeout(Duration::from_secs(5), any_message(&mut ws))
            .await
            .expect("a quiet socket speaks before a client gives up on it");
        assert_eq!(message["type"], "alive", "{message}");
        let now = message["now"].as_i64().unwrap();
        assert!(now > previous, "{message}");
        previous = now;
        assert!(Mark::now(&SystemClock).accepts(message["mark"].as_str().unwrap()), "{message}");
    }
    site.shutdown().await.unwrap();
}

const FAST: &str = r#"
fast:
  a:
    source: sim://sine:0:100:1s
    type: float64
    unit: "1"
    scan_rate: 2ms
    range: [0, 100]
  b:
    source: sim://sine:0:100:2s
    type: float64
    unit: "1"
    scan_rate: 2ms
    range: [0, 100]
  c:
    source: sim://sine:0:100:3s
    type: float64
    unit: "1"
    scan_rate: 2ms
    range: [0, 100]
  d:
    source: sim://sine:0:100:5s
    type: float64
    unit: "1"
    scan_rate: 2ms
    range: [0, 100]
"#;

#[tokio::test(flavor = "multi_thread")]
async fn req_api_012_a_slow_client_gets_the_latest_state_coalesced() {
    let f = fixture("ws-slow", &[("config/tags/fast.yaml", FAST)]);
    let site = start(&f).await;
    let a = site.address;
    let tags = ["fast.a", "fast.b", "fast.c", "fast.d"];
    for tag in tags {
        known(a, tag).await;
    }
    let mut ws = connect(a, Some(1024)).await;
    json_message(&mut ws).await;
    subscribe(&mut ws, &tags, false).await;
    json_message(&mut ws).await;
    let paused = common::now_ms();
    eventually("enough updates to overflow every buffer between server and client", || async {
        let mut produced = 0;
        for tag in tags {
            let history = get(a, &format!("/api/v1/history?tag={tag}&from={paused}&to={}", common::now_ms())).await.json();
            produced += history["items"].as_array().map_or(0, Vec::len);
        }
        (produced >= 6000).then_some(())
    })
    .await;
    let mut coalesced = 0;
    let mut last = std::collections::HashMap::new();
    for _ in 0..4000 {
        let update = json_message(&mut ws).await;
        let tag = update["tag"].as_str().unwrap().to_string();
        let ts = update["state"]["ts"].as_i64().unwrap();
        if let Some(previous) = last.insert(tag.clone(), ts) {
            assert!(ts > previous, "{tag}: an update is never older than the one before it");
        }
        coalesced += update["coalesced"].as_u64().unwrap();
    }
    assert!(coalesced > 0, "a client that did not read while 6000 updates were produced missed updates, counted in coalesced");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_036_a_shutdown_in_the_middle_of_a_message_still_says_why_it_closes() {
    let long = "x".repeat(4_000_000);
    let tags = format!(
        "plant:\n  level:\n    source: \"sim://sine:40:60:60s\"\n    type: float64\n    unit: m\n    range: [0, 100]\n    alarms:\n      high: {{ limit: 10, priority: 2, message: \"{long}\", cause: \"{long}\" }}\n"
    );
    let f = fixture("ws-close-mid-message", &[("config/tags/plant.yaml", &tags)]);
    let site = start(&f).await;
    let mut ws = connect(site.address, Some(65536)).await;
    assert_eq!(json_message(&mut ws).await["type"], "hello");
    subscribe(&mut ws, &[], true).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let stopping = tokio::spawn(site.shutdown());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(closed_with(&mut ws).await, 1001);
    stopping.await.unwrap().unwrap();
}
