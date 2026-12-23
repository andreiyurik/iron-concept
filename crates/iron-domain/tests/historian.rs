use iron_domain::history::{in_force_for, lapses_at, Bucket, History, InForce, Item, Keep, Lost, Retention, Stored, Width, DAY};
use iron_domain::path::TagPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::Quality;

fn t(ms: i64) -> Timestamp {
    Timestamp::from_epoch_ms(ms)
}

fn ms(n: i64) -> Millis {
    Millis::from_ms(n)
}

fn at(j: &J) -> Timestamp {
    t(j.as_i64().unwrap())
}

fn path(text: &str) -> TagPath {
    TagPath::parse(text).unwrap()
}
use iron_testkit::repo::vector;
use serde_json::Value as J;

fn quality(j: &J) -> Quality {
    match j.as_str() {
        None | Some("GOOD") => Quality::Good,
        Some("UNCERTAIN") => Quality::Uncertain,
        Some("BAD") => Quality::Bad,
        Some(other) => panic!("unknown quality {other}"),
    }
}

fn stored(case: &J) -> Vec<Stored> {
    let mut out: Vec<Stored> = Vec::new();
    for s in case["samples"].as_array().unwrap() {
        let ts = at(&s["ts"]);
        if out.iter().any(|o| o.ts == ts) {
            continue;
        }
        out.push(Stored::normalized(ts, s["value"].as_f64(), quality(&s["quality"]), s["clock_suspect"].as_bool().unwrap_or(false)));
    }
    out.sort_by_key(|s| s.ts);
    out
}

fn gaps(case: &J) -> Vec<Lost> {
    case["gaps"].as_array().map_or_else(Vec::new, |g| g.iter().map(|g| Lost { from: at(&g["from"]), to: at(&g["to"]) }).collect())
}

fn limit(case: &J) -> Millis {
    ms(case["in_force_for"].as_i64().unwrap_or(3_600_000))
}

fn expected_item(j: &J) -> Item {
    if let Some(lapsed) = j["lapsed"].as_i64() {
        return Item::Lapsed(t(lapsed));
    }
    if let Some(g) = j["gap"].as_array() {
        return Item::Gap(Lost { from: at(&g[0]), to: at(&g[1]) });
    }
    Item::Value {
        sample: Stored {
            ts: at(&j["ts"]),
            value: j["value"].as_f64(),
            quality: quality(&j["quality"]),
            clock_suspect: j["clock_suspect"].as_bool().unwrap_or(false),
        },
        carried: j["carried"].as_bool().unwrap_or(false),
    }
}

fn expected_bucket(j: &J) -> Bucket {
    Bucket {
        start: at(&j["start"]),
        covered: ms(j["covered"].as_i64().unwrap()),
        avg: j["avg"].as_f64(),
        min: j["min"].as_f64(),
        max: j["max"].as_f64(),
        last: j["last"].as_f64(),
        count: j["count"].as_u64().unwrap(),
        quality: quality(&j["quality"]),
    }
}

fn same_number(got: Option<f64>, want: Option<f64>) -> bool {
    match (got, want) {
        (Some(g), Some(w)) => (g - w).abs() <= 1e-6,
        (None, None) => true,
        _ => false,
    }
}

fn same_bucket(got: &Bucket, want: &Bucket) -> bool {
    got.start == want.start
        && got.covered == want.covered
        && got.count == want.count
        && got.quality == want.quality
        && [(got.avg, want.avg), (got.min, want.min), (got.max, want.max), (got.last, want.last)]
            .into_iter()
            .all(|(g, w)| same_number(g, w))
}

