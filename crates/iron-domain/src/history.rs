use crate::path::TagPath;
use crate::publish::DEFAULT_PUBLISH_HEARTBEAT;
use crate::time::{Millis, Timestamp};
use crate::Quality;
use std::collections::{BTreeMap, HashMap};

pub const DAY: Millis = Millis::from_days(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stored {
    pub ts: Timestamp,
    pub value: Option<f64>,
    pub quality: Quality,
    pub clock_suspect: bool,
}

impl Stored {
    #[must_use]
    pub fn normalized(ts: Timestamp, value: Option<f64>, quality: Quality, clock_suspect: bool) -> Stored {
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
    pub from: Timestamp,
    pub to: Timestamp,
}

impl Lost {
    pub const STILL_OPEN: Timestamp = Timestamp::MAX;

    #[must_use]
    pub fn shown_until(self, range_end: Timestamp) -> Lost {
        let to = if self.to == Lost::STILL_OPEN { range_end } else { self.to };
        Lost { to, ..self }
    }

    #[must_use]
    pub fn hides(&self, after: Timestamp, at: Timestamp) -> bool {
        self.from <= at && self.to > after
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
    Value { sample: Stored, carried: bool },
    Gap(Lost),
    Lapsed(Timestamp),
}

#[must_use]
pub fn in_force_for(heartbeat: Millis, scan_rate: Millis) -> Millis {
    heartbeat.max(scan_rate).max(Millis::ONE).saturating_mul(2)
}

#[must_use]
pub fn lapses_at(ts: Timestamp, in_force: Millis) -> Timestamp {
    ts.saturating_add(in_force.max(Millis::ONE))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InForce {
    pub default: Millis,
    pub tags: HashMap<TagPath, Millis>,
}

impl Default for InForce {
    fn default() -> InForce {
        InForce { default: in_force_for(DEFAULT_PUBLISH_HEARTBEAT, Millis::ZERO), tags: HashMap::new() }
    }
}

impl InForce {
    #[must_use]
    pub fn for_tag(&self, tag: &TagPath) -> Millis {
        self.tags.get(tag).copied().unwrap_or(self.default).max(Millis::ONE)
    }

    #[must_use]
    pub fn lapsed(&self, tag: &TagPath, ts: Timestamp, at: Timestamp) -> bool {
        at >= lapses_at(ts, self.for_tag(tag))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct History<'a> {
    pub samples: &'a [Stored],
    pub gaps: &'a [Lost],
    pub in_force_for: Millis,
}

impl History<'_> {
    fn latest_at_or_before(&self, at: Timestamp) -> Option<usize> {
        self.samples.partition_point(|s| s.ts <= at).checked_sub(1)
    }

    fn expiry(&self, index: usize) -> Timestamp {
        lapses_at(self.samples[index].ts, self.in_force_for)
    }

    fn gap_cut(&self, index: usize) -> Timestamp {
        let ts = self.samples[index].ts;
        self.gaps.iter().filter(|g| g.to > ts).map(|g| g.from.max(ts)).fold(Timestamp::MAX, Timestamp::min)
    }

    fn next_ts(&self, index: usize) -> Timestamp {
        self.samples.get(index + 1).map_or(Timestamp::MAX, |s| s.ts)
    }

    #[must_use]
    pub fn known_until(&self, index: usize) -> Timestamp {
        self.next_ts(index).min(self.gap_cut(index)).min(self.expiry(index))
    }

    #[must_use]
    pub fn in_force(&self, at: Timestamp) -> Option<Stored> {
        let index = self.latest_at_or_before(at)?;
        let sample = self.samples[index];
        let unknown = at >= self.expiry(index) || self.gaps.iter().any(|g| g.hides(sample.ts, at));
        (!unknown).then_some(sample)
    }

    #[must_use]
    pub fn raw(&self, from: Timestamp, to: Timestamp) -> Vec<Item> {
        if from >= to {
            return Vec::new();
        }
        let mut keyed: Vec<(Timestamp, u8, Item)> = Vec::new();
        let mut overlapping: Vec<Lost> = self.gaps.iter().filter(|g| g.to >= from && g.from < to).map(|g| g.shown_until(to)).collect();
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
    pub fn buckets(&self, start: Timestamp, end: Timestamp, width: Width) -> Vec<Bucket> {
        let w = width.span();
        let start = width.floor(start);
        let end = width.ceil(end);
        let mut acc: BTreeMap<Timestamp, Accumulator> = BTreeMap::new();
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
                a.hold(value, quality, stop.saturating_since(t));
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
    pub fn span(self) -> Millis {
        match self {
            Width::OneMinute => Millis::from_mins(1),
            Width::FiveMinutes => Millis::from_mins(5),
            Width::OneHour => Millis::from_hours(1),
            Width::OneDay => DAY,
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
    pub fn floor(self, ts: Timestamp) -> Timestamp {
        let r = ts.rem_euclid(self.span());
        ts.checked_sub(r).unwrap_or_else(|| ts.saturating_add(self.span().saturating_sub(r)))
    }

    #[must_use]
    pub fn ceil(self, ts: Timestamp) -> Timestamp {
        let floor = self.floor(ts);
        if floor >= ts {
            floor
        } else {
            floor.checked_add(self.span()).unwrap_or(floor)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucket {
    pub start: Timestamp,
    pub covered: Millis,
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
    covered: Millis,
    good: Millis,
    min: Option<f64>,
    max: Option<f64>,
    last: Option<f64>,
    count: u64,
}

impl Accumulator {
    const EMPTY: Accumulator =
        Accumulator { weighted: 0.0, covered: Millis::ZERO, good: Millis::ZERO, min: None, max: None, last: None, count: 0 };

    fn observe(&mut self, value: f64) {
        self.min = Some(self.min.map_or(value, |m| m.min(value)));
        self.max = Some(self.max.map_or(value, |m| m.max(value)));
        self.last = Some(value);
    }

    fn hold(&mut self, value: f64, quality: Quality, held: Millis) {
        self.weighted += value * held.as_ms() as f64;
        self.covered = self.covered.saturating_add(held);
        if quality == Quality::Good {
            self.good = self.good.saturating_add(held);
        }
    }

    fn finish(self, start: Timestamp, width: Millis) -> Bucket {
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
            avg: self.covered.is_positive().then(|| self.weighted / self.covered.as_ms() as f64),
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
    For(Millis),
}

impl Keep {
    #[must_use]
    pub fn horizon(self, now: Timestamp) -> Option<Timestamp> {
        match self {
            Keep::Forever => None,
            Keep::For(span) => Some(now.saturating_sub(span)),
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Keep> {
        if text == "forever" {
            Some(Keep::Forever)
        } else {
            Millis::parse(text).map(Keep::For)
        }
    }

    #[must_use]
    pub fn text(self) -> String {
        match self {
            Keep::Forever => "forever".to_string(),
            Keep::For(span) => span.text(),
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
            raw: Keep::For(Millis::from_days(90)),
            aggregates_1m: Keep::For(Millis::from_days(90)),
            aggregates_5m: Keep::For(Millis::from_days(365)),
            aggregates_1h: Keep::For(Millis::from_days(1825)),
            aggregates_1d: Keep::Forever,
            alarms: Keep::For(Millis::from_days(1825)),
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

    #[must_use]
    pub fn entries(&self) -> [(&'static str, Keep); 7] {
        let Retention { raw, aggregates_1m, aggregates_5m, aggregates_1h, aggregates_1d, alarms, audit } = *self;
        [
            ("raw", raw),
            ("aggregates_1m", aggregates_1m),
            ("aggregates_5m", aggregates_5m),
            ("aggregates_1h", aggregates_1h),
            ("aggregates_1d", aggregates_1d),
            ("alarms", alarms),
            ("audit", audit),
        ]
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
        self.raw.at_least(Keep::For(Width::OneDay.span()))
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
