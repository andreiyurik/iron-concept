mod common;

use common::*;
use iron_domain::alarm_state::{Action, Change, Lifecycle, Refusal};
use iron_domain::auth::Role;
use iron_domain::transport::AlarmTransition::{Active, Rtn};
use iron_server::{ActError, AlarmJournal, Record};

fn state(h: &Harness, tag: &str, name: &str) -> Lifecycle {
    h.server.journal().alarm(&path(tag), name).unwrap().lifecycle()
}

fn kinds(h: &Harness) -> Vec<String> {
    h.recorder
        .take()
        .into_iter()
        .map(|(e, _, _)| match e.record {
            Record::Alarm { change, .. } => change.kind().to_string(),
            Record::EventsLost { .. } => "events_lost".into(),
            Record::Flood { started, .. } => if started { "flood_started" } else { "flood_ended" }.into(),
        })
        .collect()
}

#[test]
fn req_alm_010_021_trn_003_dedup_and_state_survive_a_restart() {
    let dir = TempDir::new("server");
    let project = project();
    {
        let mut h = Harness::new(&project, AlarmJournal::open(&dir.join(DB), &project).unwrap());
        h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0)]);
        h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0)]);
        assert_eq!(h.server.journal().counts().duplicates, 1);
        h.server.act(&path("zone_1.temp"), "high", &Action::Acknowledge, &actor("ana", Role::Operator)).unwrap();
        h.server
            .act(
                &path("zone_1.temp"),
                "high",
                &Action::Shelve { duration: ms(3_600_000), reason: "sensor swap".into() },
                &actor("ana", Role::Operator),
            )
            .unwrap();
        assert_eq!(state(&h, "zone_1.temp", "high"), Lifecycle::AckActive);
    }
    let mut h = Harness::new(&project, AlarmJournal::open(&dir.join(DB), &project).unwrap());
    let view = h.server.journal().alarm(&common::path("zone_1.temp"), "high").unwrap();
    assert_eq!(view.lifecycle(), Lifecycle::AckActive);
    assert_eq!(view.state.shelved_until, Some(at(T0 + 3_600_000)));
    let before = h.server.journal().entries(0, 100).unwrap();
    assert_eq!(before.len(), 3);
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0)]);
    assert_eq!(state(&h, "zone_1.temp", "high"), Lifecycle::AckActive, "a replayed event after a restart changes nothing");
    assert_eq!(h.server.journal().entries(0, 100).unwrap().len(), 3);
    assert_eq!(h.server.journal().counts().duplicates, 1);
}

#[test]
fn req_alm_013_016_entries_carry_the_event_and_who_acted() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0 - 5)]);
    h.server.act(&path("zone_1.temp"), "high", &Action::Acknowledge, &actor("ana", Role::Operator)).unwrap();
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Rtn, T0 - 10)]);
    let entries = h.server.journal().entries(0, 10).unwrap();
    let records: Vec<Record> = entries.iter().map(|e| e.record.clone()).collect();
    let alarm_record = |change: Change, actor: Option<iron_domain::auth::Actor>, state: Lifecycle| Record::Alarm {
        tag: path("zone_1.temp"),
        alarm: "high".into(),
        change,
        actor,
        reason: None,
        state,
    };
    assert_eq!(
        records,
        vec![
            alarm_record(Change::Event { transition: Active, ts: at(T0 - 5), late: false }, None, Lifecycle::UnackActive),
            alarm_record(Change::Acknowledged, Some(actor("ana", Role::Operator)), Lifecycle::AckActive),
            alarm_record(Change::Event { transition: Rtn, ts: at(T0 - 10), late: true }, None, Lifecycle::AckActive),
        ]
    );
    assert!(entries.iter().all(|e| e.at == at(T0)));
    assert!(entries.windows(2).all(|w| w[0].seq < w[1].seq));
    let refused = h.server.act(&path("zone_1.temp"), "high", &Action::Acknowledge, &actor("ana", Role::Operator));
    assert_eq!(refused, Err(ActError::Refused(Refusal::NotUnacknowledged)));
    assert_eq!(h.server.journal().entries(0, 10).unwrap().len(), 3, "a refusal adds no entry");
    let unknown = h.server.act(&path("zone_1.temp"), "nope", &Action::Acknowledge, &actor("ana", Role::Operator));
    assert_eq!(unknown, Err(ActError::UnknownAlarm));
}