#[test]
fn req_his_001_003_005_006_009_010_raw_queries_follow_the_vectors() {
    let doc = vector("historian.yaml");
    let cases = doc["raw"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let q = &case["query"];
        let (samples, gaps) = (stored(case), gaps(case));
        let history = History { samples: &samples, gaps: &gaps, in_force_for: limit(case) };
        let got = history.raw(at(&q["from"]), at(&q["to"]));
        let want: Vec<Item> = case["expect"].as_array().unwrap().iter().map(expected_item).collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_his_001_004_011_aggregates_follow_the_vectors() {
    let doc = vector("historian.yaml");
    let cases = doc["aggregates"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let q = &case["query"];
        let width = Width::parse(q["width"].as_str().unwrap()).unwrap();
        let (samples, gaps) = (stored(case), gaps(case));
        let history = History { samples: &samples, gaps: &gaps, in_force_for: limit(case) };
        let got = history.buckets(at(&q["from"]), at(&q["to"]), width);
        let want: Vec<Bucket> = case["expect"].as_array().unwrap().iter().map(expected_bucket).collect();
        assert_eq!(got.len(), want.len(), "{name}: {got:?}");
        for (g, w) in got.iter().zip(&want) {
            assert!(same_bucket(g, w), "{name}: got {g:?}, want {w:?}");
        }
    }
}

#[test]
fn req_his_006_a_non_finite_number_is_stored_as_bad_with_no_value() {
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let s = Stored::normalized(t(5), Some(v), Quality::Good, false);
        assert_eq!((s.value, s.quality), (None, Quality::Bad));
    }
    let s = Stored::normalized(t(5), Some(1.5), Quality::Uncertain, true);
    assert_eq!((s.value, s.quality, s.clock_suspect), (Some(1.5), Quality::Uncertain, true));
}

#[test]
fn req_his_011_buckets_are_aligned_to_the_epoch_including_before_it() {
    assert_eq!(Width::OneMinute.floor(t(-1)), t(-60_000));
    assert_eq!(Width::OneMinute.ceil(t(-1)), t(0));
    assert_eq!(Width::OneDay.floor(t(DAY.as_ms() + 5)), t(DAY.as_ms()));
    let samples = [Stored::normalized(t(-30_000), Some(3.0), Quality::Good, false)];
    let got = History { samples: &samples, gaps: &[], in_force_for: DAY }.buckets(t(-60_000), t(0), Width::OneMinute);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].start, got[0].covered, got[0].count), (t(-60_000), ms(30_000), 1));
}

#[test]
fn req_his_011_a_long_held_value_spans_every_bucket_it_covers() {
    let day = t(DAY.as_ms());
    let samples = [Stored::normalized(t(0), Some(1.0), Quality::Good, false), Stored::normalized(day, Some(2.0), Quality::Good, false)];
    let got = History { samples: &samples, gaps: &[], in_force_for: DAY.saturating_mul(2) }.buckets(t(0), day, Width::OneHour);
    assert_eq!(got.len(), 24);
    assert!(got.iter().all(|b| b.covered == Millis::from_hours(1) && b.avg == Some(1.0) && b.quality == Quality::Good));
    assert_eq!(got[0].count, 1);
    assert!(got[1..].iter().all(|b| b.count == 0));
}

