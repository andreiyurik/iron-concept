use iron_domain::history::{buckets, raw, Bucket, Item, Keep, Lost, Retention, Stored, Width, DAY_MS};
use iron_domain::Quality;
use serde_json::Value as J;

fn load() -> J {
    let path = format!("{}/../../conformance/historian.yaml", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    oneyaml::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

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
        let ts = s["ts"].as_i64().unwrap();
        if out.iter().any(|o| o.ts == ts) {
            continue;
        }
        out.push(Stored::normalized(ts, s["value"].as_f64(), quality(&s["quality"]), s["clock_suspect"].as_bool().unwrap_or(false)));
    }
    out.sort_by_key(|s| s.ts);
    out
}

fn gaps(case: &J) -> Vec<Lost> {
    case["gaps"]
        .as_array()
        .map_or_else(Vec::new, |g| g.iter().map(|g| Lost { from: g["from"].as_i64().unwrap(), to: g["to"].as_i64().unwrap() }).collect())
}

fn expected_item(j: &J) -> Item {
    if let Some(g) = j["gap"].as_array() {
        return Item::Gap(Lost { from: g[0].as_i64().unwrap(), to: g[1].as_i64().unwrap() });
    }
    Item::Value {
        sample: Stored {
            ts: j["ts"].as_i64().unwrap(),
            value: j["value"].as_f64(),
            quality: quality(&j["quality"]),
            clock_suspect: j["clock_suspect"].as_bool().unwrap_or(false),
        },
        carried: j["carried"].as_bool().unwrap_or(false),
    }
}

fn expected_bucket(j: &J) -> Bucket {
    Bucket {
        start: j["start"].as_i64().unwrap(),
        covered: j["covered"].as_i64().unwrap(),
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
    let doc = load();
    let cases = doc["raw"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let q = &case["query"];
        let got = raw(&stored(case), &gaps(case), q["from"].as_i64().unwrap(), q["to"].as_i64().unwrap());
        let want: Vec<Item> = case["expect"].as_array().unwrap().iter().map(expected_item).collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_his_001_004_011_aggregates_follow_the_vectors() {
    let doc = load();
    let cases = doc["aggregates"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let q = &case["query"];
        let width = Width::parse(q["width"].as_str().unwrap()).unwrap();
        let got = buckets(&stored(case), &gaps(case), q["from"].as_i64().unwrap(), q["to"].as_i64().unwrap(), width);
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
        let s = Stored::normalized(5, Some(v), Quality::Good, false);
        assert_eq!((s.value, s.quality), (None, Quality::Bad));
    }
    let s = Stored::normalized(5, Some(1.5), Quality::Uncertain, true);
    assert_eq!((s.value, s.quality, s.clock_suspect), (Some(1.5), Quality::Uncertain, true));
}

#[test]
fn req_his_011_buckets_are_aligned_to_the_epoch_including_before_it() {
    assert_eq!(Width::OneMinute.floor(-1), -60_000);
    assert_eq!(Width::OneMinute.ceil(-1), 0);
    assert_eq!(Width::OneDay.floor(DAY_MS + 5), DAY_MS);
    let samples = [Stored::normalized(-30_000, Some(3.0), Quality::Good, false)];
    let got = buckets(&samples, &[], -60_000, 0, Width::OneMinute);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].start, got[0].covered, got[0].count), (-60_000, 30_000, 1));
}

#[test]
fn req_his_011_a_long_held_value_spans_every_bucket_it_covers() {
    let samples = [Stored::normalized(0, Some(1.0), Quality::Good, false), Stored::normalized(DAY_MS, Some(2.0), Quality::Good, false)];
    let got = buckets(&samples, &[], 0, DAY_MS, Width::OneHour);
    assert_eq!(got.len(), 24);
    assert!(got.iter().all(|b| b.covered == 3_600_000 && b.avg == Some(1.0) && b.quality == Quality::Good));
    assert_eq!(got[0].count, 1);
    assert!(got[1..].iter().all(|b| b.count == 0));
}

#[test]
fn req_his_013_014_retention_defaults_and_checks() {
    let r = Retention::default();
    assert_eq!(r.raw, Keep::For(90 * DAY_MS));
    assert_eq!(r.aggregates_1d, Keep::Forever);
    assert!(r.raw_outlives_widest_bucket());
    assert!(r.shorter_than_finer().is_empty());
    assert_eq!(Keep::parse("forever"), Some(Keep::Forever));
    assert_eq!(Keep::parse("730d"), Some(Keep::For(730 * DAY_MS)));
    assert_eq!(Keep::parse("2y"), None);
    let mut short = r;
    assert!(short.set("raw", Keep::For(DAY_MS - 1)));
    assert!(!short.raw_outlives_widest_bucket());
    assert!(short.set("aggregates_5m", Keep::For(DAY_MS)));
    assert_eq!(short.shorter_than_finer(), vec![(Width::FiveMinutes, Width::OneMinute)]);
    assert!(!short.set("compression", Keep::Forever));
}