#[test]
fn req_alm_014_events_for_unknown_alarms_are_counted_and_ignored() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![alarm("zone_1.temp", "low", Active, T0), alarm("zone_1.ghost", "high", Active, T0)]);
    assert_eq!(h.server.journal().counts().unknown_events, 2);
    assert!(h.server.journal().entries(0, 10).unwrap().is_empty());
    assert!(h.acks("edge_1").len() == 2, "ignored by the journal, still accepted");
}

#[test]
fn req_alm_015_lost_alarm_events_are_journaled_once_and_annunciated() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![gap("edge_1", &["zone_1"], T0 - 100, T0 - 50, true), gap("edge_1", &["zone_1"], T0 - 40, T0 - 30, false)]);
    h.ingest("edge_1", vec![gap("edge_1", &["zone_1"], T0 - 100, T0 - 50, true)]);
    let notified = h.recorder.take();
    assert_eq!(notified.len(), 1);
    let (entry, view, _) = &notified[0];
    assert!(entry.annunciate);
    assert!(view.is_none());
    assert_eq!(
        entry.record,
        Record::EventsLost { edge: edge_id("edge_1"), areas: vec![area("zone_1")], from: at(T0 - 100), to: at(T0 - 50) }
    );
}

#[test]
fn req_alm_017_a_shelve_expires_at_its_expiry_on_the_next_tick() {
    let mut h = Harness::in_memory();
    h.server
        .act(
            &path("zone_1.temp"),
            "high",
            &Action::Shelve { duration: ms(60_000), reason: "nuisance".into() },
            &actor("bo", Role::Operator),
        )
        .unwrap();
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0 + 1)]);
    let entries = h.recorder.take();
    assert!(entries.iter().all(|(e, _, _)| !e.annunciate), "shelved: journaled, not annunciated");
    h.clock.advance(ms(59_999));
    h.server.tick().unwrap();
    assert!(h.recorder.take().is_empty());
    h.clock.advance(ms(3_600_000));
    h.server.tick().unwrap();
    let expired = h.recorder.take();
    assert_eq!(expired.len(), 1);
    let (entry, view, _) = &expired[0];
    assert_eq!(entry.at, at(T0 + 60_000));
    assert!(entry.annunciate);
    assert!(matches!(entry.record, Record::Alarm { change: Change::ShelveExpired { at }, .. } if at.epoch_ms() == T0 + 60_000));
    assert_eq!(view.as_ref().unwrap().state.shelved_until, None);
}

#[test]
fn req_alm_002_016_priority_one_cannot_be_shelved_and_roles_are_checked() {
    let h = Harness::in_memory();
    let shelve = Action::Shelve { duration: ms(60_000), reason: "nuisance".into() };
    let refused = h.server.act(&path("zone_1.temp"), "high_high", &shelve, &actor("bo", Role::Admin));
    assert_eq!(refused, Err(ActError::Refused(Refusal::PriorityOne)));
    let refused =
        h.server.act(&path("zone_1.temp"), "high", &Action::RemoveFromService { reason: "work".into() }, &actor("bo", Role::Operator));
    assert_eq!(refused, Err(ActError::Refused(Refusal::Role { needed: Role::Engineer })));
    h.server
        .act(&path("zone_1.temp"), "high_high", &Action::RemoveFromService { reason: "work".into() }, &actor("cy", Role::Engineer))
        .unwrap();
    assert!(h.server.journal().alarm(&common::path("zone_1.temp"), "high_high").unwrap().state.out_of_service);
}

