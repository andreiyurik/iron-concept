use std::borrow::Cow;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const QUIET: Duration = Duration::from_secs(60);
pub const BURST: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admitted {
    pub suppressed: u32,
}

pub const MOST_KEYS: usize = 1024;

#[derive(Debug, Clone)]
pub struct Throttle<K: Ord> {
    quiet: Duration,
    windows: BTreeMap<K, Window>,
    without_a_window: u32,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    opened: Instant,
    suppressed: u32,
}

impl<K: Ord + Clone> Throttle<K> {
    #[must_use]
    pub fn new(quiet: Duration) -> Throttle<K> {
        Throttle { quiet, windows: BTreeMap::new(), without_a_window: 0 }
    }

    pub fn admit(&mut self, key: &K, now: Instant) -> Option<Admitted> {
        self.admit_with(key, 0, now)
    }

    pub fn admit_with(&mut self, key: &K, held_back_before: u32, now: Instant) -> Option<Admitted> {
        match self.windows.get_mut(key) {
            Some(window) if now.saturating_duration_since(window.opened) < self.quiet => {
                window.suppressed = window.suppressed.saturating_add(held_back_before).saturating_add(1);
                None
            }
            Some(window) => {
                let without_a_window = std::mem::take(&mut self.without_a_window);
                let suppressed = window.suppressed.saturating_add(held_back_before).saturating_add(without_a_window);
                *window = Window { opened: now, suppressed: 0 };
                Some(Admitted { suppressed })
            }
            None => {
                if !self.has_room(now) {
                    self.without_a_window = self.without_a_window.saturating_add(held_back_before).saturating_add(1);
                    return None;
                }
                self.windows.insert(key.clone(), Window { opened: now, suppressed: 0 });
                let suppressed = std::mem::take(&mut self.without_a_window).saturating_add(held_back_before);
                Some(Admitted { suppressed })
            }
        }
    }

    fn has_room(&mut self, now: Instant) -> bool {
        if self.windows.len() < MOST_KEYS {
            return true;
        }
        self.windows.retain(|_, window| now.saturating_duration_since(window.opened) < self.quiet);
        self.windows.len() < MOST_KEYS
    }

