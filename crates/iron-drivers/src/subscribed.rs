use std::time::Duration;

use iron_domain::poll::{next_due, Outcome};
use tokio::time::Instant;

struct HeldPoint {
    period: Duration,
    due: Instant,
    last: Option<(Instant, Outcome)>,
}

pub struct Held {
    points: Vec<HeldPoint>,
    origin: Instant,
    silence: Duration,
    heard: Instant,
}

impl Held {
    #[must_use]
    pub fn new(periods: impl IntoIterator<Item = Duration>, silence: Duration, now: Instant) -> Held {
        let points = periods.into_iter().map(|period| HeldPoint { period, due: now + period, last: None }).collect();
        Held { points, origin: now, silence, heard: now }
    }

    pub fn heard(&mut self, now: Instant) {
        self.heard = self.heard.max(now);
    }

    #[must_use]
    pub fn dead(&self, now: Instant) -> bool {
        now >= self.heard + self.silence
    }

    #[must_use]
    pub fn wake_at(&self) -> Instant {
        self.points.iter().map(|p| p.due).fold(self.heard + self.silence, Instant::min)
    }

    pub fn pushed(&mut self, point: usize, outcome: Outcome, age: Duration, now: Instant) -> Instant {
        let Some(held) = self.points.get_mut(point) else { return now };
        let sampled = now.checked_sub(age.min(held.period)).unwrap_or(now);
        let at = held.last.map_or(sampled, |(last, _)| sampled.max(last));
        held.last = Some((at, outcome));
        at
    }

    pub fn due(&mut self, now: Instant) -> Vec<(usize, Outcome)> {
        if self.dead(now) {
            return (0..self.points.len()).map(|i| (i, Outcome::Timeout)).collect();
        }
        let mut outcomes = Vec::new();
        for (i, p) in self.points.iter_mut().enumerate().filter(|(_, p)| p.due <= now) {
            let outcome = p.last.map_or(Outcome::Timeout, |(_, outcome)| outcome);
            if p.last.is_some() {
                p.last = Some((now, outcome));
            }
            p.due = self.origin + next_due(p.due - self.origin, p.period, now - self.origin).due;
            outcomes.push((i, outcome));
        }
        outcomes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_domain::Value;

    const SECOND: Duration = Duration::from_secs(1);

    fn seven() -> Outcome {
        Outcome::Value(Value::Number(7.0))
    }

    #[test]
    fn req_drv_040_a_held_value_is_offered_again_every_scan_rate_and_never_after_silence() {
        let start = Instant::now();
        let mut held = Held::new([SECOND, 5 * SECOND], 3 * SECOND, start);
        held.pushed(0, seven(), Duration::ZERO, start);
        assert!(held.due(start + SECOND / 2).is_empty());
        assert_eq!(held.wake_at(), start + SECOND);
        assert_eq!(held.due(start + SECOND), [(0, seven())], "only the point whose scan rate has passed");
        assert!(!held.dead(start + 2 * SECOND));
        assert!(held.dead(start + 3 * SECOND), "nothing was heard for the whole silence bound");
        assert_eq!(held.due(start + 3 * SECOND), [(0, Outcome::Timeout), (1, Outcome::Timeout)], "every point, due or not");
        held.heard(start + 2 * SECOND);
        assert_eq!(held.due(start + 3 * SECOND), [(0, seven())]);
    }

    #[test]
    fn req_drv_040_a_point_that_never_reported_is_a_missed_scan() {
        let start = Instant::now();
        let mut held = Held::new([SECOND], 9 * SECOND, start);
        assert_eq!(held.due(start + SECOND), [(0, Outcome::Timeout)]);
    }

    #[test]
    fn req_drv_042_a_pushed_value_is_stamped_by_its_age_within_one_scan_and_never_backwards() {
        let start = Instant::now();
        let mut held = Held::new([SECOND], 60 * SECOND, start);
        let now = start + 10 * SECOND;
        assert_eq!(held.pushed(0, seven(), SECOND / 4, now), now - SECOND / 4);
        assert_eq!(held.pushed(0, seven(), SECOND / 2, now), now - SECOND / 4, "not before the sample already handed over");
        assert_eq!(held.pushed(0, seven(), 3600 * SECOND, now + 5 * SECOND), now + 4 * SECOND, "an old, unchanged value is current now");
    }
}
