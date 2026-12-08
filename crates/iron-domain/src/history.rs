use crate::Quality;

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
}

fn latest_at_or_before(samples: &[Stored], at: i64) -> Option<usize> {
    samples.partition_point(|s| s.ts <= at).checked_sub(1)
}

#[must_use]
pub fn in_force(samples: &[Stored], gaps: &[Lost], at: i64) -> Option<Stored> {
    let sample = samples[latest_at_or_before(samples, at)?];
    if gaps.iter().any(|g| g.hides(sample.ts, at)) {
        None
    } else {
        Some(sample)
    }
}

#[must_use]
pub fn known_until(samples: &[Stored], gaps: &[Lost], index: usize) -> i64 {
    let ts = samples[index].ts;
    let next = samples.get(index + 1).map_or(i64::MAX, |s| s.ts);
    gaps.iter().filter(|g| g.to > ts).map(|g| g.from.max(ts)).fold(next, i64::min)
}

#[must_use]
pub fn raw(samples: &[Stored], gaps: &[Lost], from: i64, to: i64) -> Vec<Item> {
    if from >= to {
        return Vec::new();
    }
    let mut keyed: Vec<(i64, u8, Item)> = Vec::new();
    let mut overlapping: Vec<Lost> = gaps.iter().copied().filter(|g| g.to >= from && g.from < to).collect();
    overlapping.sort_unstable();
    overlapping.dedup();
    keyed.extend(overlapping.into_iter().map(|g| (g.from, 0, Item::Gap(g))));
    if samples.binary_search_by_key(&from, |s| s.ts).is_err() {
        if let Some(s) = in_force(samples, gaps, from) {
            keyed.push((from, 1, Item::Value { sample: Stored { ts: from, ..s }, carried: true }));
        }
    }
    let first = samples.partition_point(|s| s.ts < from);
    let last = samples.partition_point(|s| s.ts < to);
    keyed.extend(samples[first..last].iter().map(|s| (s.ts, 1, Item::Value { sample: *s, carried: false })));
    keyed.sort_by_key(|(t, rank, _)| (*t, *rank));
    keyed.into_iter().map(|(_, _, item)| item).collect()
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
        ts - ts.rem_euclid(self.ms())
    }

    #[must_use]
    pub fn ceil(self, ts: i64) -> i64 {
        let floor = self.floor(ts);
        if floor == ts {
            ts
        } else {
            floor.saturating_add(self.ms())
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

#[must_use]
pub fn buckets(samples: &[Stored], gaps: &[Lost], start: i64, end: i64, width: Width) -> Vec<Bucket> {
    let w = width.ms();
    let start = width.floor(start);
    let end = width.ceil(end);
    if end <= start {
        return Vec::new();
    }
    let n = usize::try_from((end - start + w - 1) / w).unwrap_or(0);
    let mut acc = vec![Accumulator::EMPTY; n];
    let slot = |t: i64| usize::try_from((t - start) / w).ok().filter(|i| *i < n);
    let first = latest_at_or_before(samples, start).unwrap_or(0);
    for (i, s) in samples.iter().enumerate().skip(first) {
        if s.ts >= end {
            break;
        }
        if let Some(b) = slot(s.ts).filter(|_| s.ts >= start) {
            acc[b].count += 1;
        }
        let Some(value) = s.usable() else { continue };
        let from = s.ts.max(start);
        let until = known_until(samples, gaps, i).min(end);
        if until < from || (until == from && s.ts < start) {
            continue;
        }
        let quality = s.effective_quality();
        let Some(mut b) = slot(from) else { continue };
        let mut t = from;
        loop {
            let bucket_end = start + (b as i64 + 1) * w;
            let stop = until.min(bucket_end);
            acc[b].observe(value);
            acc[b].hold(value, quality, stop - t);
            if until <= bucket_end || b + 1 >= n {
                break;
            }
            b += 1;
            t = bucket_end;
        }
    }
    acc.into_iter().enumerate().map(|(i, a)| a.finish(start + i as i64 * w, w)).collect()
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
        Width::ALL.windows(2).filter(|p| !self.aggregates(p[1]).at_least(self.aggregates(p[0]))).map(|p| (p[1], p[0])).collect()
    }
}
