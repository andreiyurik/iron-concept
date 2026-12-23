use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use iron_config::protocol::mqtt::Address;
use iron_domain::poll::Outcome;
use iron_domain::report::{quoted, Admitted, Throttle, QUIET};
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use tokio::time::Instant;

use super::{
    payload, AVAILABILITY_UNREADABLE, AVAILABILITY_UNSAID, DEVICE_OFFLINE, PAYLOAD_UNREADABLE, SUBSCRIPTION_REFUSED, TOPIC_SILENT,
};

const PAYLOAD_SHOWN: usize = 60;

pub(super) type Notice = (&'static str, String);

#[derive(Debug, PartialEq)]
pub(super) struct Told {
    pub notice: Notice,
    pub payload: Option<String>,
    pub repeats: u32,
}

fn told(notice: Notice) -> Told {
    Told { notice, payload: None, repeats: 0 }
}

#[derive(Clone)]
pub(super) struct Reader {
    pub address: Address,
    pub ty: TagType,
    pub scan_rate: Duration,
    pub limit: Option<Millis>,
}

#[derive(Default)]
struct Route {
    values: Vec<usize>,
    availability: Vec<usize>,
}

pub(super) struct Topics {
    pub readers: Vec<Reader>,
    routes: BTreeMap<String, Route>,
}

impl Topics {
    pub fn new(readers: Vec<Reader>) -> Topics {
        let mut routes: BTreeMap<String, Route> = BTreeMap::new();
        for (i, reader) in readers.iter().enumerate() {
            routes.entry(reader.address.topic.clone()).or_default().values.push(i);
            if let Some(topic) = &reader.address.availability {
                routes.entry(topic.clone()).or_default().availability.push(i);
            }
        }
        Topics { readers, routes }
    }

    pub fn names(&self) -> Vec<String> {
        self.routes.keys().cloned().collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Presence {
    Undeclared,
    Unsaid,
    Online,
    Gone,
}

#[derive(Clone, Copy)]
struct Said {
    value: Option<Value>,
    old: bool,
}

struct Watched {
    said: Option<Said>,
    presence: Presence,
    heard: Instant,
    silent: bool,
    refused: bool,
}

pub(super) struct Watch<'a> {
    topics: &'a Topics,
    points: Vec<Watched>,
    changed: BTreeSet<usize>,
    notices: Vec<Told>,
    announced: Throttle<(&'static str, String)>,
    complaints: Throttle<usize>,
}

fn shown(payload: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(&payload[..payload.len().min(PAYLOAD_SHOWN * 4)]).chars().take(PAYLOAD_SHOWN).collect();
    text
}

impl<'a> Watch<'a> {
    pub fn new(topics: &'a Topics, now: Instant) -> Watch<'a> {
        let watched = |reader: &Reader| Watched {
            said: None,
            presence: if reader.address.availability.is_some() { Presence::Unsaid } else { Presence::Undeclared },
            heard: now,
            silent: false,
            refused: false,
        };
        let points = topics.readers.iter().map(watched).collect::<Vec<_>>();
        Watch {
            topics,
            changed: (0..points.len()).collect(),
            points,
            notices: Vec::new(),
            announced: Throttle::new(QUIET),
            complaints: Throttle::new(QUIET),
        }
    }

    pub fn refused(&mut self, topic: &str) {
        let Some(route) = self.topics.routes.get(topic) else { return };
        for &i in route.values.iter().chain(&route.availability) {
            self.points[i].refused = true;
            self.changed.insert(i);
        }
        let hint = "allow IRON's user to read this topic on the broker";
        self.notices.push(told((SUBSCRIPTION_REFUSED, format!("topic={} hint={}", quoted(topic), quoted(hint)))));
    }

    pub fn message(&mut self, topic: &str, payload: &[u8], retained: bool, now: Instant) {
        let topics = self.topics;
        let Some(route) = topics.routes.get(topic) else { return };
        self.presence(topic, &route.availability, payload, now);
        for &i in &route.values {
            self.value(i, payload, retained, now);
        }
    }

    fn presence(&mut self, topic: &str, points: &[usize], payload: &[u8], now: Instant) {
        if points.is_empty() {
            return;
        }
        let online = payload::online(payload);
        let trouble = match online {
            Some(true) => None,
            Some(false) => Some((DEVICE_OFFLINE, None)),
            None => Some((AVAILABILITY_UNREADABLE, Some(shown(payload)))),
        };
        if let Some((what, payload)) = trouble {
            if let Some(Admitted { suppressed }) = self.announced.admit(&(what, topic.to_string()), now.into_std()) {
                self.notices.push(Told { notice: (what, format!("topic={}", quoted(topic))), payload, repeats: suppressed });
            }
        }
        for &i in points {
            let point = &mut self.points[i];
            let presence = if online == Some(true) { Presence::Online } else { Presence::Gone };
            if let Some(said) = point.said.as_mut().filter(|_| point.presence == Presence::Gone) {
                said.old = true;
            }
            point.presence = presence;
            self.changed.insert(i);
        }
    }

    fn value(&mut self, i: usize, payload: &[u8], retained: bool, now: Instant) {
        let reader = &self.topics.readers[i];
        let point = &mut self.points[i];
        let read = payload::read(&reader.address, reader.ty, payload);
        (point.heard, point.silent) = (now, false);
        point.said = Some(Said { value: read.as_ref().ok().copied(), old: retained });
        self.changed.insert(i);
        let topic = quoted(&reader.address.topic);
        let trouble = match (read, &reader.address.availability) {
            (Err(cause), _) => {
                let field = if reader.address.field.is_empty() {
                    String::new()
                } else {
                    format!(" field={}", quoted(&reader.address.field.join(".")))
                };
                let detail = format!("topic={topic}{field} cause={}", quoted(&cause));
                Some(((PAYLOAD_UNREADABLE, detail), Some(shown(payload))))
            }
            (Ok(_), Some(availability)) if !retained && point.presence == Presence::Unsaid => {
                Some(((AVAILABILITY_UNSAID, format!("topic={topic} availability={}", quoted(availability))), None))
            }
            _ => None,
        };
        let Some((notice, payload)) = trouble else { return };
        if let Some(Admitted { suppressed }) = self.complaints.admit(&i, now.into_std()) {
            self.notices.push(Told { notice, payload, repeats: suppressed });
        }
    }

    pub fn asked_to_change(&mut self, confirmed_by: &[Address]) -> Vec<usize> {
        let mut doubted = Vec::new();
        for (i, reader) in self.topics.readers.iter().enumerate() {
            if let Some(said) = self.points[i].said.as_mut().filter(|said| !said.old && confirmed_by.contains(&reader.address)) {
                said.old = true;
                doubted.push(i);
            }
        }
        self.changed.extend(&doubted);
        doubted
    }

    pub fn not_asked_after_all(&mut self, doubted: &[usize]) {
        for &i in doubted {
            if let Some(said) = &mut self.points[i].said {
                said.old = false;
            }
        }
        self.changed.extend(doubted);
    }

    fn silent_at(&self, i: usize) -> Option<Instant> {
        let point = &self.points[i];
        let limit = self.topics.readers[i].limit.filter(|_| !point.silent && !point.refused)?;
        Some(point.heard + limit.to_duration())
    }

    pub fn wake_at(&self) -> Option<Instant> {
        (0..self.points.len()).filter_map(|i| self.silent_at(i)).min()
    }

    pub fn expire(&mut self, now: Instant) {
        let mut silent = BTreeSet::new();
        for i in 0..self.points.len() {
            if self.silent_at(i).is_none_or(|at| now < at) {
                continue;
            }
            let reader = &self.topics.readers[i];
            self.points[i].silent = true;
            self.changed.insert(i);
            silent.insert((reader.address.topic.as_str(), reader.limit.unwrap_or(Millis::ZERO).text()));
        }
        self.notices
            .extend(silent.into_iter().map(|(topic, limit)| told((TOPIC_SILENT, format!("topic={} max_age={limit}", quoted(topic))))));
    }

    fn outcome(&self, i: usize) -> Outcome {
        let point = &self.points[i];
        match (point.said, point.presence) {
            _ if point.refused => Outcome::Refused,
            (None, _) | (_, Presence::Gone) => Outcome::Silent,
            _ if point.silent => Outcome::Silent,
            (Some(Said { value: None, .. }), _) => Outcome::Undecodable,
            (Some(Said { value: Some(value), old }), presence) if old || presence == Presence::Unsaid => Outcome::Uncertain(value),
            (Some(Said { value: Some(value), .. }), _) => Outcome::Value(value),
        }
    }

    pub fn take_changes(&mut self) -> (Vec<(usize, Outcome)>, Vec<Told>) {
        let changed = std::mem::take(&mut self.changed);
        (changed.into_iter().map(|i| (i, self.outcome(i))).collect(), std::mem::take(&mut self.notices))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_config::protocol::mqtt;

    const MINUTE: Duration = Duration::from_secs(60);
    const LAMP: &str = "mqtt://b/lamp?true=ON&false=OFF&availability=lamp/LWT";

    fn topics(uris: &[(&str, TagType)], limit: Option<Millis>) -> Topics {
        let reader = |&(uri, ty): &(&str, TagType)| Reader { address: mqtt::parse(uri).unwrap(), ty, scan_rate: MINUTE, limit };
        Topics::new(uris.iter().map(reader).collect())
    }

    fn minutes(n: i64) -> Option<Millis> {
        Some(Millis::from_secs(60 * n))
    }

    fn after(watch: &mut Watch<'_>) -> (Vec<Outcome>, Vec<&'static str>) {
        let (_, notices) = watch.take_changes();
        ((0..watch.points.len()).map(|i| watch.outcome(i)).collect(), notices.into_iter().map(|told| told.notice.0).collect())
    }

    fn on(on: bool) -> Value {
        Value::Bool(on)
    }

    #[test]
    fn req_drv_070_a_retained_message_is_an_old_value_until_a_live_one_comes() {
        let topics = topics(&[("mqtt://b/t", TagType::Float32)], minutes(10));
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        assert_eq!(after(&mut watch).0, [Outcome::Silent], "nothing was said yet");
        watch.message("t", b"5", true, now);
        assert_eq!(after(&mut watch).0, [Outcome::Uncertain(Value::Number(5.0))]);
        watch.message("t", b"5", false, now);
        assert_eq!(after(&mut watch).0, [Outcome::Value(Value::Number(5.0))]);
        watch.message("t", b"5", true, now);
        watch.expire(now + 10 * MINUTE);
        assert_eq!(after(&mut watch).0, [Outcome::Silent], "an old value is not kept for ever either");
    }

    #[test]
    fn req_drv_069_a_value_older_than_its_limit_is_bad_at_that_moment_and_named_once_per_topic() {
        let topics = topics(&[("mqtt://b/t?field=a", TagType::Int16), ("mqtt://b/t?field=b", TagType::Int16)], minutes(10));
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        watch.message("t", br#"{"a":1,"b":2}"#, false, now + MINUTE);
        assert_eq!(watch.wake_at(), Some(now + 11 * MINUTE));
        watch.expire(now + 11 * MINUTE - Duration::from_millis(1));
        assert_eq!(after(&mut watch), (vec![Outcome::Value(Value::Number(1.0)), Outcome::Value(Value::Number(2.0))], vec![]));
        watch.expire(now + 11 * MINUTE);
        assert_eq!(after(&mut watch), (vec![Outcome::Silent, Outcome::Silent], vec![TOPIC_SILENT]));
        assert_eq!(watch.wake_at(), None);
        watch.message("t", br#"{"a":3,"b":4}"#, false, now + 12 * MINUTE);
        assert_eq!(after(&mut watch).0[0], Outcome::Value(Value::Number(3.0)));
    }

    #[test]
    fn req_drv_069_a_device_is_believed_only_while_its_availability_says_online() {
        let topics = topics(&[(LAMP, TagType::Bool)], None);
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        watch.message("lamp", b"ON", false, now);
        assert_eq!(after(&mut watch), (vec![Outcome::Uncertain(on(true))], vec![AVAILABILITY_UNSAID]));
        watch.message("lamp/LWT", b"online", true, now);
        assert_eq!(after(&mut watch).0, [Outcome::Value(on(true))]);
        watch.message("lamp/LWT", b"offline", false, now);
        assert_eq!(after(&mut watch), (vec![Outcome::Silent], vec![DEVICE_OFFLINE]));
        watch.message("lamp", b"ON", false, now);
        assert_eq!(after(&mut watch).0, [Outcome::Silent], "a late value does not outvote the last will");
        watch.message("lamp/LWT", b"online", false, now);
        assert_eq!(after(&mut watch).0, [Outcome::Uncertain(on(true))], "from before the outage");
        watch.message("lamp", b"OFF", false, now);
        assert_eq!(after(&mut watch).0, [Outcome::Value(on(false))]);
        watch.message("lamp/LWT", b"gone fishing", false, now);
        assert_eq!(after(&mut watch), (vec![Outcome::Silent], vec![AVAILABILITY_UNREADABLE]));
    }

    #[test]
    fn req_drv_068_an_unreadable_payload_is_undecodable_and_reported_once_a_minute() {
        let topics = topics(&[("mqtt://b/t?field=temp", TagType::Float32)], None);
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        watch.message("t", br#"{"temp":"broken"}"#, false, now);
        let (outcomes, notices) = watch.take_changes();
        assert_eq!(outcomes, [(0, Outcome::Undecodable)]);
        let detail = "topic=t field=temp cause=\"not a number\"";
        let first =
            Told { notice: (PAYLOAD_UNREADABLE, detail.to_string()), payload: Some("{\"temp\":\"broken\"}".to_string()), repeats: 0 };
        assert_eq!(notices, [first]);
        watch.message("t", b"x", false, now + MINUTE / 2);
        assert_eq!(after(&mut watch).1, Vec::<&str>::new());
        watch.message("t", b"x", false, now + MINUTE);
        let again = watch.take_changes().1;
        assert_eq!((again.len(), again[0].notice.0, again[0].repeats), (1, PAYLOAD_UNREADABLE, 1), "the one held back is counted");
        watch.message("t", &[0xff; 5000], false, now + 2 * MINUTE);
        assert!(watch.take_changes().1[0].payload.as_ref().unwrap().chars().count() < 200, "a long payload is cut");
    }

    #[test]
    fn req_drv_068_more_unreadable_topics_than_the_log_has_room_for_are_not_a_flood() {
        let addresses: Vec<String> = (0..1500).map(|n| format!("mqtt://b/t{n}")).collect();
        let points: Vec<(&str, TagType)> = addresses.iter().map(|a| (a.as_str(), TagType::Int16)).collect();
        let topics = topics(&points, None);
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        for n in 0..4500 {
            watch.message(&format!("t{}", n % 1500), b"x", false, now);
        }
        assert_eq!(watch.take_changes().1.len(), iron_domain::report::MOST_KEYS);
    }

    #[test]
    fn req_drv_074_an_availability_topic_that_repeats_itself_or_flaps_is_named_once_a_minute() {
        let topics = topics(&[(LAMP, TagType::Bool)], None);
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        for n in 0..300 {
            let said = ["offline".to_string(), "online".to_string(), format!("rubbish {n}")];
            watch.message("lamp/LWT", said[n % 3].as_bytes(), false, now);
        }
        assert_eq!(after(&mut watch).1, [DEVICE_OFFLINE, AVAILABILITY_UNREADABLE]);
        watch.message("lamp/LWT", b"offline", false, now + MINUTE);
        let again = watch.take_changes().1;
        assert_eq!((again.len(), again[0].notice.0, again[0].repeats), (1, DEVICE_OFFLINE, 99), "the 99 held back are counted");
    }

    #[test]
    fn req_drv_072_what_a_command_asks_to_change_is_old_until_it_is_said_again() {
        let topics = topics(&[(LAMP, TagType::Bool), ("mqtt://b/other", TagType::Int16)], None);
        let now = Instant::now();
        let mut watch = Watch::new(&topics, now);
        watch.message("lamp/LWT", b"online", true, now);
        watch.message("lamp", b"ON", false, now);
        watch.message("other", b"1", false, now);
        watch.take_changes();
        let lamp = [mqtt::parse(LAMP).unwrap()];
        let doubted = watch.asked_to_change(&lamp);
        assert_eq!(watch.take_changes().0, [(0, Outcome::Uncertain(on(true)))]);
        assert!(watch.asked_to_change(&lamp).is_empty(), "an earlier command's doubt is not this one's to lift");
        watch.not_asked_after_all(&doubted);
        assert_eq!(watch.take_changes().0, [(0, Outcome::Value(on(true)))], "the command never went out");
        watch.asked_to_change(&lamp);
        watch.message("lamp", b"ON", false, now);
        assert_eq!(after(&mut watch).0, [Outcome::Value(on(true)), Outcome::Value(Value::Number(1.0))]);
    }

    #[test]
    fn req_drv_068_tags_on_one_topic_share_one_subscription() {
        let uris =
            [("mqtt://b/t?field=a", TagType::Int16), ("mqtt://b/t?field=b", TagType::Int16), (LAMP, TagType::Bool), (LAMP, TagType::Bool)];
        assert_eq!(topics(&uris, None).names(), ["lamp", "lamp/LWT", "t"]);
    }
}
