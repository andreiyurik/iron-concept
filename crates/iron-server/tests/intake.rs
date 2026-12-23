mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use iron_config::model::{historian_full_tag, HISTORIAN_FULL_ALARM};
use iron_domain::alarm_state::Lifecycle;
use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::AlarmTransition::{Active, Rtn};
use iron_domain::transport::{DataMessage, GapMarker};
use iron_domain::Value;
use iron_server::{run, run_until, IntakeError, Interest, Record, StoreError, Update};

const HISTORIAN_FULL: &str = "_iron.server.historian.full";

fn tags(names: &[&str]) -> Interest {
    Interest { tags: names.iter().map(|n| path(n)).collect::<BTreeSet<_>>(), alarms: false }
}

#[test]
fn req_eng_008_alm_009_acknowledged_only_after_every_store_and_the_journal_commit() {
    let mut h = Harness::in_memory();
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0), alarm("zone_1.temp", "high", Active, T0)]);
    assert!(h.acks("edge_1").is_empty(), "nothing is acknowledged on hand-off");
    h.server.ingest(&batch).unwrap();
    assert_eq!(h.acks("edge_1").len(), 2);
    let batch = h.deliver("edge_2", vec![sample("zone_2.temp", 20.0, T0)]);
    h.server.ingest(&batch).unwrap();
    let written = h.store.written.lock().unwrap().clone();
    assert!(written.iter().any(|m| matches!(m, DataMessage::Sample(s) if s.tag == "zone_1.spread")), "server-derived results are stored");
    let spread = h.server.journal().alarm(&common::path("zone_1.spread"), "high").unwrap();
    assert_eq!(spread.lifecycle(), Lifecycle::UnackActive, "the server's own detection reaches the journal");
    assert_eq!(h.server.journal().entries(0, 10).unwrap().len(), 2);
}

#[test]
fn req_eng_009_010_a_failed_write_acknowledges_nothing_tells_no_one_and_stops_the_intake() {
    let mut h = Harness::in_memory();
    let sub = h.server.subscribe(tags(&["zone_1.temp"]));
    h.store.fail_with(Some(StoreError::Failed("disk broken".into())));
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0), alarm("zone_1.temp", "high", Active, T0)]);
    assert!(matches!(h.server.ingest(&batch), Err(IntakeError::Store(_))));
    assert!(h.acks("edge_1").is_empty());
    assert!(sub.try_next().is_none());
    assert!(h.recorder.take().is_empty());
    assert!(h.server.journal().entries(0, 10).unwrap().is_empty());
    h.store.fail_with(None);
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 31.0, T0 + 1)]);
    assert_eq!(h.server.ingest(&batch), Err(IntakeError::Stopped));
    assert_eq!(h.server.tick(), Err(IntakeError::Stopped));
    assert!(h.acks("edge_1").is_empty());
}

#[test]
fn req_eng_009_subscribers_are_told_after_the_commit() {
    let mut h = Harness::in_memory();
    let sub = h.server.subscribe(tags(&["zone_1.temp"]));
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    assert!(sub.try_next().is_none());
    h.server.ingest(&batch).unwrap();
    let got = sub.try_next().unwrap();
    assert!(matches!(got.update, Update::Tag { ref tag, state } if tag == "zone_1.temp" && state.value == Some(Value::Number(30.0))));
}

#[test]
fn req_trn_004_any_interleaving_of_alarm_events_reaches_the_same_state() {
    let events = [
        alarm("zone_1.temp", "high", Active, T0 + 100),
        alarm("zone_1.temp", "high", Rtn, T0 + 200),
        alarm("zone_1.temp", "high", Active, T0 + 300),
    ];
    let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    for order in orders {
        let mut h = Harness::in_memory();
        for i in order {
            h.ingest("edge_1", vec![events[i].clone()]);
        }
        for i in order {
            h.ingest("edge_1", vec![events[i].clone()]);
        }
        let view = h.server.journal().alarm(&common::path("zone_1.temp"), "high").unwrap();
        assert_eq!((view.lifecycle(), view.state.condition_ts), (Lifecycle::UnackActive, Some(at(T0 + 300))), "order {order:?}");
        assert_eq!(h.server.journal().entries(0, 100).unwrap().len(), 3, "order {order:?}");
    }
}

