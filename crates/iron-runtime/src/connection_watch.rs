use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use iron_config::system_alarms::{offline_alarm, silent_alarm};
use iron_domain::alarm::AlarmKey;
use iron_domain::path::{Alias, TagPath};
use iron_domain::report::quoted;
use iron_domain::time::Millis;
use iron_domain::transport::AlarmTransition;
use iron_domain::{Quality, Value};
use iron_drivers::health::online_tag;
use iron_edge::{ConnectionPlan, Plan};
use iron_server::{Server, TagState};
use iron_transport::Clock;
use tokio::time::Instant;

use crate::system_alarms::{SystemAlarms, Verdict};
use crate::unseen::{Judged, Unseen};

pub const LOOK_EVERY: Duration = Duration::from_secs(1);
pub const OFFLINE_AFTER: Duration = Duration::from_secs(60);
pub const SILENT_AFTER: Duration = Duration::from_secs(5 * 60);
const TAGS_NAMED: usize = 5;

struct Outage {
    down_more_than_up: Duration,
    raised: bool,
}

impl Outage {
    fn standing(raised: bool) -> Outage {
        Outage { down_more_than_up: if raised { OFFLINE_AFTER } else { Duration::ZERO }, raised }
    }

    fn judge(&mut self, elapsed: Duration, online: bool) -> Option<AlarmTransition> {
        self.down_more_than_up = if online {
            self.down_more_than_up.saturating_sub(elapsed)
        } else {
            self.down_more_than_up.saturating_add(elapsed).min(OFFLINE_AFTER)
        };
        if !self.raised && self.down_more_than_up == OFFLINE_AFTER {
            self.raised = true;
            return Some(AlarmTransition::Active);
        }
        if self.raised && self.down_more_than_up.is_zero() {
            self.raised = false;
            return Some(AlarmTransition::Rtn);
        }
        None
    }
}

struct Device {
    tags: Vec<TagPath>,
    announce_after: Duration,
}

struct Watched {
    alias: Alias,
    online: TagPath,
    offline: Option<AlarmKey>,
    silent: Option<AlarmKey>,
    outage: Outage,
    online_time: Instant,
    devices: BTreeMap<String, Device>,
    unseen: Unseen<String>,
}

pub struct ConnectionWatch {
    server: Arc<Server>,
    clock: Arc<dyn Clock>,
    alarms: SystemAlarms,
    looked: Instant,
    connections: Vec<Watched>,
}

fn devices(planned: &ConnectionPlan, plan: &Plan) -> BTreeMap<String, Device> {
    let mut devices: BTreeMap<String, Device> = BTreeMap::new();
    for (point, tag) in planned.points.iter().zip(&planned.tags) {
        let (name, quiet_for) = match point.address.mqtt().zip(planned.connection.settings.mqtt()) {
            Some((address, broker)) => (address.topic.clone(), broker.max_age_of(address).map_or(Duration::ZERO, Millis::to_duration)),
            None => (String::new(), Duration::ZERO),
        };
        let device = devices.entry(name).or_insert(Device { tags: Vec::new(), announce_after: SILENT_AFTER });
        device.tags.push(plan.tags[*tag].path.clone());
        device.announce_after = device.announce_after.max(quiet_for);
    }
    devices
}

fn readable(state: Option<TagState>) -> bool {
    state.is_some_and(|state| state.value.is_some() && state.quality != Quality::Bad)
}

impl ConnectionWatch {
    #[must_use]
    pub fn new(plan: &Plan, server: &Arc<Server>, clock: Arc<dyn Clock>) -> ConnectionWatch {
        let now = Instant::now();
        let connections = plan
            .connections
            .iter()
            .map(|planned| {
                let offline = offline_alarm(&planned.alias);
                let raised =
                    offline.as_ref().and_then(|key| server.journal().alarm(&key.tag, &key.alarm)).is_some_and(|view| view.state.active);
                Watched {
                    alias: planned.alias.clone(),
                    online: online_tag(&plan.edge, &planned.alias),
                    offline,
                    silent: silent_alarm(&planned.alias),
                    outage: Outage::standing(raised),
                    online_time: now,
                    devices: devices(planned, plan),
                    unseen: Unseen::default(),
                }
            })
            .collect();
        ConnectionWatch { server: server.clone(), clock, alarms: SystemAlarms::new(server), looked: now, connections }
    }

    pub async fn run(mut self) {
        let mut every = tokio::time::interval(LOOK_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.look().await;
        }
    }