#[test]
fn req_his_013_014_retention_defaults_and_checks() {
    let r = Retention::default();
    assert_eq!(r.raw, Keep::For(Millis::from_days(90)));
    assert_eq!(r.aggregates_1m, Keep::For(Millis::from_days(90)));
    assert_eq!(r.aggregates_5m, Keep::For(Millis::from_days(365)));
    assert_eq!(r.aggregates_1h, Keep::For(Millis::from_days(1825)));
    assert_eq!(r.aggregates_1d, Keep::Forever);
    assert!(r.raw_outlives_widest_bucket());
    assert!(r.shorter_than_finer().is_empty());
    assert_eq!(Keep::parse("forever"), Some(Keep::Forever));
    assert_eq!(Keep::parse("730d"), Some(Keep::For(Millis::from_days(730))));
    assert_eq!(Keep::parse("2y"), None);
    let mut short = r;
    assert!(short.set("raw", Keep::For(DAY.saturating_sub(Millis::ONE))));
    assert!(!short.raw_outlives_widest_bucket());
    assert!(short.set("aggregates_5m", Keep::For(DAY)));
    assert_eq!(short.shorter_than_finer(), vec![(Width::FiveMinutes, Width::OneMinute)]);
    let mut skip = Retention::default();
    assert!(skip.set("aggregates_1h", Keep::For(Millis::from_days(800))));
    assert!(skip.set("aggregates_1d", Keep::For(Millis::from_days(740))));
    assert!(skip.set("aggregates_5m", Keep::For(Millis::from_days(740))));
    assert_eq!(skip.shorter_than_finer(), vec![(Width::OneDay, Width::OneHour)]);
    let mut far = Retention::default();
    assert!(far.set("aggregates_1m", Keep::For(Millis::from_days(3000))));
    assert!(far.set("aggregates_5m", Keep::Forever));
    assert!(far.set("aggregates_1h", Keep::Forever));
    assert!(far.set("aggregates_1d", Keep::For(Millis::from_days(2000))));
    assert_eq!(far.shorter_than_finer(), vec![(Width::OneDay, Width::OneMinute)]);
    assert!(!short.set("compression", Keep::Forever));
}

#[test]
fn req_his_011_alignment_saturates_at_the_ends_of_time() {
    for w in Width::ALL {
        assert!(w.floor(Timestamp::MIN).saturating_since(Timestamp::MIN) < w.span());
        assert_eq!(w.floor(Timestamp::MIN).rem_euclid(w.span()), Millis::ZERO);
        assert!(Timestamp::MAX.saturating_since(w.floor(Timestamp::MAX)) < w.span());
        assert_eq!(w.ceil(Timestamp::MAX), w.floor(Timestamp::MAX));
    }
    let samples = [Stored::normalized(t(0), Some(1.0), Quality::Good, false)];
    let history = History { samples: &samples, gaps: &[], in_force_for: ms(60_000) };
    assert_eq!(history.buckets(Timestamp::MIN, Timestamp::MAX, Width::OneMinute).len(), 1);
    assert_eq!(history.raw(Timestamp::MIN, Timestamp::MAX).len(), 2);
}

#[test]
fn req_his_009_a_value_is_in_force_for_twice_the_larger_of_heartbeat_and_scan_rate() {
    assert_eq!(in_force_for(ms(60_000), ms(1_000)), ms(120_000));
    assert_eq!(in_force_for(ms(60_000), ms(300_000)), ms(600_000));
    let defaults = InForce::default();
    assert_eq!(defaults.for_tag(&path("a.x")), ms(120_000));
    let samples = [Stored::normalized(t(0), Some(1.0), Quality::Good, false)];
    let history = History { samples: &samples, gaps: &[], in_force_for: ms(120_000) };
    assert!(history.in_force(t(119_999)).is_some());
    assert!(history.in_force(t(120_000)).is_none());
}

#[test]
fn req_his_009_eng_013_one_lapse_rule_for_history_and_the_live_view() {
    let zero = InForce { default: Millis::ZERO, tags: [(path("a.x"), Millis::ZERO)].into_iter().collect() };
    let samples = [Stored::normalized(t(10), Some(1.0), Quality::Good, false)];
    let history = History { samples: &samples, gaps: &[], in_force_for: Millis::ZERO };
    for when in [t(10), t(11)] {
        assert_eq!(zero.lapsed(&path("a.x"), t(10), when), history.in_force(when).is_none(), "at {when:?}");
        assert_eq!(zero.lapsed(&path("a.y"), t(10), when), when >= lapses_at(t(10), Millis::ZERO), "at {when:?}");
    }
    assert!(!zero.lapsed(&path("a.x"), t(10), t(10)), "a period is never shorter than 1ms");
    assert!(zero.lapsed(&path("a.x"), t(10), t(11)));
}
