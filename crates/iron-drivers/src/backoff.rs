use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const INITIAL: Duration = Duration::from_millis(500);
pub const CAP: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Backoff {
    initial: Duration,
    cap: Duration,
    current: Duration,
    state: u64,
}

impl Backoff {
    #[must_use]
    pub fn new(initial: Duration, cap: Duration, seed: u64) -> Backoff {
        let initial = initial.min(cap);
        Backoff { initial, cap, current: initial, state: seed }
    }

    #[must_use]
    pub fn for_connection(alias: &str) -> Backoff {
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Backoff::new(INITIAL, CAP, iron_domain::sim::seed(alias) ^ clock)
    }

    pub fn next_delay(&mut self) -> Duration {
        let delay = self.current;
        self.current = (self.current * 2).min(self.cap);
        let half = delay / 2;
        half + (delay - half).mul_f64(self.uniform())
    }

    pub fn reset(&mut self) {
        self.current = self.initial;
    }

    #[must_use]
    pub fn ceiling(&self) -> Duration {
        self.current
    }

    fn uniform(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}
