use std::collections::{BTreeMap, HashSet};

use iron_domain::alarm::{AlarmKey, Detector};
use iron_domain::path::TagPath;
use iron_domain::poll::{Outcome, QualityTracker};
use iron_domain::publish::PublishFilter;
use iron_domain::scaling::convert;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, SampleMessage};
use iron_domain::{Quality, Sample, TagValue, Value};

use crate::plan::{Plan, TagSpec};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagResult {
    pub value: Option<Value>,
    pub quality: Quality,
}

#[derive(Debug, Clone)]
struct TagState {
    tracker: QualityTracker,
    acquired: Option<Value>,
    current: Option<TagResult>,
    detectors: Vec<Detector>,
    filter: PublishFilter,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    plan: Plan,
    states: Vec<TagState>,
    system: BTreeMap<TagPath, PublishFilter>,
    heartbeat: Millis,
    refreshed: HashSet<usize>,
}

fn alarm_limits(spec: &TagSpec) -> Vec<f64> {
    use iron_domain::alarm::Condition;
    spec.alarms
        .iter()
        .filter_map(|alarm| match alarm.def.condition {
            Condition::High(l) | Condition::Low(l) => Some(l),
            Condition::State(_) => None,
        })
        .collect()
}

impl Pipeline {
    #[must_use]
    pub fn new(plan: Plan, heartbeat: Millis) -> Pipeline {
        let states = plan
            .tags
            .iter()
            .map(|spec| TagState {
                tracker: QualityTracker::default(),
                acquired: None,
                current: None,
                detectors: vec![Detector::default(); spec.alarms.len()],
                filter: PublishFilter::new(spec.deadband, heartbeat, alarm_limits(spec)),
            })
            .collect();
        Pipeline { plan, states, system: BTreeMap::new(), heartbeat, refreshed: HashSet::new() }
    }

    #[must_use]
    pub fn journaled(mut self, alarms: &BTreeMap<AlarmKey, Detector>) -> Pipeline {
        for (spec, state) in self.plan.tags.iter().zip(self.states.iter_mut()) {
            for (alarm, detector) in spec.alarms.iter().zip(state.detectors.iter_mut()) {
                if let Some(journaled) = alarms.get(&AlarmKey { tag: spec.path.clone(), alarm: alarm.name.clone() }) {
                    *detector = *journaled;
                }
            }
        }
        self
    }

    #[must_use]
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    #[must_use]
    pub fn current(&self, tag: usize) -> Option<TagResult> {
        self.states[tag].current
    }

    #[must_use]
    pub fn refreshed_by_the_last_batch(&self, tag: usize) -> bool {
        self.refreshed.contains(&tag)
    }

    pub fn batch(&mut self, ts: Timestamp, outcomes: &[(usize, Outcome)], suspect: bool) -> Vec<DataMessage> {
        let mut out = Vec::new();
        let mut touched: HashSet<usize> = HashSet::new();
        for (tag, outcome) in outcomes {
            let result = self.acquire(*tag, outcome);
            self.emit(*tag, ts, result, suspect, &mut out);
            touched.insert(*tag);
        }
        for i in 0..self.plan.derived.len() {
            let d = self.plan.derived[i];
            if !self.plan.inputs(d).iter().any(|input| touched.contains(input)) {
                continue;
            }
            let result = self.evaluate(d);
            self.emit(d, ts, result, suspect, &mut out);
            touched.insert(d);
        }
        self.refreshed = touched;
        out
    }

    fn acquire(&mut self, tag: usize, outcome: &Outcome) -> TagResult {
        let spec = &self.plan.tags[tag];
        let state = &mut self.states[tag];
        let acquisition = state.tracker.observe(outcome);
        let result = match outcome {
            Outcome::Value(Value::Number(raw)) | Outcome::Uncertain(Value::Number(raw)) => {
                let (engineering, range_quality) = convert(*raw, spec.scaling, spec.range);
                TagResult { value: Some(Value::Number(engineering)), quality: acquisition.worst(range_quality) }
            }
            Outcome::Value(value) | Outcome::Uncertain(value) => TagResult { value: Some(*value), quality: acquisition },
            _ if acquisition == Quality::Uncertain => TagResult { value: state.acquired, quality: acquisition },
            _ => TagResult { value: None, quality: acquisition },
        };
        let result = if spec.invented { TagResult { quality: result.quality.worst(Quality::Uncertain), ..result } } else { result };
        let result = if result.quality == Quality::Bad { TagResult { value: None, ..result } } else { result };
        if matches!(outcome, Outcome::Value(_) | Outcome::Uncertain(_)) && result.value.is_some() {
            state.acquired = result.value;
        }
        result
    }

    fn evaluate(&self, derived: usize) -> TagResult {
        let spec = &self.plan.tags[derived];
        let Some(expr) = &spec.derived else { return TagResult { value: None, quality: Quality::Bad } };
        let index = &self.plan.index;
        let states = &self.states;
        let evaluated = expr.evaluate(&|name| {
            let current = states[*index.get(name)?].current?;
            Some(Sample { value: current.value?, quality: current.quality })
        });
        match evaluated.value {
            Some(Value::Number(n)) => {
                let (_, range_quality) = convert(n, None, spec.range);
                TagResult { value: Some(Value::Number(n)), quality: evaluated.quality.worst(range_quality) }
            }
            value => TagResult { value, quality: evaluated.quality },
        }
    }

    fn emit(&mut self, tag: usize, ts: Timestamp, result: TagResult, suspect: bool, out: &mut Vec<DataMessage>) {
        let spec = &self.plan.tags[tag];
        let state = &mut self.states[tag];
        state.current = Some(result);
        let probe = result.value.unwrap_or(Value::Number(f64::NAN));
        let quality = if result.value.is_none() { Quality::Bad } else { result.quality };
        for (alarm, detector) in spec.alarms.iter().zip(state.detectors.iter_mut()) {
            for transition in detector.update(&alarm.def, ts, probe, quality).into_iter().flatten() {
                out.push(DataMessage::Alarm(AlarmEvent {
                    tag: spec.path.clone(),
                    alarm: alarm.name.clone(),
                    transition: if transition.active { AlarmTransition::Active } else { AlarmTransition::Rtn },
                    ts: transition.at,
                }));
            }
        }
        if let Some(stamp) = state.filter.offer(ts, result.value, result.quality) {
            out.push(Pipeline::sample(spec.path.clone(), stamp.at, result, suspect || stamp.restamped));
        }
    }

    fn sample(tag: TagPath, ts: Timestamp, result: TagResult, clock_suspect: bool) -> DataMessage {
        DataMessage::Sample(SampleMessage { tag, value: result.value, quality: result.quality, ts, clock_suspect })
    }

    pub fn system(&mut self, ts: Timestamp, values: Vec<TagValue>, suspect: bool) -> Vec<DataMessage> {
        let mut out = Vec::new();
        for TagValue { tag, value } in values {
            let heartbeat = self.heartbeat;
            let filter = self.system.entry(tag.clone()).or_insert_with(|| PublishFilter::new(0.0, heartbeat, Vec::new()));
            if let Some(stamp) = filter.offer(ts, Some(value), Quality::Good) {
                let result = TagResult { value: Some(value), quality: Quality::Good };
                out.push(Pipeline::sample(tag, stamp.at, result, suspect || stamp.restamped));
            }
        }
        out
    }
}
