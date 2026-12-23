mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::{areas, at, edge_id, ms, project, run_for, site, start_edge, Options, PausedClock, Server, Site, TempDir, EDGE, T0};
use iron_domain::time::Timestamp;
use iron_domain::transport::{DataMessage, GapMarker, SampleMessage};
use iron_domain::Value;
use iron_edge::store::Store;
use iron_edge::{BufferStore, ConnectionPlan, EdgeConfig, Plan, Stopped};
use iron_transport::{Clock, Lane};

const ZONE: &str = r#"
zone:
  level:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
  fast:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
    scan_rate: 250ms
"#;

fn configure(path: &Path, capacity: usize) -> impl Fn(&mut EdgeConfig) + 'static {
    let path = path.to_path_buf();
    move |c: &mut EdgeConfig| {
        c.reconnect_initial = Duration::from_millis(100);
        c.reconnect_cap = Duration::from_millis(400);
        c.buffer_path = Some(path.clone());
        c.buffer_sync = ms(1_000);
        c.buffer_capacity = capacity;
    }
}

fn config(path: &Path, capacity: usize) -> EdgeConfig {
    let mut config = EdgeConfig::new(&edge_id(), areas(&["zone".to_string()]), "h");
    configure(path, capacity)(&mut config);
    config
}

fn persistent_site(path: &Path, capacity: usize) -> Site {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(configure(path, capacity));
    site(&project(&[("config/tags/zone.yaml", ZONE)]), options)
}

fn system(server: &Server, name: &str) -> Vec<Option<Value>> {
    server.samples(&format!("_iron.{EDGE}.buffer.{name}")).into_iter().map(|(_, v, _)| v).collect()
}

fn the_gap(server: &Server) -> (Lane, GapMarker) {
    let gaps = server.gaps();
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    gaps[0].clone()
}

fn samples_of(server: &Server, tag: &str, session: Option<u64>) -> Vec<(u64, Lane, SampleMessage)> {
    server
        .received()
        .into_iter()
        .filter(|r| session.is_none_or(|s| r.session == s))
        .filter_map(|r| match r.message {
            DataMessage::Sample(s) if s.tag.as_str() == tag => Some((r.session, r.lane, s)),
            _ => None,
        })
        .collect()
}

