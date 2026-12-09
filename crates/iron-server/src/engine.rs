use std::collections::{BTreeSet, HashMap};

use iron_config::model::Project;
use iron_domain::alarm::{Condition, Detector, NamedAlarm};
use iron_domain::expr::Expr;
use iron_domain::history::InForce;
use iron_domain::path::TagPath;
use iron_domain::publish::PublishFilter;
use iron_domain::scaling::convert;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, Ownership, SampleMessage};
use iron_domain::{Quality, Sample, Value};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagState {
    pub value: Option<Value>,
    pub quality: Quality,
    pub ts: Timestamp,
    pub clock_suspect: bool,
}

impl TagState {
    #[must_use]
    pub fn sample(&self) -> Option<Sample> {
        Some(Sample { value: self.value?, quality: self.quality })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EngineCounts {
    pub unknown_tags: u64,
    pub not_newer: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    state: TagState,
    known: bool,
}

#[derive(Debug, Clone)]
struct DerivedTag {
    path: TagPath,
    expr: Expr,
    range: Option<(f64, f64)>,
    alarms: Vec<NamedAlarm>,
    detectors: Vec<Detector>,
    filter: PublishFilter,
    last_ts: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub changed: BTreeSet<TagPath>,
    pub became_unknown: BTreeSet<TagPath>,
    pub produced: Vec<DataMessage>,
}

#[derive(Debug, Clone)]
pub struct TagEngine {
    configured: BTreeSet<TagPath>,
    in_force: InForce,
    held: HashMap<TagPath, Held>,
    derived: Vec<DerivedTag>,
    counts: EngineCounts,
}

fn alarm_limits(alarms: &[NamedAlarm]) -> Vec<f64> {
    alarms
        .iter()
        .filter_map(|alarm| match alarm.def.condition {
            Condition::High(l) | Condition::Low(l) => Some(l),
            Condition::State(_) => None,
        })
        .collect()
}

impl TagEngine {
    #[must_use]
    pub fn new(project: &Project, ownership: &[Ownership], heartbeat: Millis) -> TagEngine {
        let derived = project
            .server_derived(ownership)
            .into_iter()
            .filter_map(|path| {
                let tag = project.tags.get(&path)?;
                let expr = tag.derived.clone()?;
                Some(DerivedTag {
                    expr,
                    range: tag.range,
                    detectors: vec![Detector::default(); tag.alarms.len()],
                    filter: PublishFilter::new(tag.deadband, heartbeat, alarm_limits(&tag.alarms)),
                    alarms: tag.alarms.clone(),
                    last_ts: None,
                    path,
                })
            })
            .collect();
        TagEngine {
            configured: project.tags.keys().cloned().collect(),
            in_force: project.in_force(heartbeat),
            held: HashMap::new(),
            derived,
            counts: EngineCounts::default(),
        }
    }

    #[must_use]
    pub fn current(&self, tag: &str) -> Option<TagState> {
        self.held.get(tag).filter(|h| h.known).map(|h| h.state)
    }

    #[must_use]
    pub fn last_received(&self, tag: &str) -> Option<TagState> {
        self.held.get(tag).map(|h| h.state)
    }

    #[must_use]
    pub fn counts(&self) -> EngineCounts {
        self.counts
    }

    #[must_use]
    pub fn server_derived(&self) -> Vec<&TagPath> {
        self.derived.iter().map(|d| &d.path).collect()
    }

    #[must_use]
    pub fn derived_publishing(&self, path: &TagPath) -> Option<(&PublishFilter, &[NamedAlarm])> {
        self.derived.iter().find(|d| d.path == *path).map(|d| (&d.filter, d.alarms.as_slice()))
    }

    #[must_use]
    pub fn suppresses(&self, condition: &Expr) -> bool {
        condition.suppresses(&|name| self.current(name)?.sample())
    }

    pub fn apply(&mut self, messages: &[DataMessage], now: Timestamp) -> Applied {
        let mut applied = Applied::default();
        for message in messages {
            match message {
                DataMessage::Sample(sample) => self.receive(sample, &mut applied),
                DataMessage::Gap(gap) => {
                    for (tag, held) in &mut self.held {
                        let hidden = tag.in_any(&gap.areas) && gap.from <= now && gap.to > held.state.ts;
                        if hidden && held.known {
                            held.known = false;
                            applied.became_unknown.insert(tag.clone());
                        }
                    }
                }
                DataMessage::Alarm(_) => {}
            }
        }
        self.lapse(now, &mut applied);
        for i in 0..self.derived.len() {
            if self.derived[i].expr.refs().iter().any(|r| applied.changed.contains(*r)) {
                self.evaluate(i, &mut applied);
            }
        }
        applied
    }

    pub fn tick(&mut self, now: Timestamp) -> Applied {
        let mut applied = Applied::default();
        self.lapse(now, &mut applied);
        for d in &mut self.derived {
            for (alarm, detector) in d.alarms.iter().zip(d.detectors.iter_mut()) {
                if let Some(t) = detector.poll(&alarm.def, now) {
                    applied.produced.push(alarm_event(&d.path, &alarm.name, t.active, t.at));
                }
            }
        }
        applied
    }

    fn receive(&mut self, sample: &SampleMessage, applied: &mut Applied) {
        if !self.configured.contains(&sample.tag) && !sample.tag.is_system() {
            self.counts.unknown_tags += 1;
            return;
        }
        if self.held.get(&sample.tag).is_some_and(|h| h.state.ts >= sample.ts) {
            self.counts.not_newer += 1;
            return;
        }
        let state = TagState { value: sample.value, quality: sample.quality, ts: sample.ts, clock_suspect: sample.clock_suspect };
        self.held.insert(sample.tag.clone(), Held { state, known: true });
        applied.became_unknown.remove(&sample.tag);
        applied.changed.insert(sample.tag.clone());
    }

    fn lapse(&mut self, now: Timestamp, applied: &mut Applied) {
        for (tag, held) in &mut self.held {
            if held.known && self.in_force.lapsed(tag, held.state.ts, now) {
                held.known = false;
                applied.changed.remove(tag);
                applied.became_unknown.insert(tag.clone());
            }
        }
    }

    fn evaluate(&mut self, i: usize, applied: &mut Applied) {
        let held = &self.held;
        let current = |name: &str| held.get(name).filter(|h| h.known).map(|h| h.state);
        let d = &mut self.derived[i];
        let inputs: Vec<TagState> = d.expr.refs().iter().filter_map(|r| current(r)).collect();
        let Some(mut ts) = inputs.iter().map(|s| s.ts).max() else { return };
        let mut clock_suspect = inputs.iter().any(|s| s.clock_suspect);
        if let Some(last) = d.last_ts.filter(|last| ts <= *last) {
            ts = last.saturating_add(Millis::ONE);
            clock_suspect = true;
        }
        d.last_ts = Some(ts);
        let evaluated = d.expr.evaluate(&|name| current(name)?.sample());
        let (value, quality) = match evaluated.value {
            Some(Value::Number(n)) => (Some(Value::Number(n)), evaluated.quality.worst(convert(n, None, d.range).1)),
            value => (value, evaluated.quality),
        };
        let probe = value.unwrap_or(Value::Number(f64::NAN));
        let detection_quality = if value.is_none() { Quality::Bad } else { quality };
        for (alarm, detector) in d.alarms.iter().zip(d.detectors.iter_mut()) {
            for t in detector.update(&alarm.def, ts, probe, detection_quality).into_iter().flatten() {
                applied.produced.push(alarm_event(&d.path, &alarm.name, t.active, t.at));
            }
        }
        let Some(stamp) = d.filter.offer(ts, value, quality) else { return };
        let state = TagState { value, quality, ts: stamp.at, clock_suspect: clock_suspect || stamp.restamped };
        applied.produced.push(DataMessage::Sample(SampleMessage {
            tag: d.path.clone(),
            value,
            quality,
            ts: state.ts,
            clock_suspect: state.clock_suspect,
        }));
        self.held.insert(d.path.clone(), Held { state, known: true });
        applied.became_unknown.remove(&d.path);
        applied.changed.insert(d.path.clone());
    }
}

fn alarm_event(tag: &TagPath, alarm: &str, active: bool, ts: Timestamp) -> DataMessage {
    let transition = if active { AlarmTransition::Active } else { AlarmTransition::Rtn };
    DataMessage::Alarm(AlarmEvent { tag: tag.clone(), alarm: alarm.to_string(), transition, ts })
}
