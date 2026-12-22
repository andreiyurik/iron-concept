use std::collections::BTreeSet;
use std::time::Duration;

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
}
