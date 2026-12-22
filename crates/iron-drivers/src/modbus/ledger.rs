use std::time::Duration;

use tokio::time::Instant;

use super::pdu::EXCEPTION_FLAG;
use super::write::WRITE_ANSWER_LEN;

pub const FORGOTTEN_AFTER: Duration = Duration::from_secs(300);
pub const EXCEPTION_LEN: usize = 2;
const READS: [u8; 4] = [3, 4, 1, 2];
const WRITES_A_COIL: u8 = 5;
const REGISTER_READS: [u8; 2] = [3, 4];
const ADDRESSES: u32 = 0x1_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub pdu: Vec<u8>,
    pub answer_len: usize,
}

impl Request {
    fn read(function: u8, start: u16, answer_bytes: u16) -> Request {
        let count = if REGISTER_READS.contains(&function) { answer_bytes / 2 } else { answer_bytes * 8 };
        let last_start = u16::try_from(ADDRESSES - u32::from(count)).unwrap_or(u16::MAX);
        let [s0, s1] = start.min(last_start).to_be_bytes();
        let [c0, c1] = count.to_be_bytes();
        Request { pdu: vec![function, s0, s1, c0, c1], answer_len: 2 + usize::from(answer_bytes) }
    }

    fn function(&self) -> u8 {
        self.pdu[0]
    }

    fn reads(&self) -> bool {
        READS.contains(&self.function())
    }

    #[must_use]
    pub fn could_be_answered_by(&self, answer: &[u8]) -> bool {
        if answer.len() == EXCEPTION_LEN && answer[0] == self.function() | EXCEPTION_FLAG {
            return true;
        }
        if self.reads() {
            answer.len() == self.answer_len && answer[0] == self.function() && usize::from(answer[1]) == self.answer_len - 2
        } else {
            self.pdu.get(..WRITE_ANSWER_LEN) == Some(answer)
        }
    }

    #[must_use]
    pub fn reads_like_its_own_answer(&self) -> bool {
        self.could_be_answered_by(&self.pdu)
    }

    fn shares_an_answer_with(&self, other: &Request) -> bool {
        self.function() == other.function()
            && if self.reads() {
                self.answer_len == other.answer_len
            } else {
                self.pdu.get(..WRITE_ANSWER_LEN) == other.pdu.get(..WRITE_ANSWER_LEN)
            }
    }

    fn tell_apart(&self) -> Vec<Request> {
        let start = u16::from_be_bytes([self.pdu[1], self.pdu[2]]);
        let (function, len) = match self.function() {
            read if self.reads() => (read, u16::try_from(self.answer_len - 2).unwrap_or(u16::MAX)),
            WRITES_A_COIL => (1, 0),
            _ => (3, 0),
        };
        let step = if REGISTER_READS.contains(&function) { 2 } else { 1 };
        let beside = |steps: u16| Request::read(function, start, if len > steps * step { len - steps * step } else { len + steps * step });
        let elsewhere =
            READS.into_iter().filter(|f| *f != function).map(|f| Request::read(f, 0, if REGISTER_READS.contains(&f) { 2 } else { 1 }));
        std::iter::once(beside(1)).chain(elsewhere).chain([beside(2)]).filter(|r| !r.reads_like_its_own_answer()).collect()
    }
}

#[derive(Debug)]
struct Asked {
    request: Request,
    at: Instant,
    allowed: Duration,
}

#[derive(Debug, Default)]
pub struct Ledger {
    unanswered: Vec<Asked>,
    in_step_since: Option<Instant>,
    quiet_until: Option<Instant>,
    late: Option<Duration>,
}

impl Ledger {
    pub fn asks(&mut self, request: Request, allowed: Duration, quiet: Duration) {
        let at = Instant::now();
        self.unanswered.retain(|a| a.at + FORGOTTEN_AFTER > at);
        self.unanswered.push(Asked { request, at, allowed });
        self.quiet_until = Some(at + allowed + quiet);
    }

    #[must_use]
    pub fn quiet_until(&self) -> Option<Instant> {
        self.quiet_until.filter(|until| *until > Instant::now())
    }

    pub fn take_late(&mut self) -> Option<Duration> {
        self.late.take()
    }

    #[must_use]
    pub fn may_ask(&self, wanted: &Request, port_opened: Instant) -> bool {
        self.in_step(port_opened) && self.last_like(wanted).is_none()
    }

    #[must_use]
    pub fn in_step(&self, port_opened: Instant) -> bool {
        self.in_step_since.is_some_and(|since| since >= port_opened)
    }

    fn last_like(&self, wanted: &Request) -> Option<usize> {
        let now = Instant::now();
        self.unanswered.iter().rposition(|a| a.at + FORGOTTEN_AFTER > now && a.request.shares_an_answer_with(wanted))
    }