    async fn look(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(std::mem::replace(&mut self.looked, now));
        for connection in &mut self.connections {
            let Some(Value::Bool(online)) = self.server.current(connection.online.as_str()).and_then(|state| state.value) else { continue };
            if let Some(transition) = connection.outage.judge(elapsed, online) {
                self.alarms.report(connection.offline.clone(), Verdict { transition, ts: self.clock.now() }).await;
            }
            if !online {
                continue;
            }
            connection.online_time += elapsed;
            let silent: BTreeMap<String, Duration> = connection
                .devices
                .iter()
                .filter(|(_, device)| !device.tags.iter().any(|tag| readable(self.server.current(tag.as_str()))))
                .map(|(name, device)| (name.clone(), device.announce_after))
                .collect();
            let Some(judged) = connection.unseen.check(connection.online_time, &silent) else { continue };
            if let Judged::Announce(names) = &judged {
                for device in names.iter().filter_map(|name| connection.devices.get(name)) {
                    let named: Vec<&str> = device.tags.iter().take(TAGS_NAMED).map(TagPath::as_str).collect();
                    log::warn!(
                        "connected, but no value comes alias={} tags={} first={}",
                        quoted(connection.alias.as_str()),
                        device.tags.len(),
                        quoted(&named.join(" "))
                    );
                }
            }
            self.alarms.report(connection.silent.clone(), Verdict { transition: judged.transition(), ts: self.clock.now() }).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use iron_domain::alarm_state::Action;
    use iron_domain::auth::{Actor, Role};
    use iron_domain::path::AreaName;
    use iron_domain::time::Timestamp;
    use iron_domain::transport::{DataMessage, SampleMessage};
    use iron_edge::EdgeConfig;
    use iron_server::{AlarmJournal, Record};
    use iron_testkit::dir::TempDir;
    use iron_transport::ManualClock;

    const TAGS: &str = r#"
site:
  level:
    source: modbus://plc/holding/0
    type: float32
    range: [0, 100]
  flow:
    source: modbus://plc/holding/2
    type: float32
    range: [0, 100]
  attic:
    source: mqtt://broker/attic?field=t
    type: float32
    range: [0, 100]
  cellar:
    source: mqtt://broker/cellar?field=t&max_age=20m
    type: float32
    range: [0, 100]
"#;
    const CONNECTIONS: &str = "plc: { host: 127.0.0.1 }\nbroker: { host: 127.0.0.1, security: none }\n";

    const PUBLISH_EVERY: u64 = 30;

    struct Site {
        watch: ConnectionWatch,
        server: Arc<Server>,
        clock: Arc<ManualClock>,
        readings: BTreeMap<String, (Value, Quality)>,
    }

    impl Site {
        fn open(dir: &TempDir) -> Site {
            let files = [("config/tags/site.yaml", TAGS), ("config/connections.yaml", CONNECTIONS)];
            let checked = iron_config::validate::check(&files.iter().map(|(path, text)| (path.to_string(), text.to_string())).collect());
            assert!(checked.report.is_valid(), "{}", checked.report.text());
            let clock = Arc::new(ManualClock::new(Timestamp::from_epoch_ms(1_790_000_000_000)));
            let journal = AlarmJournal::open(&dir.join("alarms.db"), &checked.project).unwrap();
            let server = Arc::new(Server::new(&checked.project, &[], Millis::from_secs(60), journal, clock.clone()));
            let config = EdgeConfig::new(&"edge".parse().unwrap(), vec![AreaName::parse("site").unwrap()], "h");
            let plan = Plan::new(&checked.project, &config).unwrap();
            let watch = ConnectionWatch::new(&plan, &server, clock.clone());
            Site { watch, server, clock, readings: BTreeMap::new() }
        }

        fn reads(&mut self, tag: &str, value: Value, quality: Quality) {
            self.readings.insert(tag.to_string(), (value, quality));
            self.publish();
        }

        fn publish(&self) {
            let ts = self.clock.now();
            let samples = self.readings.iter().map(|(tag, (value, quality))| {
                let (tag, value) = (tag.parse().unwrap(), (*quality != Quality::Bad).then_some(*value));
                DataMessage::Sample(SampleMessage { tag, value, quality: *quality, ts, clock_suspect: false })
            });
            self.server.ingest_own(&samples.collect::<Vec<_>>()).unwrap();
        }

        fn online(&mut self, alias: &str, online: bool) {
            self.reads(&format!("_iron.edge.connections.{alias}.online"), Value::Bool(online), Quality::Good);
        }

        async fn after(&mut self, seconds: u64) {
            for second in 0..seconds {
                if second % PUBLISH_EVERY == 0 {
                    self.publish();
                }
                tokio::time::advance(LOOK_EVERY).await;
                self.clock.advance(Millis::from_secs(1));
                self.watch.look().await;
            }
        }

        fn raised(&self) -> Vec<String> {
            let journal = self.server.journal();
            let announced = journal.entries(0, 1_000).unwrap().into_iter().filter(|entry| entry.annunciate);
            let named = announced.filter_map(|entry| match entry.record {
                Record::Alarm { tag, alarm, .. } => Some(format!("{tag}/{alarm}")),
                _ => None,
            });
            named.collect()
        }

        fn active(&self, key: Option<AlarmKey>) -> bool {
            let key = key.unwrap();
            self.server.journal().alarm(&key.tag, &key.alarm).unwrap().state.active
        }
    }

    fn alias(name: &str) -> Alias {
        Alias::parse(name).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_024_a_dead_connection_is_one_alarm_after_a_minute_and_a_restart_neither_clears_nor_repeats_it() {
        let dir = TempDir::new("connection-offline");
        let mut site = Site::open(&dir);
        site.online("plc", true);
        site.reads("site.level", Value::Number(5.0), Quality::Good);
        site.after(5).await;
        site.online("plc", false);
        site.after(20).await;
        site.online("plc", true);
        site.after(5).await;
        site.online("plc", false);
        site.after(20).await;
        assert_eq!(site.raised(), Vec::<String>::new(), "a lost poll and a short break wake nobody");
        site.after(625).await;
        assert_eq!(site.raised().len(), 1, "{:?}", site.raised());
        assert!(site.active(offline_alarm(&alias("plc"))));

        drop(site);
        let mut site = Site::open(&dir);
        site.after(30).await;
        site.online("plc", false);
        site.after(120).await;
        assert_eq!(site.raised().len(), 1, "still dead after a restart: {:?}", site.raised());
        assert!(site.active(offline_alarm(&alias("plc"))));

        drop(site);
        let mut site = Site::open(&dir);
        site.online("plc", true);
        site.reads("site.level", Value::Number(5.0), Quality::Good);
        site.after(65).await;
        assert!(!site.active(offline_alarm(&alias("plc"))), "it came back while the server was down");
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_024_a_restart_keeps_the_alarm_at_its_full_minute_and_forgets_a_count_that_raised_nothing() {
        let dir = TempDir::new("connection-restart");
        let offline = |site: &Site| site.active(offline_alarm(&alias("plc")));
        let mut site = Site::open(&dir);
        site.online("plc", false);
        site.after(40).await;
        drop(site);
        let mut site = Site::open(&dir);
        site.online("plc", false);
        site.after(55).await;
        assert!(!offline(&site), "40 s before the restart do not count");
        site.after(10).await;
        assert!(offline(&site));
        site.online("plc", true);
        site.after(30).await;
        drop(site);
        let mut site = Site::open(&dir);
        site.online("plc", true);
        site.after(55).await;
        assert!(offline(&site), "a standing alarm needs its whole minute online after a restart");
        site.after(10).await;
        assert!(!offline(&site));
        assert_eq!(site.raised().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_024_a_connection_dead_from_the_first_start_is_announced() {
        let dir = TempDir::new("connection-never");
        let mut site = Site::open(&dir);
        site.online("plc", false);
        site.after(65).await;
        assert!(site.active(offline_alarm(&alias("plc"))));
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_025_a_device_that_sends_nothing_behind_a_healthy_connection_is_announced_after_its_own_time() {
        let dir = TempDir::new("connection-silent");
        let mut site = Site::open(&dir);
        site.online("plc", true);
        site.online("broker", true);
        site.reads("site.level", Value::Number(5.0), Quality::Good);
        site.reads("site.flow", Value::Number(5.0), Quality::Bad);
        site.reads("site.attic", Value::Number(5.0), Quality::Bad);
        site.after(290).await;
        assert_eq!(site.raised(), Vec::<String>::new());
        site.after(400).await;
        assert!(site.active(silent_alarm(&alias("broker"))), "the attic has the default max_age of 10 minutes");
        assert_eq!(site.raised().len(), 1);
        site.after(700).await;
        assert_eq!(site.raised().len(), 2, "the cellar was given 20 minutes and is announced by itself");
        assert!(!site.active(silent_alarm(&alias("plc"))), "one of its tags is read");
        site.reads("site.attic", Value::Number(5.0), Quality::Good);
        site.reads("site.cellar", Value::Number(5.0), Quality::Good);
        site.after(61).await;
        assert!(!site.active(silent_alarm(&alias("broker"))));

        site.reads("site.level", Value::Number(5.0), Quality::Bad);
        site.after(400).await;
        assert!(site.active(silent_alarm(&alias("plc"))), "the gateway answers, the device behind it does not");
        site.online("plc", false);
        site.after(130).await;
        assert!(
            site.active(silent_alarm(&alias("plc"))) && site.active(offline_alarm(&alias("plc"))),
            "silent stands while the link is lost"
        );
    }

    async fn silent_and_acknowledged(dir: &TempDir) -> Site {
        let mut site = Site::open(dir);
        site.online("plc", true);
        site.reads("site.level", Value::Number(5.0), Quality::Bad);
        site.after(400).await;
        assert_eq!(site.raised().len(), 1);
        let key = silent_alarm(&alias("plc")).unwrap();
        let operator = Actor { identity: "ana".into(), role: Role::Operator };
        site.server.act(&key.tag, &key.alarm, &Action::Acknowledge, &operator).unwrap();
        site
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_024_a_link_down_more_than_up_is_one_alarm_and_short_breaks_never_add_up() {
        struct Case {
            what: &'static str,
            periods: usize,
            down: u64,
            up: u64,
            raised: usize,
            active: bool,
        }
        let cases = [
            Case { what: "a plain outage", periods: 1, down: 62, up: 0, raised: 1, active: true },
            Case { what: "a plain outage, 55 s after its end", periods: 1, down: 62, up: 55, raised: 1, active: true },
            Case { what: "a plain outage, a minute after its end", periods: 1, down: 62, up: 62, raised: 1, active: false },
            Case { what: "an outage of under a minute", periods: 1, down: 58, up: 0, raised: 0, active: false },
            Case { what: "two short outages with a short break", periods: 2, down: 20, up: 5, raised: 0, active: false },
            Case { what: "55 s down, 3 s up", periods: 40, down: 55, up: 3, raised: 1, active: true },
            Case { what: "59 s down, 31 s up", periods: 40, down: 59, up: 31, raised: 1, active: true },
            Case { what: "1 s down, 29 s up, for an hour", periods: 120, down: 1, up: 29, raised: 0, active: false },
            Case { what: "40 s down, 35 s up, twice", periods: 2, down: 40, up: 35, raised: 0, active: false },
        ];
        for Case { what, periods, down, up, raised, active } in cases {
            let dir = TempDir::new("connection-flaps");
            let mut site = Site::open(&dir);
            site.reads("site.level", Value::Number(5.0), Quality::Good);
            for _ in 0..periods {
                site.online("plc", false);
                site.after(down).await;
                site.online("plc", true);
                site.after(up).await;
            }
            assert_eq!((site.raised().len(), site.active(offline_alarm(&alias("plc")))), (raised, active), "{what}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_025_a_blip_of_the_link_neither_repeats_a_silent_alarm_nor_undoes_its_acknowledgment() {
        let dir = TempDir::new("connection-blip");
        let mut site = silent_and_acknowledged(&dir).await;
        for _ in 0..5 {
            site.online("plc", false);
            site.after(1).await;
            site.online("plc", true);
            site.after(400).await;
        }
        assert_eq!(site.raised().len(), 1, "{:?}", site.raised());
        let key = silent_alarm(&alias("plc")).unwrap();
        assert!(!site.server.journal().alarm(&key.tag, &key.alarm).unwrap().state.unacknowledged);
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_025_a_restart_does_not_clear_a_silent_alarm_that_is_still_true() {
        let dir = TempDir::new("connection-silent-restart");
        drop(silent_and_acknowledged(&dir).await);
        let mut site = Site::open(&dir);
        site.online("plc", false);
        site.after(2).await;
        site.online("plc", true);
        site.after(120).await;
        assert!(site.active(silent_alarm(&alias("plc"))));
        site.reads("site.level", Value::Number(5.0), Quality::Good);
        site.after(61).await;
        assert!(!site.active(silent_alarm(&alias("plc"))));
    }

    #[tokio::test(start_paused = true)]
    async fn req_alm_025_the_time_a_connection_was_lost_does_not_make_its_devices_silent() {
        let dir = TempDir::new("connection-returns");
        let mut site = Site::open(&dir);
        site.online("plc", true);
        site.reads("site.level", Value::Number(5.0), Quality::Bad);
        site.after(2).await;
        site.online("plc", false);
        site.after(900).await;
        site.online("plc", true);
        site.after(120).await;
        assert!(!site.active(silent_alarm(&alias("plc"))), "its devices get their 5 minutes after the return");
    }
}
