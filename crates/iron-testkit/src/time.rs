use iron_domain::time::{Millis, Timestamp};

pub const T0: i64 = 1_700_000_000_000;
pub const SECOND: i64 = 1_000;
pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 3_600_000;

#[must_use]
pub fn at(epoch_ms: i64) -> Timestamp {
    Timestamp::from_epoch_ms(epoch_ms)
}

#[must_use]
pub fn ms(n: i64) -> Millis {
    Millis::from_ms(n)
}