#[test]
fn req_alm_018_suppression_is_evaluated_from_current_tags_and_fails_toward_annunciation() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![flag("zone_1.pump_running", false, T0), sample("zone_1.flow", 0.0, T0)]);
    assert!(h.server.journal().alarm(&common::path("zone_1.flow"), "low").unwrap().state.suppressed);
    assert_eq!(kinds(&h), vec!["suppressed"]);
    h.ingest("edge_1", vec![alarm("zone_1.flow", "low", Active, T0 + 1)]);
    let notified = h.recorder.take();
    assert!(!notified[0].0.annunciate);
    h.ingest("edge_1", vec![bad("zone_1.pump_running", T0 + 2)]);
    let notified = h.recorder.take();
    assert_eq!(notified.len(), 1);
    assert!(notified[0].0.annunciate, "an unreadable pump state cannot silence the alarm");
    assert!(matches!(notified[0].0.record, Record::Alarm { change: Change::Unsuppressed, .. }));
}

#[test]
fn req_alm_018_after_a_restart_a_suppressed_alarm_stays_so_until_its_tag_is_read() {
    let dir = TempDir::new("server");
    let project = project();
    {
        let mut h = Harness::new(&project, AlarmJournal::open(&dir.join(DB), &project).unwrap());
        h.ingest("edge_1", vec![flag("zone_1.pump_running", false, T0)]);
        assert!(h.server.journal().alarm(&common::path("zone_1.flow"), "low").unwrap().state.suppressed);
    }
    let mut h = Harness::new(&project, AlarmJournal::open(&dir.join(DB), &project).unwrap());
    h.server.tick().unwrap();
    assert_eq!(kinds(&h), Vec::<String>::new());
    h.ingest("edge_1", vec![flag("zone_1.pump_running", false, T0 + 5), sample("zone_1.flow", 0.0, T0 + 5)]);
    assert_eq!(kinds(&h), Vec::<String>::new());
    h.ingest("edge_1", vec![flag("zone_1.pump_running", true, T0 + 6)]);
    assert_eq!(kinds(&h), vec!["unsuppressed"]);
}

const STARTER_ALARM: &str = r#"
zone_1:
  running:
    source: modbus://plc/discrete/0
    type: bool
  current:
    source: modbus://plc/input/0
    type: float32
    range: [0, 50]
    alarms:
      low: { limit: 3, priority: 2, on_delay: 10s, suppressed_when: "zone_1.running == false", message: "Motor current low while running" }
"#;

fn annunciated(h: &Harness) -> usize {
    h.recorder.take().iter().filter(|(entry, _, _)| entry.annunciate).count()
}

#[test]
fn req_alm_018_023_a_motor_start_announces_nothing_a_dry_run_does_every_time_and_a_dead_controller_does_not() {
    let project = project_of(STARTER_ALARM);
    let dir = TempDir::new("server");
    let open = || Harness::new(&project, AlarmJournal::open(&dir.join(DB), &project).unwrap());
    let mut h = open();
    let seconds = |h: &Harness, n: usize| {
        for _ in 0..n {
            h.clock.advance(ms(1_000));
            h.server.tick().unwrap();
        }
    };
    h.ingest("edge_1", vec![flag("zone_1.running", false, T0), sample("zone_1.current", 0.0, T0)]);
    seconds(&h, 10);
    h.ingest("edge_1", vec![alarm("zone_1.current", "low", Active, T0 + 10_000)]);
    drop(h);
    let mut h = open();
    h.clock.advance(ms(20_000));
    h.ingest("edge_1", vec![flag("zone_1.running", false, T0 + 20_000), sample("zone_1.current", 0.0, T0 + 20_000)]);
    h.ingest("edge_1", vec![flag("zone_1.running", true, T0 + 20_001)]);
    seconds(&h, 2);
    h.ingest("edge_1", vec![sample("zone_1.current", 9.0, T0 + 22_000), alarm("zone_1.current", "low", Rtn, T0 + 22_000)]);
    seconds(&h, 30);
    assert_eq!((annunciated(&h), state(&h, "zone_1.current", "low")), (0, Lifecycle::Normal), "a normal start, also after a restart");

    h.ingest("edge_1", vec![flag("zone_1.running", false, T0 + 60_000), sample("zone_1.current", 0.0, T0 + 60_000)]);
    h.ingest(
        "edge_1",
        vec![alarm("zone_1.current", "low", Active, T0 + 70_000), bad("zone_1.running", T0 + 71_000), bad("zone_1.current", T0 + 71_000)],
    );
    seconds(&h, 60);
    assert_eq!(annunciated(&h), 0, "the controller died while the pump stood");

    for start in [130_000, 170_000] {
        h.ingest("edge_1", vec![flag("zone_1.running", false, T0 + start), sample("zone_1.current", 0.0, T0 + start)]);
        h.ingest("edge_1", vec![flag("zone_1.running", true, T0 + start + 1)]);
        seconds(&h, 9);
        assert_eq!(annunciated(&h), 0, "the on_delay has not passed");
        seconds(&h, 2);
        assert_eq!((annunciated(&h), state(&h, "zone_1.current", "low")), (1, Lifecycle::UnackActive));
        h.server.act(&path("zone_1.current"), "low", &Action::Acknowledge, &actor("ana", Role::Operator)).unwrap();
    }
}

