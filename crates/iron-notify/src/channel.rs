#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    RetryAfter { ms: i64, error: String },
    Transient(String),
    ChannelDown(String),
    Rejected(String),
}

pub trait Channel: Send {
    fn name(&self) -> &'static str;

    fn ready(&self) -> Result<(), String>;

    fn send(&mut self, address: &str, html: &str) -> Outcome;

    fn min_interval_ms(&self, address: &str) -> i64;
}

pub trait Ping: Send {
    fn ping(&mut self) -> Result<(), String>;
}