#[test]
fn req_eng_011_a_subscription_starts_with_the_current_state() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0), alarm("zone_1.temp", "high", Active, T0)]);
    let sub = h.server.subscribe(Interest { tags: [path("zone_1.temp"), path("zone_1.flow")].into(), alarms: true });
    let first: Vec<Update> = std::iter::from_fn(|| sub.try_next()).map(|d| d.update).collect();
    assert!(matches!(&first[0], Update::Tag { tag, .. } if tag == "zone_1.temp"));
    let alarms: Vec<_> = first[1..].iter().filter_map(|u| if let Update::Alarm(v) = u { Some(v) } else { None }).collect();
    assert_eq!(alarms.len(), 9, "4 configured alarms, the historian's own, and 2 for each of the 2 connections");
    assert_eq!(alarms.iter().find(|v| v.tag == "zone_1.temp" && v.alarm == "high").unwrap().lifecycle(), Lifecycle::UnackActive);
    assert_eq!(first.len(), 10, "no state for a tag that never reported");
}

#[test]
fn req_eng_012_a_slow_subscriber_gets_the_latest_value_per_tag_and_never_blocks_the_engine() {
    let mut h = Harness::in_memory();
    let slow = h.server.subscribe(tags(&["zone_1.temp", "zone_1.flow"]));
    let other = h.server.subscribe(tags(&["zone_1.temp"]));
    for i in 0..1_000 {
        h.ingest("edge_1", vec![sample("zone_1.temp", f64::from(i % 90), T0 + i64::from(i))]);
        if i == 10 {
            h.ingest("edge_1", vec![sample("zone_1.flow", 7.0, T0 + 10)]);
        }
    }
    assert_eq!(slow.pending(), 2, "one pending update per key");
    let temp = slow.try_next().unwrap();
    assert!(matches!(temp.update, Update::Tag { ref tag, state } if tag == "zone_1.temp" && state.ts == at(T0 + 999)));
    assert_eq!(temp.coalesced, 999);
    let flow = slow.try_next().unwrap();
    assert!(matches!(flow.update, Update::Tag { ref tag, .. } if tag == "zone_1.flow"));
    assert_eq!(flow.coalesced, 0);
    assert!(slow.try_next().is_none());
    assert_eq!(other.try_next().unwrap().coalesced, 999);
}

#[tokio::test]
async fn req_eng_012_a_waiting_subscriber_is_woken_by_a_change() {
    let mut h = Harness::in_memory();
    let sub = h.server.subscribe(tags(&["zone_1.temp"]));
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    let got = tokio::time::timeout(Duration::from_secs(5), sub.next()).await.unwrap();
    assert!(matches!(got.update, Update::Tag { ref tag, .. } if tag == "zone_1.temp"));
}

#[tokio::test]
async fn req_eng_008_010_the_intake_loop_acknowledges_batches_and_ends_on_a_failed_write() {
    let h = Harness::in_memory();
    let hello =
        iron_transport::Hello { edge: edge_id("edge_1"), protocol_version: iron_transport::PROTOCOL_VERSION, config_hash: "hash".into() };
    let mut session = h.bus.edges.connect(hello).unwrap();
    for i in 0..5 {
        session.data.try_send(iron_transport::Lane::Live, sample("zone_1.temp", 30.0, T0 + i)).unwrap();
    }
    let store = h.store.clone();
    let mut data = h.bus.data;
    let server = Arc::new(h.server);
    let mut acknowledged = 0;
    let all_acknowledged = async {
        while acknowledged < 5 {
            acknowledged += std::iter::from_fn(|| session.data.try_ack()).count();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        ended = run(&mut data, server.clone(), 2) => panic!("the loop ended while the transport is open: {ended:?}"),
        waited = tokio::time::timeout(Duration::from_secs(60), all_acknowledged) => waited.expect("every message is acknowledged"),
    }
    assert_eq!(acknowledged, 5);
    store.fail_with(Some(StoreError::Failed("disk broken".into())));
    session.data.try_send(iron_transport::Lane::Live, sample("zone_1.temp", 31.0, T0 + 10)).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(5), run(&mut data, server.clone(), 2)).await.unwrap();
    assert!(matches!(ended, Err(IntakeError::Store(_))));
    assert!(session.data.try_ack().is_none());
}

