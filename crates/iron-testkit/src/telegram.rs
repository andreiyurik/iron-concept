use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value as Json;

#[derive(Debug, Clone)]
pub enum Reply {
    Ok,
    Status(u16, String),
    Hang,
    Close,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub path: String,
    pub body: Json,
}

impl Request {
    pub fn chat(&self) -> String {
        match &self.body["chat_id"] {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    pub fn text(&self) -> String {
        self.body["text"].as_str().unwrap_or_default().to_string()
    }
}

pub struct FakeTelegram {
    pub addr: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    script: Arc<Mutex<VecDeque<Reply>>>,
    reject: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}

impl FakeTelegram {
    pub fn start() -> FakeTelegram {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let script = Arc::new(Mutex::new(VecDeque::new()));
        let reject = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, s, rj, st) = (requests.clone(), script.clone(), reject.clone(), stop.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if st.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (r, s, rj, st) = (r.clone(), s.clone(), rj.clone(), st.clone());
                std::thread::spawn(move || serve(stream, &r, &s, &rj, &st));
            }
        });
        FakeTelegram { addr, requests, script, reject, stop }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn reply(&self, reply: Reply) {
        self.script.lock().unwrap().push_back(reply);
    }

    pub fn reject_containing(&self, text: &str) {
        *self.reject.lock().unwrap() = Some(text.to_string());
    }

    pub fn clear(&self) {
        self.script.lock().unwrap().clear();
    }

    pub fn take(&self) -> Vec<Request> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Drop for FakeTelegram {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

fn serve(
    stream: TcpStream,
    requests: &Mutex<Vec<Request>>,
    script: &Mutex<VecDeque<Reply>>,
    reject: &Mutex<Option<String>>,
    stop: &AtomicBool,
) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    loop {
        let mut start = String::new();
        if reader.read_line(&mut start).unwrap_or(0) == 0 {
            return;
        }
        let path = start.split_whitespace().nth(1).unwrap_or_default().to_string();
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let body: Json = serde_json::from_slice(&body).unwrap_or(Json::Null);
        let rejected = reject.lock().unwrap().as_ref().is_some_and(|r| body["text"].as_str().unwrap_or_default().contains(r.as_str()));
        requests.lock().unwrap().push(Request { path: path.clone(), body });
        let reply = if rejected {
            Reply::Status(400, "{\"ok\":false,\"error_code\":400,\"description\":\"Bad Request: message is too long\"}".into())
        } else {
            script.lock().unwrap().pop_front().unwrap_or(Reply::Ok)
        };
        let (status, text) = match reply {
            Reply::Ok => (200, r#"{"ok":true,"result":{"message_id":1}}"#.to_string()),
            Reply::Status(status, text) => (status, text),
            Reply::Hang => {
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return;
            }
            Reply::Close => return,
        };
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{text}",
            text.len()
        );
        if writer.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

pub fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}
