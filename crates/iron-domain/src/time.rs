use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Millis(i64);

impl Millis {
    pub const ZERO: Millis = Millis(0);
    pub const ONE: Millis = Millis(1);
    pub const MAX: Millis = Millis(i64::MAX);

    #[must_use]
    pub const fn from_ms(ms: i64) -> Millis {
        Millis(ms)
    }

    #[must_use]
    pub const fn from_secs(secs: i64) -> Millis {
        Millis(secs.saturating_mul(1_000))
    }

    #[must_use]
    pub const fn from_mins(mins: i64) -> Millis {
        Millis(mins.saturating_mul(60_000))
    }

    #[must_use]
    pub const fn from_hours(hours: i64) -> Millis {
        Millis(hours.saturating_mul(3_600_000))
    }

    #[must_use]
    pub const fn from_days(days: i64) -> Millis {
        Millis(days.saturating_mul(86_400_000))
    }

    #[must_use]
    pub const fn as_ms(self) -> i64 {
        self.0
    }

    #[must_use]
    pub fn from_duration(duration: Duration) -> Millis {
        Millis(i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
    }

    #[must_use]
    pub fn to_duration(self) -> Duration {
        Duration::from_millis(u64::try_from(self.0).unwrap_or(0))
    }

    #[must_use]
    pub const fn saturating_add(self, other: Millis) -> Millis {
        Millis(self.0.saturating_add(other.0))
    }

    #[must_use]
    pub const fn saturating_sub(self, other: Millis) -> Millis {
        Millis(self.0.saturating_sub(other.0))
    }

    #[must_use]
    pub const fn saturating_mul(self, times: i64) -> Millis {
        Millis(self.0.saturating_mul(times))
    }

    #[must_use]
    pub fn is_positive(self) -> bool {
        self.0 > 0
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Millis> {
        let split = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, unit) = text.split_at(split);
        let scale: u64 = match unit {
            "ms" => 1,
            "s" => 1_000,
            "m" => 60_000,
            "h" => 3_600_000,
            "d" => 86_400_000,
            _ => return None,
        };
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || (number.contains('.') && !digits(fraction)) {
            return None;
        }
        let mut product: Vec<u64> = Vec::new();
        let mut carry = 0u64;
        for digit in whole.bytes().chain(fraction.bytes()).rev() {
            let n = u64::from(digit - b'0') * scale + carry;
            product.push(n % 10);
            carry = n / 10;
        }
        while carry > 0 {
            product.push(carry % 10);
            carry /= 10;
        }
        product
            .iter()
            .skip(fraction.len())
            .rev()
            .try_fold(0i64, |ms, d| ms.checked_mul(10)?.checked_add(i64::try_from(*d).ok()?))
            .map(Millis)
    }

    #[must_use]
    pub fn text(self) -> String {
        let units = [("d", 86_400_000), ("h", 3_600_000), ("m", 60_000), ("s", 1_000)];
        if self.0 == 0 {
            return "0s".to_string();
        }
        match units.iter().find(|(_, scale)| self.0 % scale == 0) {
            Some((unit, scale)) => format!("{}{unit}", self.0 / scale),
            None => format!("{}ms", self.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const EPOCH: Timestamp = Timestamp(0);
    pub const MIN: Timestamp = Timestamp(i64::MIN);
    pub const MAX: Timestamp = Timestamp(i64::MAX);

    #[must_use]
    pub const fn from_epoch_ms(ms: i64) -> Timestamp {
        Timestamp(ms)
    }

    #[must_use]
    pub const fn epoch_ms(self) -> i64 {
        self.0
    }

    #[must_use]
    pub const fn saturating_add(self, span: Millis) -> Timestamp {
        Timestamp(self.0.saturating_add(span.0))
    }

    #[must_use]
    pub const fn saturating_sub(self, span: Millis) -> Timestamp {
        Timestamp(self.0.saturating_sub(span.0))
    }

    #[must_use]
    pub fn checked_add(self, span: Millis) -> Option<Timestamp> {
        self.0.checked_add(span.0).map(Timestamp)
    }

    #[must_use]
    pub fn checked_sub(self, span: Millis) -> Option<Timestamp> {
        self.0.checked_sub(span.0).map(Timestamp)
    }

    #[must_use]
    pub const fn saturating_since(self, earlier: Timestamp) -> Millis {
        Millis(self.0.saturating_sub(earlier.0))
    }

    #[must_use]
    pub fn rem_euclid(self, width: Millis) -> Millis {
        Millis(self.0.rem_euclid(width.0))
    }

    #[must_use]
    pub fn from_system(duration_since_epoch: Duration) -> Timestamp {
        Timestamp(i64::try_from(duration_since_epoch.as_millis()).unwrap_or(i64::MAX))
    }
}