#[tokio::test]
async fn req_dep_005_stopping_the_intake_first_stores_and_acknowledges_what_the_transport_holds() {
    let h = Harness::in_memory();
    let hello =
        iron_transport::Hello { edge: edge_id("edge_1"), protocol_version: iron_transport::PROTOCOL_VERSION, config_hash: "hash".into() };
    let mut session = h.bus.edges.connect(hello).unwrap();
    for i in 0..7 {
        session.data.try_send(iron_transport::Lane::Live, sample("zone_1.temp", 30.0 + f64::from(i), T0 + i64::from(i))).unwrap();
    }
    let store = h.store.clone();
    let mut data = h.bus.data;
    let server = Arc::new(h.server);
    let stopped = tokio::time::timeout(Duration::from_secs(5), run_until(&mut data, server.clone(), 3, std::future::ready(()))).await;
    assert_eq!(stopped.expect("a stopped intake returns"), Ok(()));
    let stored = store.written.lock().unwrap().iter().filter(|m| matches!(m, DataMessage::Sample(s) if s.tag == "zone_1.temp")).count();
    assert_eq!(stored, 7, "every message already in the transport was stored");
    assert_eq!(std::iter::from_fn(|| session.data.try_ack()).count(), 7, "and acknowledged");
    assert_eq!(server.current("zone_1.temp").and_then(|s| s.value), Some(Value::Number(36.0)));
}

#[test]
fn req_eng_008_013_the_historian_commit_gates_the_ack_and_a_lapse_is_published() {
    use iron_domain::history::{Item, Retention};
    use iron_historian::{SqliteHistorian, Storage};
    let dir = TempDir::new("server");
    let project = project();
    let historian = SqliteHistorian::open(&dir.path().join("historian.db"), Retention::default(), project.in_force(ms(60_000))).unwrap();
    let reader = SqliteHistorian::open(&dir.path().join("historian.db"), Retention::default(), project.in_force(ms(60_000))).unwrap();
    let mut h = Harness::new(&project, iron_server::AlarmJournal::open_in_memory(&project).unwrap());
    h.server.add_store(Box::new(iron_server::HistorianStore(historian))).unwrap();
    let sub = h.server.subscribe(tags(&["zone_1.temp"]));
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0), alarm("zone_1.temp", "high", Active, T0)]);
    h.ingest("edge_2", vec![sample("zone_2.temp", 25.0, T0)]);
    assert_eq!(h.acks("edge_1").len(), 2);
    let raw = reader.raw(&path("zone_1.spread"), at(T0), at(T0 + 2)).unwrap();
    let stored: Vec<(i64, Option<f64>)> = raw
        .iter()
        .filter_map(|i| if let Item::Value { sample, .. } = i { Some((sample.ts.epoch_ms(), sample.value)) } else { None })
        .collect();
    assert_eq!(stored, vec![(T0, None), (T0 + 1, Some(5.0))], "both server-derived results stored, each with its own identity");
    assert_eq!(reader.alarm_events(at(T0), at(T0 + 1)).unwrap().len(), 1);
    while sub.try_next().is_some() {}
    h.clock.advance(ms(120_000));
    h.server.tick().unwrap();
    assert_eq!(sub.try_next().map(|d| d.update), Some(Update::Unknown { tag: path("zone_1.temp") }));
    assert_eq!(h.server.current("zone_1.temp"), None);
    let in_history = reader.raw(&path("zone_1.temp"), at(T0 + 120_000), at(T0 + 120_001)).unwrap();
    assert!(!in_history.iter().any(|i| matches!(i, Item::Value { .. })), "history agrees the value is unknown: {in_history:?}");
}

