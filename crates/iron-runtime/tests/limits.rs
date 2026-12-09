mod common;

use std::time::{Duration, Instant};

use common::{get, known, plant, request, start};
use futures_util::{SinkExt, StreamExt};
use iron_server::api::{HEADER_READ_TIMEOUT, MAX_CONNECTIONS, MAX_MESSAGE_BYTES, MAX_SOCKETS};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

async fn websocket(address: std::net::SocketAddr) -> Result<tokio_tungstenite::WebSocketStream<TcpStream>, String> {
    let stream = TcpStream::connect(address).await.unwrap();
    tokio_tungstenite::client_async(format!("ws://{address}/api/v1/ws"), stream).await.map(|(ws, _)| ws).map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_013_a_client_that_never_finishes_its_header_is_disconnected() {
    let f = plant("header");
    let site = start(&f).await;
    let mut stream = TcpStream::connect(site.address).await.unwrap();
    stream.write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\n").await.unwrap();
    let began = Instant::now();
    let mut rest = Vec::new();
    let read = tokio::time::timeout(HEADER_READ_TIMEOUT * 3, stream.read_to_end(&mut rest)).await;
    assert!(read.is_ok(), "the server closed the connection");
    assert!(began.elapsed() >= HEADER_READ_TIMEOUT - Duration::from_millis(500), "not before the header timeout");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_013_req_dep_005_a_half_open_connection_does_not_hold_the_shutdown() {
    let f = plant("halfopen");
    let site = start(&f).await;
    known(site.address, "plant.level").await;
    let mut stream = TcpStream::connect(site.address).await.unwrap();
    stream.write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\n").await.unwrap();
    let mut slow = TcpStream::connect(site.address).await.unwrap();
    slow.write_all(b"POST /api/v1/alarms/plant.level/high/acknowledge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let began = Instant::now();
    tokio::time::timeout(Duration::from_secs(15), site.shutdown())
        .await
        .expect("shutdown finishes while clients hold connections")
        .unwrap();
    assert!(began.elapsed() < Duration::from_secs(12), "{:?}", began.elapsed());
    drop((stream, slow));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_013_websockets_are_capped_in_number_and_message_size() {
    let f = plant("wslimits");
    let site = start(&f).await;
    let a = site.address;
    let mut held = Vec::new();
    for _ in 0..MAX_SOCKETS {
        held.push(websocket(a).await.expect("within the limit"));
    }
    let refused = websocket(a).await.expect_err("one more is refused");
    assert!(refused.contains("503"), "{refused}");
    let busy = request(
        a,
        "GET",
        "/api/v1/ws",
        &[
            ("Upgrade", "websocket"),
            ("Connection", "Upgrade"),
            ("Sec-WebSocket-Version", "13"),
            ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ],
        None,
    )
    .await;
    assert_eq!((busy.status, busy.json()["error"]["code"].clone()), (503, json!("busy")));
    let mut big = held.pop().unwrap();
    big.next().await.unwrap().unwrap();
    let huge = format!("{{\"type\":\"subscribe\",\"tags\":[\"{}\"]}}", "x".repeat(MAX_MESSAGE_BYTES + 1));
    let _ = big.send(Message::text(huge)).await;
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match big.next().await {
                Some(Ok(Message::Close(frame))) => return frame.map(|f| u16::from(f.code)),
                Some(Ok(_)) => {}
                None | Some(Err(_)) => return None,
            }
        }
    })
    .await
    .expect("the oversized message ends the connection");
    assert!(matches!(ended, Some(1009) | None), "{ended:?}");
    drop(big);
    let mut again = None;
    for _ in 0..50 {
        if let Ok(ws) = websocket(a).await {
            again = Some(ws);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(again.is_some(), "a closed WebSocket frees its place");
    let mut ws = again.unwrap();
    ws.next().await.unwrap().unwrap();
    ws.send(Message::text(json!({ "type": "subscribe", "tags": ["_iron.local.invented"] }).to_string())).await.unwrap();
    let answer: serde_json::Value = match ws.next().await.unwrap().unwrap() {
        Message::Text(t) => serde_json::from_str(t.as_str()).unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!((answer["code"].clone(), answer["tags"].clone()), (json!("unknown_tag"), json!(["_iron.local.invented"])));
    drop(held);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_013_http_connections_are_capped() {
    let f = plant("httplimit");
    let site = start(&f).await;
    let a = site.address;
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(TcpStream::connect(a).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let answer = get(a, "/api/v1/health").await;
    assert_eq!((answer.status, answer.json()["error"]["code"].clone()), (503, json!("busy")));
    drop(held);
    let mut healthy = false;
    for _ in 0..50 {
        if get(a, "/api/v1/health").await.status == 200 {
            healthy = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(healthy, "closed connections free their places");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_014_every_error_carries_the_json_envelope() {
    let f = plant("envelope");
    let site = start(&f).await;
    let a = site.address;
    let cases = [
        (request(a, "GET", "/api/v1/nothing", &[], None).await, 404, "not_found"),
        (request(a, "GET", "/missing.js", &[], None).await, 404, "not_found"),
        (request(a, "GET", "/api/v1/alarms/plant.level/high/acknowledge", &[], None).await, 405, "method_not_allowed"),
        (request(a, "DELETE", "/api/v1/tags", &[], None).await, 405, "method_not_allowed"),
    ];
    for (answer, status, code) in cases {
        assert_eq!(answer.status, status, "{}", answer.body);
        assert_eq!(answer.header("content-type").as_deref(), Some("application/json"), "{}", answer.body);
        assert_eq!(answer.json()["error"]["code"], code, "{}", answer.body);
    }
    let big = format!("{{\"reason\":\"{}\"}}", "x".repeat(3 * 1024 * 1024));
    let large = request(a, "POST", "/api/v1/alarms/plant.level/high/shelve", &[("Content-Type", "application/json")], Some(&big)).await;
    assert_eq!((large.status, large.json()["error"]["code"].clone()), (413, json!("too_large")), "{}", large.body);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_013_a_body_that_does_not_arrive_is_answered_408_and_the_connection_freed() {
    let f = plant("slowbody");
    let site = start(&f).await;
    let mut stream = TcpStream::connect(site.address).await.unwrap();
    let head = format!(
        "POST /api/v1/alarms/plant.level/high/acknowledge HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{{",
        site.address
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let began = Instant::now();
    let mut answer = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), stream.read_to_end(&mut answer)).await.expect("the server answers and closes").unwrap();
    let answer = String::from_utf8_lossy(&answer);
    assert!(answer.starts_with("HTTP/1.1 408"), "{answer}");
    assert!(answer.contains(r#""code":"timeout""#), "{answer}");
    assert!(began.elapsed() >= iron_server::api::BODY_READ_TIMEOUT - Duration::from_millis(500));
    site.shutdown().await.unwrap();
}