    pub fn forget(&mut self, key: &K) -> Option<u32> {
        self.windows.remove(key).map(|w| w.suppressed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change<S> {
    pub state: S,
    pub changes: u32,
}

#[derive(Debug, Clone, Copy)]
struct Lines {
    opened: Instant,
    written: u32,
}

#[derive(Debug, Clone)]
pub struct Transitions<S> {
    quiet: Duration,
    burst: u32,
    current: Option<S>,
    lines: Option<Lines>,
    changes: u32,
}

impl<S: Copy + Eq> Transitions<S> {
    #[must_use]
    pub fn unknown(quiet: Duration, burst: u32) -> Transitions<S> {
        Transitions { quiet, burst: burst.max(1), current: None, lines: None, changes: 0 }
    }

    #[must_use]
    pub fn settled(quiet: Duration, burst: u32, state: S) -> Transitions<S> {
        Transitions { current: Some(state), ..Transitions::unknown(quiet, burst) }
    }

    #[must_use]
    pub fn current(&self) -> Option<S> {
        self.current
    }

    pub fn observe(&mut self, state: S, now: Instant) -> Option<Change<S>> {
        if self.current == Some(state) {
            return None;
        }
        self.current = Some(state);
        self.changes = self.changes.saturating_add(1);
        self.due(now)
    }

    pub fn flush(&mut self) -> Option<Change<S>> {
        let state = self.current?;
        (self.changes > 0).then(|| Change { state, changes: std::mem::take(&mut self.changes) })
    }

    pub fn due(&mut self, now: Instant) -> Option<Change<S>> {
        let state = self.current?;
        if self.changes == 0 {
            return None;
        }
        let lines = match self.lines {
            Some(lines) if now.saturating_duration_since(lines.opened) < self.quiet => {
                if lines.written >= self.burst {
                    return None;
                }
                lines
            }
            _ => Lines { opened: now, written: 0 },
        };
        self.lines = Some(Lines { written: lines.written + 1, ..lines });
        let changes = std::mem::take(&mut self.changes);
        Some(Change { state, changes })
    }
}

#[must_use]
pub fn quoted(value: &str) -> Cow<'_, str> {
    let plain = !value.is_empty() && value.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '=' && c != '\\');
    if plain {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
    }
    out.push('"');
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn req_dep_016_a_repeated_event_is_admitted_once_per_quiet_period_and_counts_what_it_held_back() {
        let start = Instant::now();
        let mut throttle = Throttle::new(QUIET);
        let key = "plc_1/holding/100".to_string();
        assert_eq!(throttle.admit(&key, start), Some(Admitted { suppressed: 0 }));
        let held: Vec<_> = (1..60).filter_map(|s| throttle.admit(&key, at(start, s))).collect();
        assert!(held.is_empty(), "{held:?}");
        assert_eq!(throttle.admit(&"other".to_string(), at(start, 30)), Some(Admitted { suppressed: 0 }));
        assert_eq!(throttle.admit(&key, at(start, 60)), Some(Admitted { suppressed: 59 }));
        assert_eq!(throttle.admit(&key, at(start, 61)), None);
        assert_eq!(throttle.forget(&key), Some(1));
    }

    #[test]
    fn req_dep_016_events_that_never_repeat_take_bounded_memory_and_are_no_flood() {
        let start = Instant::now();
        let mut throttle = Throttle::new(QUIET);
        let mut admitted_at = |second| (0..3 * MOST_KEYS).filter_map(|n| throttle.admit(&n, at(start, second))).collect::<Vec<_>>();
        assert_eq!(admitted_at(0), vec![Admitted { suppressed: 0 }; MOST_KEYS]);
        for second in [1, 59] {
            assert_eq!(admitted_at(second), [], "more keys than there is room for are not a flood");
        }
        let held_back: u32 = admitted_at(60).iter().map(|a| a.suppressed).sum();
        assert_eq!(held_back as usize, 2 * MOST_KEYS * 3 + MOST_KEYS * 2, "none of them goes uncounted");
        assert_eq!(throttle.windows.len(), MOST_KEYS);
        throttle.admit(&usize::MAX, at(start, 200));
        assert_eq!(throttle.windows.len(), 1, "what is quiet again is dropped first");
    }

    #[test]
    fn req_dep_016_a_state_that_stays_the_same_is_one_line_however_often_it_is_observed() {
        let start = Instant::now();
        let mut link = Transitions::unknown(QUIET, BURST);
        assert_eq!(link.observe(false, start), Some(Change { state: false, changes: 1 }));
        for s in 1..600 {
            assert_eq!(link.observe(false, at(start, s)), None);
            assert_eq!(link.due(at(start, s)), None);
        }
    }

    #[test]
    fn req_dep_016_flapping_is_three_lines_per_quiet_period_and_the_last_state_is_never_lost() {
        let start = Instant::now();
        let mut link = Transitions::unknown(QUIET, BURST);
        assert_eq!(link.observe(true, start), Some(Change { state: true, changes: 1 }));
        let mut lines = Vec::new();
        for s in 1..=13 {
            lines.extend(link.observe(s % 2 == 0, at(start, s)));
        }
        assert_eq!(lines, [Change { state: false, changes: 1 }, Change { state: true, changes: 1 }]);
        assert_eq!(link.due(at(start, 59)), None);
        assert_eq!(link.due(at(start, 60)), Some(Change { state: false, changes: 11 }));
        assert_eq!(link.due(at(start, 200)), None);
        assert_eq!(link.observe(true, at(start, 201)), Some(Change { state: true, changes: 1 }));
    }

    #[test]
    fn req_dep_016_a_flap_back_to_the_logged_state_is_still_reported_with_its_count() {
        let start = Instant::now();
        let mut link = Transitions::settled(QUIET, 1, true);
        assert_eq!(link.observe(false, start), Some(Change { state: false, changes: 1 }));
        assert_eq!(link.observe(true, at(start, 5)), None);
        assert_eq!(link.observe(false, at(start, 6)), None);
        assert_eq!(link.due(at(start, 61)), Some(Change { state: false, changes: 2 }));
    }

    #[test]
    fn req_dep_016_a_held_change_is_written_at_shutdown_even_inside_the_quiet_period() {
        let start = Instant::now();
        let mut link = Transitions::unknown(QUIET, 1);
        assert_eq!(link.observe(true, start), Some(Change { state: true, changes: 1 }));
        assert_eq!(link.observe(false, at(start, 1)), None);
        assert_eq!(link.flush(), Some(Change { state: false, changes: 1 }));
        assert_eq!(link.flush(), None);
        assert_eq!(link.due(at(start, 120)), None);
    }

    #[test]
    fn a_settled_state_is_not_a_change() {
        let mut link = Transitions::settled(QUIET, BURST, true);
        assert_eq!(link.observe(true, Instant::now()), None);
        assert_eq!(link.due(Instant::now()), None);
    }

    #[test]
    fn quoting_keeps_a_field_on_one_line_and_parseable() {
        assert_eq!(quoted("plc_1"), "plc_1");
        assert_eq!(quoted("10.0.0.5:502"), "10.0.0.5:502");
        assert_eq!(quoted("no answer"), "\"no answer\"");
        assert_eq!(quoted("a=b"), "\"a=b\"");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("two\nlines \"q\" \u{1b}[31m"), "\"two\\nlines \\\"q\\\" ?[31m\"");
    }
}