struct Busy {
    busy_answers: u32,
    written: Arc<std::sync::Mutex<usize>>,
}

impl iron_historian::Storage for Busy {
    fn write(&mut self, batch: &[DataMessage]) -> Result<iron_historian::Written, iron_historian::Error> {
        if self.busy_answers > 0 {
            self.busy_answers -= 1;
            return Err(iron_historian::Error::Busy("database is locked".into()));
        }
        *self.written.lock().unwrap() += batch.len();
        Ok(iron_historian::Written::default())
    }

    fn raw(&self, _: &TagPath, _: Timestamp, _: Timestamp) -> Result<Vec<iron_domain::history::Item>, iron_historian::Error> {
        Ok(Vec::new())
    }

    fn rollups(
        &self,
        _: &TagPath,
        _: iron_domain::history::Width,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<iron_domain::history::Bucket>, iron_historian::Error> {
        Ok(Vec::new())
    }

    fn alarm_events(&self, _: Timestamp, _: Timestamp) -> Result<Vec<iron_domain::transport::AlarmEvent>, iron_historian::Error> {
        Ok(Vec::new())
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, iron_historian::Error> {
        Ok(Vec::new())
    }

    fn maintain(&mut self, _: Timestamp) -> Result<iron_historian::Maintained, iron_historian::Error> {
        Ok(iron_historian::Maintained::default())
    }
}

#[test]
fn req_eng_014_his_007_a_busy_historian_is_retried_and_the_intake_continues() {
    let mut h = Harness::in_memory();
    let written = Arc::new(std::sync::Mutex::new(0));
    h.server.add_store(Box::new(iron_server::HistorianStore(Busy { busy_answers: 2, written: written.clone() }))).unwrap();
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    assert_eq!(h.acks("edge_1").len(), 1);
    assert!(*written.lock().unwrap() > 0, "the batch was stored once the store stopped being busy");
}

#[test]
fn req_eng_010_his_007_a_historian_that_stays_busy_stops_the_intake_unacknowledged() {
    let mut h = Harness::in_memory();
    let written = Arc::new(std::sync::Mutex::new(0));
    let busy = Busy { busy_answers: iron_historian::BUSY_ATTEMPTS, written: written.clone() };
    h.server.add_store(Box::new(iron_server::HistorianStore(busy))).unwrap();
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    assert!(matches!(h.server.ingest(&batch), Err(IntakeError::Store(_))));
    assert!(h.acks("edge_1").is_empty());
    assert_eq!(h.server.ingest(&batch), Err(IntakeError::Stopped));
    assert_eq!(*written.lock().unwrap(), 0);
}

#[test]
fn req_eng_014_a_write_lock_held_briefly_by_another_connection_only_delays_the_intake() {
    use iron_domain::history::Retention;
    use iron_historian::SqliteHistorian;
    let dir = TempDir::new("server");
    let db = dir.path().join("historian.db");
    let project = project();
    let historian = SqliteHistorian::open(&db, Retention::default(), project.in_force(ms(60_000))).unwrap();
    let mut h = Harness::new(&project, iron_server::AlarmJournal::open_in_memory(&project).unwrap());
    h.server.add_store(Box::new(iron_server::HistorianStore(historian))).unwrap();
    let holder = rusqlite::Connection::open(&db).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        holder.execute_batch("COMMIT").unwrap();
    });
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    h.server.ingest(&batch).unwrap();
    releaser.join().unwrap();
    assert_eq!(h.acks("edge_1").len(), 1);
}

