use std::collections::BTreeSet;
use std::time::Duration;

use iron_domain::poll::Outcome;
use opcua_types::{NotificationMessage, StatusCode};
use tokio::time::Instant;

pub struct Absent {
    points: BTreeSet<usize>,
    every: Duration,
    ask_at: Instant,
}

impl Absent {
    pub fn new(every: Duration, now: Instant) -> Absent {
        Absent { points: BTreeSet::new(), every, ask_at: now + every }
    }

    pub fn noted(&mut self, point: usize, monitored: bool, status: Option<StatusCode>, now: Instant) {
        if monitored && status != Some(StatusCode::BadNodeIdUnknown) {
            self.points.remove(&point);
            return;
        }
        if self.points.is_empty() {
            self.ask_at = now + self.every;
        }
        self.points.insert(point);
    }

    pub fn ask_at(&self) -> Option<Instant> {
        (!self.points.is_empty()).then_some(self.ask_at)
    }

    pub fn ask(&mut self, now: Instant) -> Vec<usize> {
        self.ask_at = now + self.every;
        self.points.iter().copied().collect()
    }
}

const LONGEST_KEEP_ALIVE: Duration = Duration::from_secs(3600);

pub fn longest_promised_silence(asked: Duration, granted: Duration, keep_alives: u32) -> Duration {
    asked.max(granted).saturating_mul(keep_alives.saturating_add(1)).min(LONGEST_KEEP_ALIVE)
}

struct Compared {
    period: Duration,
    notified: Option<Outcome>,
    ask_at: Option<Instant>,
}

pub struct Agreement(Vec<Compared>);

impl Agreement {
    pub fn new(periods: impl IntoIterator<Item = Duration>) -> Agreement {
        Agreement(periods.into_iter().map(|period| Compared { period, notified: None, ask_at: None }).collect())
    }

    pub fn read(&mut self, point: usize, outcome: Outcome, now: Instant) {
        let differ = self.0[point].notified.is_some_and(|notified| notified != outcome);
        self.read_again(point, differ, now);
    }

    pub fn unmonitored(&mut self, point: usize, known: bool, now: Instant) {
        self.0[point].notified = None;
        self.read_again(point, known, now);
    }

    fn read_again(&mut self, point: usize, again: bool, now: Instant) {
        let compared = &mut self.0[point];
        compared.ask_at = again.then(|| compared.ask_at.unwrap_or(now + compared.period));
    }

    pub fn notified(&mut self, point: usize, outcome: Outcome) {
        self.0[point] = Compared { notified: Some(outcome), ask_at: None, ..self.0[point] };
    }

    pub fn ask_at(&self) -> Option<Instant> {
        self.0.iter().filter_map(|p| p.ask_at).min()
    }

    pub fn ask(&mut self, now: Instant) -> Vec<usize> {
        let mut points = Vec::new();
        for (i, p) in self.0.iter_mut().enumerate().filter(|(_, p)| p.ask_at.is_some_and(|at| at <= now)) {
            p.ask_at = Some(now + p.period);
            points.push(i);
        }
        points
    }
}

pub struct Sequence {
    next: u32,
}

impl Sequence {
    pub const START: Sequence = Sequence { next: 1 };

    pub fn skipped(&mut self, message: &NotificationMessage) -> bool {
        let carries_data = message.notification_data.as_ref().is_some_and(|data| !data.is_empty());
        let skipped = message.sequence_number > self.next;
        self.next = self.next.max(message.sequence_number.saturating_add(u32::from(carries_data)));
        skipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_domain::Value;
    use opcua_types::ExtensionObject;

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn req_drv_047_a_node_that_disappears_while_monitored_is_asked_for_again_every_minute_until_it_is_back() {
        let start = Instant::now();
        let mut absent = Absent::new(MINUTE, start);
        absent.noted(0, true, Some(StatusCode::Good), start);
        absent.noted(1, true, Some(StatusCode::BadSensorFailure), start);
        assert_eq!(absent.ask_at(), None);
        absent.noted(0, true, Some(StatusCode::BadNodeIdUnknown), start + MINUTE / 2);
        assert_eq!(absent.ask_at(), Some(start + MINUTE / 2 + MINUTE));
        absent.noted(2, false, Some(StatusCode::BadUserAccessDenied), start + MINUTE);
        assert_eq!(absent.ask(start + 2 * MINUTE), [0, 2]);
        absent.noted(0, true, Some(StatusCode::BadNodeIdUnknown), start + 2 * MINUTE);
        assert_eq!(absent.ask_at(), Some(start + 3 * MINUTE));
        absent.noted(0, true, Some(StatusCode::Good), start + 2 * MINUTE);
        absent.noted(2, true, None, start + 2 * MINUTE);
        assert_eq!(absent.ask_at(), None);
    }

    #[test]
    fn req_drv_040_a_point_is_asked_for_every_scan_while_what_was_read_differs_from_what_was_last_notified() {
        let (start, scan) = (Instant::now(), Duration::from_secs(5));
        let value = |n: f64| Outcome::Value(Value::Number(n));
        let mut agreement = Agreement::new([scan, scan]);
        agreement.read(0, value(1.0), start);
        assert_eq!(agreement.ask_at(), None, "the first notification is still on its way");
        agreement.notified(0, value(0.0));
        assert_eq!(agreement.ask_at(), None, "the server reports whatever differs from its last notification");
        agreement.read(0, value(1.0), start);
        agreement.read(0, value(2.0), start + scan / 2);
        assert_eq!(agreement.ask_at(), Some(start + scan), "another read does not put the next one off");
        assert_eq!(agreement.ask(start + scan), [0]);
        assert_eq!(agreement.ask_at(), Some(start + 2 * scan));
        agreement.read(0, value(0.0), start + scan);
        assert_eq!(agreement.ask_at(), None);
        agreement.read(0, Outcome::Refused, start + scan);
        assert_eq!(agreement.ask_at(), Some(start + 2 * scan), "a different status is a difference");
        agreement.unmonitored(0, false, start + scan);
        assert_eq!(agreement.ask_at(), None, "a node the server does not know is asked for again every minute");
        agreement.unmonitored(0, true, start + scan);
        assert_eq!(agreement.ask_at(), Some(start + 2 * scan), "a node nobody monitors is read every scan");
    }

    #[test]
    fn req_drv_040_a_notification_that_never_came_shows_in_the_next_message_or_keep_alive() {
        let message = |sequence_number, data: bool| NotificationMessage {
            sequence_number,
            notification_data: data.then(|| vec![ExtensionObject::null()]),
            ..Default::default()
        };
        let mut sequence = Sequence::START;
        for (number, data, skipped) in [
            (1, true, false),
            (2, false, false),
            (2, false, false),
            (2, true, false),
            (4, true, true),
            (3, true, false),
            (5, false, false),
            (6, false, true),
            (6, true, false),
        ] {
            assert_eq!(sequence.skipped(&message(number, data)), skipped, "message {number}");
        }
    }

    #[test]
    fn req_drv_012_a_server_may_take_one_publishing_interval_more_than_its_keep_alive_count() {
        let (second, tenth) = (Duration::from_secs(1), Duration::from_millis(100));
        assert_eq!(longest_promised_silence(second, second, 5), 6 * second);
        assert_eq!(longest_promised_silence(second, 5 * second, 1), 10 * second);
        assert_eq!(longest_promised_silence(tenth, Duration::ZERO, 50), 51 * tenth, "a granted interval of zero promises nothing less");
        assert_eq!(longest_promised_silence(second, Duration::MAX, u32::MAX), LONGEST_KEEP_ALIVE);
    }
}
