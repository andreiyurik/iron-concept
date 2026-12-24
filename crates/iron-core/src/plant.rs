use crate::plc::{Flow, Logic};
use crate::sim::{stopped_at_time_limit, Engine};
use iron_config::model::{Project, Tag};
use iron_domain::scaling::{convert, Scaling};
use iron_domain::sim::{ranks, seed, Stepper};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::{Quality, Sample, Value};
use iron_logic::{Memory, Plc};
use std::collections::BTreeSet;
use std::time::Instant;

struct Moving {
    path: String,
    stepper: Stepper,
}

struct Unit<'a> {
    logic: &'a Logic,
    plc: Plc<'a>,
}

pub(crate) struct Plant<'a> {
    units: Vec<Unit<'a>>,
    process: Vec<Moving>,
    held: BTreeSet<String>,
    tick: Millis,
    ran: i64,
}

fn common_divisor(a: i64, b: i64) -> i64 {
    if b == 0 {
        a
    } else {
        common_divisor(b, a % b)
    }
}

impl<'a> Plant<'a> {
    pub(crate) fn start(
        project: &Project,
        logic: &'a [Logic],
        memories: &'a mut [Memory],
        engine: &mut Engine,
    ) -> Result<Plant<'a>, String> {
        let mut units = Vec::new();
        for (logic, memory) in logic.iter().zip(memories) {
            let plc = logic.program.start(memory).map_err(|e| format!("{}: {e}", logic.directory()))?;
            units.push(Unit { logic, plc });
        }
        let tick = Millis::from_ms(units.iter().fold(0, |tick, unit| common_divisor(unit.logic.program.cycle().as_ms(), tick)));
        let mut plant = Plant { units, process: Vec::new(), held: BTreeSet::new(), tick, ran: 0 };
        if plant.units.is_empty() {
            return Ok(plant);
        }
        plant.process = plant.process_of(project)?;
        plant.publish(project, engine);
        Ok(plant)
    }

    fn process_of(&self, project: &Project) -> Result<Vec<Moving>, String> {
        let generated: Vec<_> = project
            .tags
            .iter()
            .filter(|(path, _)| self.why_not_set(path.as_str()).is_none())
            .filter_map(|(path, tag)| Some((path.as_str(), tag.simulation()?)))
            .collect();
        let position = |name: &str| generated.iter().position(|(path, _)| *path == name);
        let reads: Vec<Vec<usize>> = generated.iter().map(|(_, g)| g.refs().into_iter().filter_map(position).collect()).collect();
        let order = ranks(&reads).map_err(|_| "the simulate: generators read each other in a cycle".to_string())?;
        let mut process: Vec<(usize, Moving)> = generated
            .iter()
            .zip(order)
            .map(|((path, generator), rank)| {
                (rank, Moving { path: (*path).to_string(), stepper: generator.stepper(self.tick, seed(path)) })
            })
            .collect();
        process.sort_by_key(|(rank, _)| *rank);
        Ok(process.into_iter().map(|(_, moving)| moving).collect())
    }

    pub(crate) fn why_not_set(&self, path: &str) -> Option<&'static str> {
        let bound = self.units.iter().flat_map(|u| &u.logic.tags).find(|t| t.path.as_str() == path)?;
        match bound.flow {
            Flow::FieldToPlc => None,
            Flow::PlcToScada => Some("is computed by the PLC program and cannot be set; set what the program reads, or send a command"),
            Flow::CommandToPlc => Some("shows what a command writes and cannot be set; send the command in the timeline"),
        }
    }

    pub(crate) fn hold(&mut self, path: &str) {
        self.held.insert(path.to_string());
    }

    pub(crate) fn command(&mut self, path: &str, value: Value) -> Result<(), String> {
        for unit in &mut self.units {
            if let Some(command) = unit.logic.commands.iter().find(|c| c.path.as_str() == path) {
                return unit.plc.write(&command.variable, value);
            }
        }
        Err(format!("command '{path}' reaches no PLC program under plc/, so nothing in the scenario can execute it"))
    }

    pub(crate) fn run_cycles_before(
        &mut self,
        end: Millis,
        deadline: Option<Instant>,
        project: &Project,
        engine: &mut Engine,
    ) -> Result<(), String> {
        if self.units.is_empty() {
            return Ok(());
        }
        loop {
            let now = self.tick.saturating_mul(self.ran);
            if now >= end {
                return Ok(());
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(stopped_at_time_limit(&format!("at {}", now.text())));
            }
            self.advance_process(project, engine);
            for unit in &mut self.units {
                if now.as_ms() % unit.logic.program.cycle().as_ms() == 0 {
                    run_cycle(unit, now, project, engine).map_err(|e| format!("at {}: {}: {e}", now.text(), unit.logic.directory()))?;
                }
            }
            self.publish(project, engine);
            engine.settle(Timestamp::EPOCH.saturating_add(now), project);
            self.ran += 1;
        }
    }

    fn advance_process(&mut self, project: &Project, engine: &mut Engine) {
        let sample = u64::try_from(self.ran).unwrap_or(0);
        for moving in self.process.iter_mut().filter(|m| !self.held.contains(&m.path)) {
            let raw = moving.stepper.value(sample, &|name| engine.samples.get(name).map(|s| s.value));
            let Some((raw, tag)) = raw.zip(project.tags.get(moving.path.as_str())) else { continue };
            engine.samples.insert(moving.path.clone(), to_engineering(tag, tag.ty.hold(raw)));
        }
    }

    fn publish(&self, project: &Project, engine: &mut Engine) {
        for unit in &self.units {
            for bound in unit.logic.tags.iter().filter(|t| t.flow != Flow::FieldToPlc) {
                let Some((raw, tag)) = unit.plc.read(&bound.variable).zip(project.tags.get(&bound.path)) else { continue };
                engine.samples.insert(bound.path.to_string(), to_engineering(tag, raw));
            }
        }
    }
}

fn run_cycle(unit: &mut Unit, now: Millis, project: &Project, engine: &Engine) -> Result<(), String> {
    for bound in unit.logic.tags.iter().filter(|t| t.flow == Flow::FieldToPlc) {
        let Some((sample, tag)) = engine.samples.get(bound.path.as_str()).zip(project.tags.get(&bound.path)) else { continue };
        unit.plc.write(&bound.variable, to_raw(tag, sample.value))?;
    }
    unit.plc.run_cycle(now)
}

fn to_engineering(tag: &Tag, raw: Value) -> Sample {
    match raw {
        Value::Bool(_) => Sample { value: raw, quality: Quality::Good },
        Value::Number(n) => {
            let (value, quality) = convert(n, tag.scaling, tag.range);
            Sample { value: Value::Number(value), quality }
        }
    }
}

fn to_raw(tag: &Tag, value: Value) -> Value {
    let reversed = tag.scaling.map(|s| Scaling { raw: s.engineering, engineering: s.raw });
    match (value, reversed) {
        (Value::Number(n), Some(_)) => tag.ty.hold(Value::Number(convert(n, reversed, None).0)),
        _ => tag.ty.hold(value),
    }
}