#[tokio::test]
async fn req_eng_008_014_the_intake_writes_off_the_async_task_and_reads_stay_available() {
    let h = Harness::in_memory();
    let written = Arc::new(std::sync::Mutex::new(0));
    h.server.add_store(Box::new(iron_server::HistorianStore(Busy { busy_answers: 4, written: written.clone() }))).unwrap();
    let hello =
        iron_transport::Hello { edge: edge_id("edge_1"), protocol_version: iron_transport::PROTOCOL_VERSION, config_hash: "hash".into() };
    let mut session = h.bus.edges.connect(hello).unwrap();
    session.data.try_send(iron_transport::Lane::Live, sample("zone_1.temp", 30.0, T0)).unwrap();
    let mut data = h.bus.data;
    let server = Arc::new(h.server);
    let intake = tokio::spawn({
        let server = server.clone();
        async move { run(&mut data, server, 8).await }
    });
    while server.current("zone_1.temp").is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(*written.lock().unwrap(), 0, "the store is still retrying while this task runs");
    assert!(session.data.try_ack().is_none(), "not acknowledged before the store commits");
    tokio::time::timeout(Duration::from_secs(5), async {
        while session.data.try_ack().is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(*written.lock().unwrap() > 0, "the batch was stored once the store stopped being busy");
    intake.abort();
}

struct Gate {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

impl iron_server::Store for Gate {
    fn write(&mut self, _: &[DataMessage]) -> Result<(), StoreError> {
        self.entered.send(()).unwrap();
        self.release.recv_timeout(Duration::from_secs(5)).map_err(|e| StoreError::Failed(e.to_string()))
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, StoreError> {
        Ok(Vec::new())
    }

    fn store_open_gaps(&mut self, _: &[GapMarker]) -> Result<(), StoreError> {
        Ok(())
    }
}

#[test]
fn req_eng_009_a_subscription_never_snapshots_a_commit_in_progress_nor_misses_it() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    let (entered_tx, entered) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    h.server.add_store(Box::new(Gate { entered: entered_tx, release: release_rx })).unwrap();
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 31.0, T0 + 1)]);
    let server = Arc::new(h.server);
    let writer = std::thread::spawn({
        let server = server.clone();
        move || server.ingest(&batch)
    });
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let (subscribed_tx, subscribed) = std::sync::mpsc::channel();
    let subscriber = std::thread::spawn({
        let server = server.clone();
        move || subscribed_tx.send(server.subscribe(tags(&["zone_1.temp"]))).unwrap()
    });
    assert!(subscribed.recv_timeout(Duration::from_millis(200)).is_err(), "the snapshot waits for the commit in progress");
    release.send(()).unwrap();
    writer.join().unwrap().unwrap();
    let sub = subscribed.recv_timeout(Duration::from_secs(5)).unwrap();
    subscriber.join().unwrap();
    let updates: Vec<Update> = std::iter::from_fn(|| sub.try_next()).map(|d| d.update).collect();
    assert!(
        matches!(updates.as_slice(), [Update::Tag { tag, state }] if tag == "zone_1.temp" && state.value == Some(Value::Number(31.0))),
        "{updates:?}"
    );
}

fn full() -> StoreError {
    StoreError::Full("room 10 bytes is below the reserve of 20 bytes".into())
}

fn historian_full_alarm_active(h: &Harness) -> bool {
    h.server.journal().alarm(&historian_full_tag(), HISTORIAN_FULL_ALARM).unwrap().state.active
}

fn notified_alarms(h: &Harness) -> Vec<(String, String)> {
    h.recorder
        .take()
        .into_iter()
        .filter_map(|(entry, _, _)| match entry.record {
            Record::Alarm { tag, alarm, .. } => Some((tag.to_string(), alarm)),
            _ => None,
        })
        .collect()
}

#[test]
fn req_his_017_018_a_full_disk_keeps_alarms_the_journal_and_notifications_and_raises_the_full_alarm() {
    let mut h = Harness::in_memory();
    h.store.fail_with(Some(full()));
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0), alarm("zone_1.temp", "high", Active, T0)]);
    h.server.ingest(&batch).unwrap();
    assert_eq!(h.acks("edge_1").len(), 2, "acknowledged though not stored");
    assert!(h.store.written.lock().unwrap().is_empty());
    assert_eq!(h.server.journal().alarm(&path("zone_1.temp"), "high").unwrap().lifecycle(), Lifecycle::UnackActive);
    assert_eq!(notified_alarms(&h), [("zone_1.temp".to_string(), "high".to_string())], "the notifier is told");
    assert!(h.server.history_full());
    h.clock.advance(ms(1_000));
    h.server.tick().unwrap();
    assert!(historian_full_alarm_active(&h));
    assert_eq!(h.server.current(HISTORIAN_FULL).unwrap().value, Some(Value::Bool(true)));
    assert_eq!(notified_alarms(&h), [(HISTORIAN_FULL.to_string(), HISTORIAN_FULL_ALARM.to_string())]);
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Rtn, T0 + 2_000)]);
    assert_eq!(h.server.journal().alarm(&path("zone_1.temp"), "high").unwrap().lifecycle(), Lifecycle::UnackRtn);
    assert!(h.store.written.lock().unwrap().is_empty());
}

