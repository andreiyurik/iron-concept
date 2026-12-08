use crate::publish::DEFAULT_PUBLISH_HEARTBEAT_MS;
use crate::Quality;
use std::collections::{BTreeMap, HashMap};

pub const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stored {
    pub ts: i64,
    pub value: Option<f64>,
    pub quality: Quality,
    pub clock_suspect: bool,
}

impl Stored {
    #[must_use]
    pub fn normalized(ts: i64, value: Option<f64>, quality: Quality, clock_suspect: bool) -> Stored {
        match value.filter(|v| v.is_finite()) {
            Some(v) => Stored { ts, value: Some(v), quality, clock_suspect },
            None => Stored { ts, value: None, quality: Quality::Bad, clock_suspect },
        }
    }

    fn usable(&self) -> Option<f64> {
        self.value.filter(|_| self.quality != Quality::Bad)
    }

    fn effective_quality(&self) -> Quality {
        if self.clock_suspect {
            self.quality.worst(Quality::Uncertain)
        } else {
            self.quality
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lost {
    pub from: i64,
    pub to: i64,
}

impl Lost {
    #[must_use]
    pub fn hides(&self, after: i64, at: i64) -> bool {
        self.from <= at && self.to > after
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
    Value { sample: Stored, carried: bool },
    Gap(Lost),
    Lapsed(i64),
}

#[must_use]
pub fn in_force_for(heartbeat_ms: i64, scan_rate_ms: i64) -> i64 {
    heartbeat_ms.max(scan_rate_ms).max(1).saturating_mul(2)
}

#[must_use]
pub fn lapses_at(ts: i64, in_force_ms: i64) -> i64 {
    ts.saturating_add(in_force_ms.max(1))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InForce {
    pub default_ms: i64,
    pub tags: HashMap<String, i64>,
}

impl Default for InForce {
    fn default() -> InForce {
        InForce { default_ms: in_force_for(DEFAULT_PUBLISH_HEARTBEAT_MS, 0), tags: HashMap::new() }
    }
}

impl InForce {
    #[must_use]
    pub fn for_tag(&self, tag: &str) -> i64 {
        self.tags.get(tag).copied().unwrap_or(self.default_ms).max(1)
    }

    #[must_use]
    pub fn lapsed(&self, tag: &str, ts: i64, at: i64) -> bool {
        at >= lapses_at(ts, self.for_tag(tag))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct History<'a> {
    pub samples: &'a [Stored],
    pub gaps: &'a [Lost],
    pub in_force_for: i64,
}

impl History<'_> {
    fn latest_at_or_before(&self, at: i64) -> Option<usize> {
        self.samples.partition_point(|s| s.ts <= at).checked_sub(1)
    }

    fn expiry(&self, index: usize) -> i64 {
        lapses_at(self.samples[index].ts, self.in_force_for)
    }

    fn gap_cut(&self, index: usize) -> i64 {
        let ts = self.samples[index].ts;
        self.gaps.iter().filter(|g| g.to > ts).map(|g| g.from.max(ts)).fold(i64::MAX, i64::min)
    }

    fn next_ts(&self, index: usize) -> i64 {
        self.samples.get(index + 1).map_or(i64::MAX, |s| s.ts)
    }

    #[must_use]
    pub fn known_until(&self, index: usize) -> i64 {
        self.next_ts(index).min(self.gap_cut(index)).min(self.expiry(index))
    }

    #[must_use]
    pub fn in_force(&self, at: i64) -> Option<Stored> {
        let index = self.latest_at_or_before(at)?;
        let sample = self.samples[index];
        let unknown = at >= self.expiry(index) || self.gaps.iter().any(|g| g.hides(sample.ts, at));
        (!unknown).then_some(sample)
    }

    #[must_use]
    pub fn raw(&self, from: i64, to: i64) -> Vec<Item> {
        if from >= to {
            return Vec::new();
        }
        let mut keyed: Vec<(i64, u8, Item)> = Vec::new();
        let mut overlapping: Vec<Lost> = self.gaps.iter().copied().filter(|g| g.to >= from && g.from < to).collect();
        overlapping.sort_unstable();
        overlapping.dedup();
        keyed.extend(overlapping.into_iter().map(|g| (g.from, 0, Item::Gap(g))));
        if self.samples.binary_search_by_key(&from, |s| s.ts).is_err() {
            if let Some(s) = self.in_force(from) {
                keyed.push((from, 1, Item::Value { sample: Stored { ts: from, ..s }, carried: true }));
            }
        }
        let first = self.samples.partition_point(|s| s.ts < from);
        let last = self.samples.partition_point(|s| s.ts < to);
        keyed.extend(self.samples[first..last].iter().map(|s| (s.ts, 1, Item::Value { sample: *s, carried: false })));
        let lapse_from = self.latest_at_or_before(from).unwrap_or(first);
        for index in lapse_from..last {
            let expiry = self.expiry(index);
            if expiry < self.next_ts(index) && expiry < self.gap_cut(index) && expiry > from && expiry < to {
                keyed.push((expiry, 1, Item::Lapsed(expiry)));
            }
        }
        keyed.sort_by_key(|(t, rank, _)| (*t, *rank));
        keyed.into_iter().map(|(_, _, item)| item).collect()
    }

    #[must_use]
    pub fn buckets(&self, start: i64, end: i64, width: Width) -> Vec<Bucket> {
        let w = width.ms();
        let start = width.floor(start);
        let end = width.ceil(end);
        let mut acc: BTreeMap<i64, Accumulator> = BTreeMap::new();
        if end <= start {
            return Vec::new();
        }
        let first = self.latest_at_or_before(start).unwrap_or(0);
        for (i, s) in self.samples.iter().enumerate().skip(first) {
            if s.ts >= end {
                break;
            }
            if s.ts >= start {
                acc.entry(width.floor(s.ts)).or_insert(Accumulator::EMPTY).count += 1;
            }
            let Some(value) = s.usable() else { continue };
            let from = s.ts.max(start);
            let until = self.known_until(i).min(end);
            if until < from || (until == from && s.ts < start) {
                continue;
            }
            let quality = s.effective_quality();
            let mut bucket = width.floor(from);
            let mut t = from;
            loop {
                let bucket_end = bucket.saturating_add(w);
                let stop = until.min(bucket_end);
                let a = acc.entry(bucket).or_insert(Accumulator::EMPTY);
                a.observe(value);
                a.hold(value, quality, stop - t);
                if until <= bucket_end || bucket_end >= end {
                    break;
                }
                bucket = bucket_end;
                t = bucket_end;
            }
        }
        acc.into_iter().map(|(b, a)| a.finish(b, w)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Width {
    OneMinute,
    FiveMinutes,
    OneHour,
    OneDay,
}

impl Width {
    pub const ALL: [Width; 4] = [Width::OneMinute, Width::FiveMinutes, Width::OneHour, Width::OneDay];

    #[must_use]
    pub fn ms(self) -> i64 {
        match self {
            Width::OneMinute => 60_000,
            Width::FiveMinutes => 300_000,
            Width::OneHour => 3_600_000,
            Width::OneDay => DAY_MS,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Width::OneMinute => "1m",
            Width::FiveMinutes => "5m",
            Width::OneHour => "1h",
            Width::OneDay => "1d",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Width> {
        Width::ALL.into_iter().find(|w| w.name() == name)
    }

    #[must_use]
    pub fn floor(self, ts: i64) -> i64 {
        let r = ts.rem_euclid(self.ms());
        ts.checked_sub(r).unwrap_or_else(|| ts + (self.ms() - r))
    }

    #[must_use]
    pub fn ceil(self, ts: i64) -> i64 {
        let floor = self.floor(ts);
        if floor >= ts {
            floor
        } else {
            floor.checked_add(self.ms()).unwrap_or(floor)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucket {
    pub start: i64,
    pub covered: i64,
    pub avg: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub last: Option<f64>,
    pub count: u64,
    pub quality: Quality,
}

#[derive(Clone, Copy)]
struct Accumulator {
    weighted: f64,
    covered: i64,
    good: i64,
    min: Option<f64>,
    max: Option<f64>,
    last: Option<f64>,
    count: u64,
}

impl Accumulator {
    const EMPTY: Accumulator = Accumulator { weighted: 0.0, covered: 0, good: 0, min: None, max: None, last: None, count: 0 };

    fn observe(&mut self, value: f64) {
        self.min = Some(self.min.map_or(value, |m| m.min(value)));
        self.max = Some(self.max.map_or(value, |m| m.max(value)));
        self.last = Some(value);
    }

    fn hold(&mut self, value: f64, quality: Quality, ms: i64) {
        self.weighted += value * ms as f64;
        self.covered += ms;
        if quality == Quality::Good {
            self.good += ms;
        }
    }

    fn finish(self, start: i64, width: i64) -> Bucket {
        let quality = if self.good == width {
            Quality::Good
        } else if self.covered == width {
            Quality::Uncertain
        } else {
            Quality::Bad
        };
        Bucket {
            start,
            covered: self.covered,
            avg: (self.covered > 0).then(|| self.weighted / self.covered as f64),
            min: self.min,
            max: self.max,
            last: self.last,
            count: self.count,
            quality,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Forever,
    For(i64),
}

impl Keep {
    #[must_use]
    pub fn horizon(self, now: i64) -> Option<i64> {
        match self {
            Keep::Forever => None,
            Keep::For(ms) => Some(now.saturating_sub(ms)),
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Keep> {
        if text == "forever" {
            Some(Keep::Forever)
        } else {
            crate::duration_ms(text).map(Keep::For)
        }
    }

    #[must_use]
    pub fn at_least(self, other: Keep) -> bool {
        match (self, other) {
            (Keep::Forever, _) => true,
            (Keep::For(_), Keep::Forever) => false,
            (Keep::For(a), Keep::For(b)) => a >= b,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub raw: Keep,
    pub aggregates_1m: Keep,
    pub aggregates_5m: Keep,
    pub aggregates_1h: Keep,
    pub aggregates_1d: Keep,
    pub alarms: Keep,
    pub audit: Keep,
}

impl Default for Retention {
    fn default() -> Retention {
        Retention {
            raw: Keep::For(90 * DAY_MS),
            aggregates_1m: Keep::For(730 * DAY_MS),
            aggregates_5m: Keep::For(730 * DAY_MS),
            aggregates_1h: Keep::For(1825 * DAY_MS),
            aggregates_1d: Keep::Forever,
            alarms: Keep::For(1825 * DAY_MS),
            audit: Keep::Forever,
        }
    }
}

impl Retention {
    pub const KEYS: [&'static str; 7] = ["raw", "aggregates_1m", "aggregates_5m", "aggregates_1h", "aggregates_1d", "alarms", "audit"];

    fn slot(&mut self, key: &str) -> Option<&mut Keep> {
        Some(match key {
            "raw" => &mut self.raw,
            "aggregates_1m" => &mut self.aggregates_1m,
            "aggregates_5m" => &mut self.aggregates_5m,
            "aggregates_1h" => &mut self.aggregates_1h,
            "aggregates_1d" => &mut self.aggregates_1d,
            "alarms" => &mut self.alarms,
            "audit" => &mut self.audit,
            _ => return None,
        })
    }

    pub fn set(&mut self, key: &str, keep: Keep) -> bool {
        self.slot(key).map(|k| *k = keep).is_some()
    }

    #[must_use]
    pub fn aggregates(&self, width: Width) -> Keep {
        match width {
            Width::OneMinute => self.aggregates_1m,
            Width::FiveMinutes => self.aggregates_5m,
            Width::OneHour => self.aggregates_1h,
            Width::OneDay => self.aggregates_1d,
        }
    }

    #[must_use]
    pub fn raw_outlives_widest_bucket(&self) -> bool {
        self.raw.at_least(Keep::For(Width::OneDay.ms()))
    }

    #[must_use]
    pub fn shorter_than_finer(&self) -> Vec<(Width, Width)> {
        let mut found = Vec::new();
        for (i, coarse) in Width::ALL.iter().enumerate() {
            if let Some(fine) = Width::ALL[..i].iter().find(|fine| !self.aggregates(*coarse).at_least(self.aggregates(**fine))) {
                found.push((*coarse, *fine));
            }
        }
        found
    }
}