#[test]
fn req_alm_019_020_hooks_receive_every_committed_entry_in_order_with_the_alarm() {
    let mut h = Harness::in_memory();
    h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0), alarm("zone_1.temp", "high", Rtn, T0 + 1)]);
    h.server.act(&path("zone_1.temp"), "high", &Action::Acknowledge, &actor("ana", Role::Operator)).unwrap();
    let notified = h.recorder.take();
    let committed = h.server.journal().entries(0, 10).unwrap();
    assert_eq!(notified.iter().map(|(e, _, _)| e.clone()).collect::<Vec<_>>(), committed);
    assert_eq!(notified.iter().map(|(e, _, _)| e.annunciate).collect::<Vec<_>>(), vec![true, false, false]);
    let view = notified[0].1.as_ref().unwrap();
    assert_eq!(view.info.priority, 2);
    assert_eq!(view.info.message, "Zone 1 hot");
    assert_eq!(view.info.operator_action.as_deref(), Some("Open the vent by hand"));
    assert!(notified.iter().all(|(_, _, value)| value.is_none()), "no sample yet, so no value");

    h.ingest("edge_1", vec![sample("zone_1.temp", 41.5, T0 + 10), alarm("zone_1.temp", "high", Active, T0 + 10)]);
    let notified = h.recorder.take();
    let value = notified[0].2.expect("the tag's current state comes with the entry");
    assert_eq!(value.value, Some(iron_domain::Value::Number(41.5)));
    assert_eq!(value.ts, at(T0 + 10));
}

#[test]
fn req_alm_022_an_area_in_flood_is_journaled_and_published() {
    let mut h = Harness::in_memory();
    let sub = h.server.subscribe(iron_server::Interest { tags: Default::default(), alarms: true });
    while sub.try_next().is_some() {}
    for i in 0..6 {
        h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0 + 2 * i), alarm("zone_1.temp", "high", Rtn, T0 + 2 * i + 1)]);
    }
    assert!(!h.server.journal().in_flood(&area("zone_1")));
    for i in 6..11 {
        h.ingest("edge_1", vec![alarm("zone_1.temp", "high", Active, T0 + 2 * i)]);
    }
    assert!(h.server.journal().in_flood(&area("zone_1")));
    assert_eq!(kinds(&h).iter().filter(|k| *k == "flood_started").count(), 1);
    let updates: Vec<_> = std::iter::from_fn(|| sub.try_next()).collect();
    assert!(updates.iter().any(|d| d.update == iron_server::Update::Flood { area: area("zone_1"), in_flood: true }));
    h.clock.advance(ms(600_001));
    h.server.tick().unwrap();
    assert!(!h.server.journal().in_flood(&area("zone_1")));
    assert_eq!(kinds(&h), vec!["flood_ended"]);
}

#[test]
fn req_alm_021_a_journal_write_waits_for_another_writer_instead_of_failing() {
    let dir = TempDir::new("server");
    let project = project();
    let mut journal = AlarmJournal::open(&dir.join(DB), &project).unwrap();
    let holder = rusqlite::Connection::open(dir.join(DB)).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE; INSERT INTO alarms VALUES ('zone_9.x', 'high', 0, NULL, 0, NULL, 0, 0, 0);").unwrap();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        holder.execute_batch("COMMIT").unwrap();
    });
    let entries = journal.apply(&[alarm("zone_1.temp", "high", Active, T0)], &[], at(T0));
    releaser.join().unwrap();
    assert_eq!(entries.map(|e| e.len()), Ok(1));
}
