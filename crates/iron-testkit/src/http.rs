use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: String,
}

impl Answer {
    #[must_use]
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }

    #[must_use]
    pub fn json_or_dropped(&self) -> Value {
        if self.status == 0 && self.body.is_empty() {
            return Value::Null;
        }
        self.json()
    }

    #[must_use]
    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

#[must_use]
pub fn http_text(host: &str, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> String {
    let mut text = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("connection")) {
        text.push_str("Connection: close\r\n");
    }
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        text.push_str(&format!("Host: {host}\r\n"));
    }
    for (k, v) in headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    let body = body.unwrap_or_default();
    text.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    text
}

pub async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, text: &str) -> Answer {
    let _ = stream.write_all(text.as_bytes()).await;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw).await;
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Answer { status, head: head.to_string(), body: body.to_string() }
}

pub async fn request(address: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Answer {
    let stream = TcpStream::connect(address).await.unwrap();
    exchange(stream, &http_text(&address.to_string(), method, path, headers, body)).await
}

pub async fn get(address: SocketAddr, path: &str) -> Answer {
    request(address, "GET", path, &[], None).await
}

pub async fn post(address: SocketAddr, path: &str, body: &str) -> Answer {
    request(address, "POST", path, &[("Content-Type", "application/json")], Some(body)).await
}

pub async fn eventually<T, F, Fut>(what: &str, mut probe: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = probe().await {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub const PASSWORD: &str = "tractor-silo-47";

#[must_use]
pub fn credentials(name: &str, password: &str) -> String {
    format!(r#"{{"user":"{name}","password":"{password}"}}"#)
}

#[must_use]
pub fn cookie_of(answer: &Answer) -> String {
    answer
        .header("set-cookie")
        .unwrap_or_else(|| panic!("no cookie: {} {}", answer.head, answer.body))
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

pub async fn login(address: SocketAddr, name: &str) -> String {
    let answer = post(address, "/api/v1/login", &credentials(name, PASSWORD)).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    cookie_of(&answer)
}

pub async fn get_as(address: SocketAddr, cookie: &str, path: &str) -> Answer {
    request(address, "GET", path, &[("Cookie", cookie)], None).await
}

pub async fn post_as(address: SocketAddr, cookie: &str, path: &str, body: &str) -> Answer {
    request(address, "POST", path, &[("Content-Type", "application/json"), ("Cookie", cookie)], Some(body)).await
}
