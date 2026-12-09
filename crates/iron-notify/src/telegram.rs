use std::fmt;
use std::time::Duration;

use iron_domain::time::Millis;
use serde_json::{json, Value as Json};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

use crate::channel::{Channel, Outcome, Ping};

pub const TOKEN_VARIABLE: &str = iron_config::TELEGRAM_TOKEN_VARIABLE;
pub const PING_VARIABLE: &str = iron_config::model::PING_URL_VARIABLE;
pub const API_BASE: &str = "https://api.telegram.org";
pub const PRIVATE_CHAT_INTERVAL: Millis = Millis::from_secs(1);
pub const GROUP_CHAT_INTERVAL: Millis = Millis::from_secs(3);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
const MAX_DESCRIPTION_CHARS: usize = 300;
pub const MAX_RETRY_AFTER: Millis = Millis::from_hours(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    pub total: Duration,
}

impl Default for Timeouts {
    fn default() -> Timeouts {
        Timeouts { connect: Duration::from_secs(10), total: Duration::from_secs(30) }
    }
}

fn agent(timeouts: Timeouts, proxy_from_env: bool) -> Agent {
    let tls = TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::WebPki).build();
    let builder = Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(timeouts.connect))
        .timeout_global(Some(timeouts.total))
        .tls_config(tls);
    let builder = if proxy_from_env { builder } else { builder.proxy(None) };
    builder.build().new_agent()
}

pub fn keep_http_client_logs_below_trace() {
    if log::max_level() > log::LevelFilter::Debug {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

fn redact(text: &str, secret: &str, name: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, &format!("<{name}>"))
    }
}

#[must_use]
pub fn transport_error(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(which) => format!("timeout ({which})"),
        ureq::Error::HostNotFound => "host not found".into(),
        ureq::Error::ConnectionFailed => "connection failed".into(),
        ureq::Error::Io(io) => format!("connection error ({})", io.kind()),
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => "invalid URL".into(),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::Pem(_) => "TLS error".into(),
        ureq::Error::Protocol(_) => "HTTP protocol error".into(),
        _ => "request failed".into(),
    }
}

pub struct Telegram {
    base: String,
    token: Option<String>,
    agent: Agent,
}

impl fmt::Debug for Telegram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Telegram").field("base", &self.base).field("token", &self.token.as_ref().map(|_| "<redacted>")).finish()
    }
}

impl Telegram {
    #[must_use]
    pub fn new(base: &str, token: Option<String>, timeouts: Timeouts, proxy_from_env: bool) -> Telegram {
        let token = token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        Telegram { base: base.trim_end_matches('/').to_string(), token, agent: agent(timeouts, proxy_from_env) }
    }

    #[must_use]
    pub fn from_env() -> Telegram {
        Telegram::new(API_BASE, std::env::var(TOKEN_VARIABLE).ok(), Timeouts::default(), true)
    }

    fn hide(&self, text: &str) -> String {
        redact(text, self.token.as_deref().unwrap_or_default(), TOKEN_VARIABLE)
    }

    fn classify(&self, status: u16, body: &str) -> Outcome {
        let parsed: Json = serde_json::from_str(body).unwrap_or(Json::Null);
        if status == 200 && parsed["ok"] == Json::Bool(true) {
            return Outcome::Delivered;
        }
        let description = parsed["description"].as_str().map_or_else(|| format!("HTTP {status}"), |d| format!("HTTP {status}: {d}"));
        let mut error = crate::text::shorten(&self.hide(&description), MAX_DESCRIPTION_CHARS);
        if let Some(moved) = parsed["parameters"]["migrate_to_chat_id"].as_i64() {
            error.push_str(&format!("; the group is now chat {moved}"));
        }
        match status {
            429 => match parsed["parameters"]["retry_after"].as_i64().filter(|s| *s >= 0) {
                Some(seconds) => Outcome::RetryAfter { after: Millis::from_secs(seconds), error },
                None => Outcome::Transient(error),
            },
            401 | 404 => Outcome::ChannelDown(error),
            400..=499 => Outcome::Rejected(error),
            _ => Outcome::Transient(error),
        }
    }
}

impl Channel for Telegram {
    fn name(&self) -> &'static str {
        "telegram"
    }

    fn ready(&self) -> Result<(), String> {
        match self.token {
            Some(_) => Ok(()),
            None => Err(format!("{TOKEN_VARIABLE} is not set")),
        }
    }

    fn send(&mut self, address: &str, html: &str) -> Outcome {
        let Some(token) = &self.token else { return Outcome::ChannelDown(format!("{TOKEN_VARIABLE} is not set")) };
        let chat = address.parse::<i64>().map_or_else(|_| Json::String(address.to_string()), Json::from);
        let body = json!({
            "chat_id": chat,
            "text": html,
            "parse_mode": "HTML",
            "link_preview_options": { "is_disabled": true },
        });
        let url = format!("{}/bot{token}/sendMessage", self.base);
        keep_http_client_logs_below_trace();
        let response = self.agent.post(&url).header("Content-Type", "application/json").send(body.to_string());
        match response {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let text = response.body_mut().with_config().limit(MAX_RESPONSE_BYTES).read_to_string().unwrap_or_default();
                self.classify(status, &text)
            }
            Err(e) => Outcome::Transient(transport_error(&e)),
        }
    }

    fn min_interval(&self, address: &str) -> Millis {
        if address.starts_with('-') {
            GROUP_CHAT_INTERVAL
        } else {
            PRIVATE_CHAT_INTERVAL
        }
    }
}

pub struct HttpPing {
    url: String,
    agent: Agent,
}

impl fmt::Debug for HttpPing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpPing").field("url", &"<redacted>").finish()
    }
}

impl HttpPing {
    #[must_use]
    pub fn new(url: &str, timeouts: Timeouts, proxy_from_env: bool) -> HttpPing {
        HttpPing { url: url.trim().to_string(), agent: agent(timeouts, proxy_from_env) }
    }

    #[must_use]
    pub fn from_env() -> Option<HttpPing> {
        let url = std::env::var(PING_VARIABLE).ok().filter(|u| !u.trim().is_empty())?;
        Some(HttpPing::new(&url, Timeouts::default(), true))
    }
}

impl Ping for HttpPing {
    fn ping(&mut self) -> Result<(), String> {
        keep_http_client_logs_below_trace();
        match self.agent.get(&self.url).call() {
            Ok(response) if response.status().is_success() => Ok(()),
            Ok(response) => Err(format!("HTTP {}", response.status().as_u16())),
            Err(e) => Err(transport_error(&e)),
        }
    }
}