#[test]
fn req_his_020_nothing_is_acknowledged_when_the_start_of_the_gap_cannot_be_stored() {
    let mut h = Harness::in_memory();
    h.store.fail_with(Some(full()));
    *h.store.fail_open_gaps.lock().unwrap() = Some(full());
    let batch = h.deliver("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    assert!(matches!(h.server.ingest(&batch), Err(IntakeError::Store(_))));
    assert!(h.acks("edge_1").is_empty());
}

#[test]
fn req_his_018_019_history_resumes_with_a_gap_over_what_was_not_stored_and_the_alarm_returns() {
    let mut h = Harness::in_memory();
    h.server.tick().unwrap();
    h.store.written.lock().unwrap().clear();
    h.clock.advance(ms(1_000));
    h.store.fail_with(Some(full()));
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0 - 500)]);
    h.clock.advance(ms(4_000));
    h.ingest("edge_2", vec![sample("zone_2.temp", 20.0, T0 + 6_000)]);
    assert!(historian_full_alarm_active(&h));
    h.store.fail_with(None);
    h.clock.advance(ms(5_000));
    h.ingest("edge_1", vec![sample("zone_1.temp", 31.0, T0 + 10_000)]);
    let written = h.store.written.lock().unwrap().clone();
    let gaps: Vec<_> = written.iter().filter_map(|m| if let DataMessage::Gap(g) = m { Some(g.clone()) } else { None }).collect();
    let expected = |edge: &str, zone: &str| gap(edge, &["_iron", zone], T0 - 500, T0 + 9_999, false);
    assert_eq!(gaps.into_iter().map(DataMessage::Gap).collect::<Vec<_>>(), [expected("edge_1", "zone_1"), expected("edge_2", "zone_2")]);
    assert!(written.iter().any(|m| matches!(m, DataMessage::Sample(s) if s.tag == "zone_1.temp" && s.ts == at(T0 + 10_000))));
    assert!(!h.server.history_full());
    h.store.written.lock().unwrap().clear();
    h.clock.advance(ms(1_000));
    h.server.tick().unwrap();
    assert!(!historian_full_alarm_active(&h));
    assert_eq!(h.server.current(HISTORIAN_FULL).unwrap().value, Some(Value::Bool(false)));
    assert!(!h.store.written.lock().unwrap().iter().any(|m| matches!(m, DataMessage::Gap(_))), "the gap is stored once");
}

#[test]
fn req_his_017_019_a_full_store_neither_skips_the_other_stores_nor_gives_them_a_gap() {
    let mut h = Harness::in_memory();
    let other = MemoryStore::default();
    h.server.add_store(Box::new(other.clone())).unwrap();
    h.store.fail_with(Some(full()));
    h.ingest("edge_1", vec![sample("zone_1.temp", 30.0, T0)]);
    assert!(h.server.history_full());
    assert!(other.written.lock().unwrap().iter().any(|m| matches!(m, DataMessage::Sample(s) if s.tag == "zone_1.temp")));
    h.store.fail_with(None);
    h.clock.advance(ms(1_000));
    h.ingest("edge_1", vec![sample("zone_1.temp", 31.0, T0 + 1_000)]);
    assert!(h.store.written.lock().unwrap().iter().any(|m| matches!(m, DataMessage::Gap(_))));
    assert!(!other.written.lock().unwrap().iter().any(|m| matches!(m, DataMessage::Gap(_))), "the store that kept the data gets no gap");
}