    #[must_use]
    pub fn question_that_tells(&self, wanted: &Request) -> Option<Request> {
        let last_wanted = self.last_like(wanted);
        let first_like = |r: &Request| self.unanswered.iter().position(|a| a.request.shares_an_answer_with(r));
        let last_asked = |r: &Request| self.last_like(r).map(|i| self.unanswered[i].at);
        wanted.tell_apart().into_iter().filter(|r| first_like(r).is_none_or(|first| last_wanted < Some(first))).min_by_key(last_asked)
    }

    pub fn hears(&mut self, answer: &[u8], may_be_an_echo: bool, last_is_being_asked: bool) -> bool {
        let last = self.unanswered.len().saturating_sub(1);
        let mut possible = self.unanswered.iter().enumerate().filter(|(i, a)| {
            a.request.could_be_answered_by(answer) && !(may_be_an_echo && !(last_is_being_asked && *i == last) && a.request.pdu == answer)
        });
        let Some((oldest, asked)) = possible.next() else { return false };
        let (at, age, allowed) = (asked.at, asked.at.elapsed(), asked.allowed);
        if possible.next().is_none() && age > allowed {
            self.late = Some(age);
        }
        self.unanswered.drain(..=oldest);
        self.in_step_since = Some(at);
        if self.unanswered.is_empty() {
            self.quiet_until = None;
        }
        oldest == last
    }

    pub fn answers_expected(&self) -> impl Iterator<Item = &Request> {
        self.unanswered.iter().map(|a| &a.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOWED: Duration = Duration::from_millis(200);

    fn holding(count: u16) -> Request {
        Request::read(3, 10, count * 2)
    }

    fn answer(request: &Request) -> Vec<u8> {
        let mut pdu = vec![request.pdu[0], u8::try_from(request.answer_len - 2).unwrap()];
        pdu.resize(request.answer_len, 0);
        pdu
    }

    fn asked(requests: &[&Request]) -> Ledger {
        let mut ledger = Ledger::default();
        for request in requests {
            ledger.asks((*request).clone(), ALLOWED, ALLOWED);
        }
        ledger
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_078_an_answer_belongs_to_the_oldest_request_it_fits() {
        let (three, two) = (holding(3), holding(2));
        let mut ledger = asked(&[&three, &two, &three]);
        assert!(!ledger.hears(&answer(&three), false, true), "it may be the first one's");
        assert!(!ledger.may_ask(&three, Instant::now()));
        assert!(ledger.hears(&answer(&three), false, true), "two is behind, only the last is left");
        let mut ledger = asked(&[&three, &two]);
        assert!(!ledger.hears(&[0x83, 2], false, true), "an exception fits both");
        assert!(ledger.may_ask(&three, Instant::now()), "but the first is past either way");
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_078_a_unit_is_in_step_only_after_an_answer_on_the_open_port() {
        let two = holding(2);
        let mut ledger = asked(&[&two]);
        let opened = Instant::now() + ALLOWED;
        assert!(!ledger.may_ask(&holding(3), Instant::now()));
        ledger.hears(&answer(&two), false, true);
        assert!(ledger.may_ask(&holding(3), Instant::now()) && !ledger.may_ask(&holding(3), opened));
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_078_a_question_never_shares_its_answer_with_an_older_request() {
        for wanted in [
            holding(1),
            holding(2),
            holding(3),
            holding(125),
            Request::read(1, 768, 3),
            Request { pdu: vec![6, 0, 9, 0, 1], answer_len: 5 },
        ] {
            let mut ledger = asked(&[&holding(2), &wanted]);
            for _ in 0..12 {
                let question = ledger.question_that_tells(&wanted).unwrap();
                assert!(!question.shares_an_answer_with(&wanted) && !question.reads_like_its_own_answer());
                let mut after = asked(&[&holding(2), &wanted, &question]);
                after.hears(&answer(&question), true, true);
                assert!(after.may_ask(&wanted, Instant::now()), "{question:?} leaves {wanted:?} unsettled");
                ledger.asks(question, ALLOWED, ALLOWED);
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_078_the_late_echo_of_a_write_does_not_settle_the_read_before_it() {
        let write = Request { pdu: vec![6, 0, 9, 0, 1], answer_len: 5 };
        let mut ledger = asked(&[&holding(3), &write]);
        ledger.hears(&write.pdu, true, false);
        assert!(!ledger.may_ask(&holding(3), Instant::now()));
        ledger.hears(&write.pdu, false, false);
        assert!(ledger.may_ask(&holding(3), Instant::now()));
    }
}
