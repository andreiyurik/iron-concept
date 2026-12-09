use iron_domain::time::Millis;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    RetryAfter { after: Millis, error: String },
    Transient(String),
    ChannelDown(String),
    Rejected(String),
}

pub trait Channel: Send {
    fn name(&self) -> &'static str;

    fn ready(&self) -> Result<(), String>;

    fn send(&mut self, address: &str, html: &str) -> Outcome;

    fn min_interval(&self, address: &str) -> Millis;
}

pub trait Ping: Send {
    fn ping(&mut self) -> Result<(), String>;
}
