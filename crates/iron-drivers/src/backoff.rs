use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const INITIAL: Duration = Duration::from_millis(500);
pub const CAP: Duration = Duration::from_secs(30);
pub const MINIMUM: Duration = Duration::from_millis(1);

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
        let initial = initial.max(MINIMUM);
        let cap = cap.max(initial);
        Backoff { initial, cap, current: initial, state: seed }
    }

    #[must_use]
    pub fn for_connection(alias: &iron_domain::path::Alias) -> Backoff {
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        Backoff::new(INITIAL, CAP, iron_domain::sim::seed(alias.as_str()) ^ clock)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_drv_025_a_zero_backoff_never_busy_loops() {
        let mut backoff = Backoff::new(Duration::ZERO, Duration::ZERO, 1);
        for _ in 0..5 {
            assert!(backoff.next_delay() >= MINIMUM / 2);
        }
    }

    #[test]
    fn req_drv_025_default_delays_start_at_500ms_and_cap_at_30s() {
        let mut backoff = Backoff::new(INITIAL, CAP, 9);
        let ceilings: Vec<Duration> = (0..9)
            .map(|_| (backoff.ceiling(), backoff.next_delay()))
            .map(|(c, d)| {
                assert!(d >= c / 2 && d <= c, "{d:?} outside the upper half of {c:?}");
                c
            })
            .collect();
        assert_eq!(ceilings[0], Duration::from_millis(500));
        assert_eq!(ceilings[6..], [Duration::from_secs(30); 3]);
        backoff.reset();
        assert_eq!(backoff.ceiling(), Duration::from_millis(500));
    }
}
