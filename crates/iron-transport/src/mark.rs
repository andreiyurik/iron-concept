use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::OnceLock;
use std::time::Instant;

use iron_domain::time::Millis;

use crate::Clock;

pub const MARK_LIFETIME: Millis = Millis::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    run: u64,
    steady_us: i64,
    wall_ms: i64,
}

struct Run {
    id: u64,
    began: Instant,
}

fn this_run() -> &'static Run {
    static RUN: OnceLock<Run> = OnceLock::new();
    RUN.get_or_init(|| Run { id: RandomState::new().build_hasher().finish(), began: Instant::now() })
}

impl Mark {
    #[must_use]
    pub fn now(clock: &dyn Clock) -> Mark {
        let run = this_run();
        let steady_us = i64::try_from(run.began.elapsed().as_micros()).unwrap_or(i64::MAX);
        Mark { run: run.id, steady_us, wall_ms: clock.now().epoch_ms() }
    }

    fn parse(text: &str) -> Option<Mark> {
        let mut parts = text.split('.');
        let run = u64::from_str_radix(parts.next()?, 16).ok()?;
        let steady_us = parts.next()?.parse().ok()?;
        let wall_ms = parts.next()?.parse().ok()?;
        parts.next().is_none().then_some(Mark { run, steady_us, wall_ms })
    }

    #[must_use]
    pub fn accepts(&self, heard: &str) -> bool {
        let recent = |then: i64, now: i64, limit: i64| now.checked_sub(then).is_some_and(|age| (0..=limit).contains(&age));
        let limit = MARK_LIFETIME.as_ms();
        Mark::parse(heard).is_some_and(|heard| {
            heard.run == self.run && recent(heard.steady_us, self.steady_us, limit * 1000) && recent(heard.wall_ms, self.wall_ms, limit)
        })
    }

    #[must_use]
    pub fn precedes(&self, heard: &str) -> bool {
        Mark::parse(heard).is_some_and(|heard| heard.run == self.run && heard.steady_us > self.steady_us)
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}.{}.{}", self.run, self.steady_us, self.wall_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEARD: Mark = Mark { run: 7, steady_us: 100_000_000, wall_ms: 1_700_000_000_000 };

    fn accepted_after(steady: i64, wall: i64) -> bool {
        Mark { run: 7, steady_us: HEARD.steady_us + steady * 1000, wall_ms: HEARD.wall_ms + wall }.accepts(&HEARD.to_string())
    }

    #[test]
    fn req_cmd_034_a_mark_is_accepted_for_ten_seconds() {
        assert!(accepted_after(0, 0));
        assert!(accepted_after(10_000, 10_000));
        assert!(!accepted_after(10_001, 10_001));
    }

    #[test]
    fn req_cmd_034_a_clock_step_never_makes_an_old_mark_young() {
        assert!(!accepted_after(14_000, 9_000), "the wall clock was set back by 5 s");
        assert!(!accepted_after(3_600_000, 0), "the wall clock was set back by an hour");
        assert!(!accepted_after(1_000, -59_000), "the wall clock was set back by a minute");
        assert!(!accepted_after(1_000, 61_000), "the wall clock was set forward, or the computer slept");
        assert!(!accepted_after(-1, 0));
    }

    #[test]
    fn req_cmd_034_only_a_mark_heard_after_an_issue_follows_it() {
        let follows = |heard: Mark| HEARD.precedes(&heard.to_string());
        assert!(follows(Mark { steady_us: HEARD.steady_us + 1, wall_ms: 0, ..HEARD }));
        assert!(!follows(HEARD));
        assert!(!follows(Mark { steady_us: HEARD.steady_us - 1, ..HEARD }));
        assert!(!follows(Mark { run: 8, steady_us: HEARD.steady_us + 1, ..HEARD }));
        assert!(!HEARD.precedes("unreadable"));
    }

    #[test]
    fn req_cmd_034_a_mark_of_another_run_or_one_that_cannot_be_read_is_refused() {
        assert!(!Mark { run: 8, ..HEARD }.accepts(&HEARD.to_string()));
        for unreadable in
            ["", "7", "7.100000", "7.100000.1700000000000.1", "z.1.1", "7.100000.99999999999999999999", "7.-9223372036854775808.1"]
        {
            assert!(!HEARD.accepts(unreadable), "{unreadable}");
        }
    }
}