fn assert_identity_means_content(server: &Server) {
    let mut seen: BTreeMap<(String, i64), SampleMessage> = BTreeMap::new();
    for r in server.received() {
        if let DataMessage::Sample(s) = r.message {
            if let Some(first) = seen.get(&(s.tag.to_string(), s.ts.epoch_ms())) {
                assert_eq!(first, &s, "two samples with one identity must be the same sample");
            } else {
                seen.insert((s.tag.to_string(), s.ts.epoch_ms()), s);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn req_edg_021_031_032_a_restart_replays_messages_in_flight_with_their_identities_and_marks_the_downtime() {
    let dir = TempDir::new("restart");
    let path = dir.join("buffer.db");
    let project = project(&[("config/tags/zone.yaml", ZONE)]);
    let Site { server, switch, edge, clock, .. } = persistent_site(&path, 1_000);
    run_for(2_500).await;
    let first_session = server.received()[0].session;
    server.set_acking(false);
    run_for(2_000).await;
    edge.shutdown().await;
    let stopped_at = T0 + 4_500;
    let unacknowledged: Vec<SampleMessage> = samples_of(&server, "zone.level", Some(first_session))
        .into_iter()
        .filter(|(_, _, s)| s.ts.epoch_ms() > T0 + 2_500)
        .map(|(_, _, s)| s)
        .collect();
    assert_eq!(unacknowledged.iter().map(|s| s.ts.epoch_ms() - T0).collect::<Vec<_>>(), [3_000, 4_000]);
    run_for(3_000).await;
    server.set_acking(true);
    let restarted_at = T0 + 7_500;
    let edge = start_edge(&project, config(&path, 1_000), &switch, clock.clone());
    run_for(2_500).await;
    let replayed: Vec<SampleMessage> = samples_of(&server, "zone.level", None)
        .into_iter()
        .filter(|(session, lane, s)| *session != first_session && *lane == Lane::Replay && s.ts.epoch_ms() < stopped_at)
        .map(|(_, _, s)| s)
        .collect();
    assert_eq!(replayed, unacknowledged, "every unacknowledged message comes back once, unchanged");
    assert_identity_means_content(&server);
    let (lane, gap) = the_gap(&server);
    assert_eq!(lane, Lane::Replay);
    assert_eq!(
        gap,
        GapMarker {
            edge: edge_id(),
            areas: areas(&["zone".to_string()]),
            from: at(stopped_at + 1),
            to: at(restarted_at),
            alarm_events_lost: false
        }
    );
    assert_eq!(system(&server, "persistent").last(), Some(&Some(Value::Bool(true))));
    edge.kill().await;
}

#[tokio::test(start_paused = true)]
async fn req_edg_030_a_commit_vouches_only_for_the_time_before_the_one_before_it() {
    let dir = TempDir::new("vouches");
    let path = dir.join("buffer.db");
    let site = persistent_site(&path, 1_000);
    run_for(3_500).await;
    site.edge.kill().await;
    let recovered = Store::open(&path, at(T0 + 10_000)).unwrap().recovered;
    assert_eq!((recovered.covered_until, recovered.clean), (Some(at(T0 + 2_000)), false), "the last batch was cut at 3000");
}

#[tokio::test(start_paused = true)]
async fn req_edg_030_032_a_power_cut_loses_at_most_one_sync_interval_and_its_gap_starts_one_commit_earlier() {
    let dir = TempDir::new("power-cut");
    let path = dir.join("buffer.db");
    let project = project(&[("config/tags/zone.yaml", ZONE)]);
    let Site { server, switch, edge, clock, .. } = persistent_site(&path, 1_000);
    run_for(500).await;
    switch.cut();
    run_for(4_100).await;
    edge.kill().await;
    let cut_at = 4_600;
    run_for(3_000).await;
    switch.restore();
    let restarted_at = T0 + 7_600;
    let edge = start_edge(&project, config(&path, 1_000), &switch, clock.clone());
    run_for(3_000).await;
    let (_, gap) = the_gap(&server);
    assert_eq!((gap.areas.clone(), gap.to, gap.alarm_events_lost), (areas(&["zone".to_string()]), at(restarted_at), true));
    let covered = gap.from.epoch_ms() - 1 - T0;
    let committed = covered + 1_000;
    assert!((cut_at - 1_000..cut_at).contains(&committed), "the loss window {committed}..{cut_at} exceeds one sync interval");
    let received: Vec<i64> = samples_of(&server, "zone.fast", None).into_iter().map(|(_, _, s)| s.ts.epoch_ms() - T0).collect();
    let produced: Vec<i64> = (0..).map(|k| k * 250).take_while(|t| *t < cut_at).collect();
    let durable: Vec<i64> = produced.iter().copied().filter(|t| *t <= committed).collect();
    let lost: Vec<i64> = produced.iter().copied().filter(|t| *t > committed).collect();
    assert!(durable.iter().all(|t| received.contains(t)), "durable {durable:?} not all replayed: {received:?}");
    assert!(!lost.is_empty() && lost.iter().all(|t| !received.contains(t)), "lost {lost:?} vs received {received:?}");
    assert!(lost.iter().all(|t| (gap.from.epoch_ms() - T0..=gap.to.epoch_ms() - T0).contains(t)), "{lost:?} outside {gap:?}");
    assert_identity_means_content(&server);
    edge.kill().await;
}

fn quarantined_files(dir: &TempDir) -> Vec<String> {
    dir.names().into_iter().filter(|n| n.starts_with("buffer.db.quarantined-")).collect()
}

#[tokio::test(start_paused = true)]
async fn req_edg_033_a_corrupt_store_is_quarantined_and_acquisition_goes_on() {
    let dir = TempDir::new("corrupt");
    let path = dir.join("buffer.db");
    let garbage: Vec<u8> = b"this is not a database ".iter().copied().cycle().take(8_192).collect();
    std::fs::write(&path, &garbage).unwrap();
    let site = persistent_site(&path, 1_000);
    run_for(2_500).await;
    let quarantined = quarantined_files(&dir);
    assert_eq!(quarantined, [format!("buffer.db.quarantined-{T0}")]);
    assert_eq!(std::fs::read(dir.join(&quarantined[0])).unwrap(), garbage, "the quarantined file is kept as it was");
    assert_eq!(site.server.samples("zone.level").len(), 3, "acquisition goes on");
    assert_eq!(system(&site.server, "quarantined"), [Some(Value::Bool(true))]);
    assert_eq!(system(&site.server, "persistent"), [Some(Value::Bool(true))]);
    assert_eq!(system(&site.server, "unavailable"), [Some(Value::Bool(false))]);
    assert_eq!(site.edge.buffer_store(), &BufferStore::Quarantined(dir.join(&quarantined[0])));
    assert!(site.server.gaps().is_empty(), "no downtime is known for a lost store");
    site.edge.kill().await;
    let reopened = Store::open(&path, at(T0)).unwrap();
    assert!(reopened.quarantined.is_none(), "the fresh store is readable");
}

#[tokio::test(start_paused = true)]
async fn req_edg_033_a_store_that_cannot_be_opened_is_left_alone_and_the_buffer_runs_in_memory() {
    let dir = TempDir::new("unavailable");
    let path: PathBuf = dir.path().to_path_buf();
    let site = persistent_site(&path, 1_000);
    run_for(2_500).await;
    assert!(dir.names().is_empty(), "nothing is created or moved");
    assert_eq!(site.server.samples("zone.level").len(), 3, "acquisition goes on");
    assert_eq!(system(&site.server, "persistent"), [Some(Value::Bool(false))]);
    assert_eq!(system(&site.server, "quarantined"), [Some(Value::Bool(false))]);
    assert_eq!(system(&site.server, "unavailable"), [Some(Value::Bool(true))]);
    assert!(matches!(site.edge.buffer_store(), BufferStore::Unavailable(e) if !e.is_empty()), "{:?}", site.edge.buffer_store());
    site.edge.kill().await;
}

#[tokio::test(start_paused = true)]
async fn req_edg_022_029_the_store_holds_no_more_than_the_capacity_and_keeps_the_gap_of_an_overflow() {
    let dir = TempDir::new("overflow");
    let path = dir.join("buffer.db");
    let site = persistent_site(&path, 5);
    run_for(500).await;
    site.switch.cut();
    run_for(6_000).await;
    site.edge.shutdown().await;
    assert_eq!(dir.names(), ["buffer.db", "buffer.db.lock"], "a closed store leaves no side file of SQLite");
    let opened = Store::open(&path, at(T0 + 10_000)).unwrap();
    assert!(opened.quarantined.is_none());
    let recovered = opened.recovered;
    assert!(recovered.clean, "a shutdown records a clean stop");
    assert_eq!(recovered.covered_until, Some(at(T0 + 6_500)));
    assert_eq!(recovered.image.entries.len(), 5, "{:?}", recovered.image.entries);
    let gap = recovered.image.pending_gap.expect("the overflow's gap marker is stored");
    assert_eq!(gap.areas, ["zone"]);
    assert!(gap.from >= at(T0 + 500) && gap.to <= at(T0 + 6_500), "{gap:?}");
}

#[tokio::test(start_paused = true)]
async fn req_dep_018_an_edge_drain_still_running_at_its_bound_is_reported_as_cut_off() {
    let dir = TempDir::new("cut-off");
    let path = dir.join("buffer.db");
    let site = persistent_site(&path, 1_000);
    run_for(1_500).await;
    assert_eq!(site.edge.run_until(std::future::ready(()), Duration::ZERO).await, Stopped::CutOff, "a zero bound cuts the drain off");
}

struct SlowFirstReading {
    clock: Arc<PausedClock>,
    read: AtomicBool,
}

impl Clock for SlowFirstReading {
    fn now(&self) -> Timestamp {
        if !self.read.swap(true, Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(300));
        }
        self.clock.now()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn req_edg_031_032_nothing_is_acquired_before_the_store_is_open_so_no_fresh_sample_falls_inside_the_downtime_gap() {
    let dir = TempDir::new("acquired-after-open");
    let path = dir.join("buffer.db");
    let project = project(&[("config/tags/zone.yaml", ZONE)]);
    let Site { server, switch, edge, clock, .. } = persistent_site(&path, 1_000);
    run_for(1_500).await;
    edge.shutdown().await;
    run_for(300).await;
    let slow_open = Arc::new(SlowFirstReading { clock, read: AtomicBool::new(false) });
    let config = config(&path, 1_000);
    let plan = Plan::new(&project, &config).unwrap();
    let dial = |m: &ConnectionPlan| -> Box<dyn iron_drivers::Driver> { panic!("no device for {}", m.alias) };
    let edge = iron_edge::start(plan, config, slow_open, dial, switch.clone(), None).unwrap();
    run_for(1_500).await;
    let (_, gap) = the_gap(&server);
    let fresh: Vec<i64> = samples_of(&server, "zone.fast", None)
        .into_iter()
        .map(|(_, _, s)| s.ts.epoch_ms())
        .filter(|ts| *ts >= gap.from.epoch_ms())
        .collect();
    assert!(!fresh.is_empty(), "the restarted edge acquires");
    assert!(
        fresh.iter().all(|ts| *ts >= gap.to.epoch_ms()),
        "a sample acquired by the new run lies inside its downtime gap {gap:?}: {fresh:?}"
    );
    edge.kill().await;
}
