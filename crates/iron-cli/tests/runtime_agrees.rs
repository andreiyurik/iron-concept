use iron_config::model::Project;
use iron_config::{check, Files};
use iron_core::manifest::{self, Manifest};
use iron_domain::alarm::{Condition, NamedAlarm};
use iron_domain::path::{EdgeId, Segment, TagPath};
use iron_domain::time::Millis;
use iron_domain::transport::{DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::{EdgeConfig, Plan};
use iron_server::{AlarmJournal, Server, TagEngine};
use iron_testkit::repo;
use iron_testkit::time::{at, SECOND, T0};
use iron_transport::ManualClock;
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;

const EDGE: Segment = Segment::new("edge_01");
const HEARTBEAT: Millis = Millis::from_mins(1);

fn projects() -> Vec<(String, Files)> {
    let greenhouse = ("examples/greenhouse".to_string(), iron_config::load(&repo::path("examples/greenhouse")).unwrap());
    std::iter::once(greenhouse).chain(repo::vector_projects()).collect()
}

fn number(v: &Json) -> Option<f64> {
    v.as_f64()
}

fn duration(v: &Json) -> Option<Duration> {
    v.as_str().and_then(Millis::parse).and_then(|span| u64::try_from(span.as_ms()).ok()).map(Duration::from_millis)
}

fn config(m: &Manifest, path: &str) -> Json {
    m.tags[path].to_json()["config"].clone()
}

fn alarms_differ(path: &str, shown: &Json, alarms: &[NamedAlarm]) -> Vec<String> {
    let mut found = Vec::new();
    for alarm in alarms {
        let (name, def) = (&alarm.name, &alarm.def);
        let a = &shown["alarms"][name];
        let delay = |key: &str| a[key].as_str().and_then(Millis::parse);
        if (delay("on_delay"), delay("off_delay")) != (Some(def.on_delay), Some(def.off_delay)) {
            found.push(format!(
                "{path}.alarms.{name}: delays shown {} / {}, run {} / {}",
                a["on_delay"],
                a["off_delay"],
                def.on_delay.as_ms(),
                def.off_delay.as_ms()
            ));
        }
        match def.condition {
            Condition::High(limit) | Condition::Low(limit) => {
                if (number(&a["limit"]), number(&a["deadband"])) != (Some(limit), Some(def.deadband)) {
                    found.push(format!(
                        "{path}.alarms.{name}: limit/deadband shown {} / {}, run {limit} / {}",
                        a["limit"], a["deadband"], def.deadband
                    ));
                }
            }
            Condition::State(state) => {
                if a["state"].as_bool() != Some(state) {
                    found.push(format!("{path}.alarms.{name}: state shown {}, run {state}", a["state"]));
                }
            }
        }
    }
    found
}

fn shown_endpoint(c: &Json) -> Option<String> {
    if let Some(serial) = c["serial"].as_str() {
        let (baud, parity, stop_bits, unit) = (number(&c["baud"])?, c["parity"].as_str()?, number(&c["stop_bits"])?, number(&c["unit"])?);
        let parity = parity.chars().next()?.to_ascii_uppercase();
        return Some(format!("{serial} ({baud} 8{parity}{stop_bits}) unit {unit}"));
    }
    let tcp = format!("{}:{}", c["host"].as_str()?, number(&c["port"])?);
    if c["framing"] == "rtu" {
        return Some(format!("{tcp} (RTU over TCP) unit {}", number(&c["unit"])?));
    }
    Some(tcp)
}

fn edge_differs(project: &Project, m: &Manifest) -> Vec<String> {
    let plan = Plan::new(project, &EdgeConfig::new(&EdgeId::from(EDGE), project.areas(), "hash")).expect("a valid project has a plan");
    let mut found = Vec::new();
    for spec in &plan.tags {
        let shown = config(m, spec.path.as_str());
        if number(&shown["deadband"]) != Some(spec.deadband) {
            found.push(format!("{}: deadband shown {}, edge runs {}", spec.path, shown["deadband"], spec.deadband));
        }
        found.extend(alarms_differ(spec.path.as_str(), &shown, &spec.alarms));
    }
    for planned in &plan.connections {
        for (point, index) in planned.points.iter().zip(&planned.tags) {
            let path = &plan.tags[*index].path;
            let shown = duration(&config(m, path.as_str())["scan_rate"]);
            if shown != Some(point.scan_rate) {
                found.push(format!("{path}: scan_rate shown {shown:?}, edge polls every {:?}", point.scan_rate));
            }
        }
        let Some(connection) = m.connections.get(planned.alias.as_str()) else { continue };
        let c = connection.to_json()["config"].clone();
        let endpoint = shown_endpoint(&c);
        let retries = number(&c["retries"]).unwrap_or(0.0);
        let shown = (endpoint, number(&c["unit"]), c["security"].as_str(), duration(&c["max_age"]), duration(&c["timeout"]), retries);
        let settings = &planned.connection.settings;
        let run = (
            Some(settings.endpoint()),
            settings.modbus().map(|m| f64::from(m.unit)),
            settings.opcua().map(|o| o.security.name()).or(settings.mqtt().map(|m| m.security.name())),
            settings.mqtt().map(|m| m.max_age.to_duration()),
            Some(planned.connection.timeout.to_duration()),
            f64::from(planned.connection.retries),
        );
        if shown != run {
            found.push(format!("connection {}: shown {shown:?}, edge runs {run:?}", planned.alias));
        }
    }
    for (point, index) in plan.sim.iter().zip(&plan.sim_tags) {
        let path = &plan.tags[*index].path;
        let shown = duration(&config(m, path.as_str())["scan_rate"]);
        if shown != Some(point.scan_rate) {
            found.push(format!("{path}: scan_rate shown {shown:?}, simulator samples every {:?}", point.scan_rate));
        }
    }
    found
}

fn server_differs(project: &Project, m: &Manifest) -> Vec<String> {
    let engine = TagEngine::new(project, &[], HEARTBEAT);
    let mut found = Vec::new();
    for path in engine.server_derived() {
        let Some((filter, alarms)) = engine.derived_publishing(path) else {
            found.push(format!("{path}: evaluated by the server but not configured"));
            continue;
        };
        let shown = config(m, path.as_str());
        if number(&shown["deadband"]) != Some(filter.deadband) {
            found.push(format!("{path}: deadband shown {}, server runs {}", shown["deadband"], filter.deadband));
        }
        if !shown["scan_rate"].is_null() {
            found.push(format!("{path}: a derived tag shows a scan_rate"));
        }
        found.extend(alarms_differ(path.as_str(), &shown, alarms));
    }
    found
}

fn commands_differ(project: &Project, m: &Manifest) -> Vec<String> {
    let mut found = Vec::new();
    let service = iron_runtime::commands::definitions(project);
    let edge = iron_edge::Commands::from_project(project, &EdgeConfig::new(&EdgeId::from(EDGE), project.areas(), "hash"), false);
    for (path, command) in &project.commands {
        let def = &command.def;
        let Some(entry) = m.commands.get(path.as_str()) else {
            found.push(format!("{path}: in the model but not in the manifest"));
            continue;
        };
        let c = entry.to_json()["config"].clone();
        let shown_limits = c["limits"].as_array().map(|l| (number(&l[0]).unwrap_or(f64::NAN), number(&l[1]).unwrap_or(f64::NAN)));
        let shown = (
            c["requires_role"].as_str().map(str::to_string),
            c["requires_confirm"].as_bool(),
            shown_limits,
            number(&c["max_step"]),
            c["feedback_tag"].as_str().map(str::to_string),
        );
        let run = (
            Some(def.requires_role.name().to_string()),
            Some(def.requires_confirm),
            def.limits,
            def.max_step,
            def.feedback_tag.as_ref().map(ToString::to_string),
        );
        if shown != run {
            found.push(format!("{path}: shown {shown:?}, the model holds {run:?}"));
        }
        if def.awaits_feedback() {
            let timeout = duration(&c["feedback_timeout"]);
            if timeout != Some(def.feedback_timeout.to_duration()) {
                found.push(format!("{path}: feedback_timeout shown {timeout:?}, run {:?}", def.feedback_timeout));
            }
            if def.ty != iron_domain::TagType::Bool && number(&c["feedback_tolerance"]) != Some(def.tolerance()) {
                found.push(format!("{path}: feedback_tolerance shown {}, run {}", c["feedback_tolerance"], def.tolerance()));
            }
            let tag = def.feedback_tag.as_ref().map(ToString::to_string).unwrap_or_default();
            if !m.tags.get(&tag).is_some_and(|t| t.feedback_for.contains(&path.to_string())) {
                found.push(format!("{path}: its feedback tag {tag} does not list it in feedback_for"));
            }
        }
        if service.get(path).map(|d| &d.def) != Some(def) {
            found.push(format!("{path}: the Command Service runs another definition"));
        }
        if edge.specs.get(path).map(|s| &s.def) != Some(def) {
            found.push(format!("{path}: the edge executor runs another definition"));
        }
    }
    for (name, connection) in &m.connections {
        for path in &connection.commands {
            let targets = project.commands.get(path.as_str()).is_some_and(|c| c.target.device().is_some_and(|t| t.host() == name));
            if !targets {
                found.push(format!("connection {name} lists {path}, which does not target it"));
            }
        }
    }
    found
}

#[test]
fn req_agt_006_007_req_cmd_012_the_runtime_runs_the_values_the_manifest_shows() {
    let (mut on_edge, mut on_server, mut on_commands) = (0, 0, 0);
    for (name, files) in projects() {
        let checked = check(&files);
        if !checked.report.is_valid() {
            continue;
        }
        let m = manifest::derive(&checked.project);
        let found = edge_differs(&checked.project, &m);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        on_edge += 1;
        let found = server_differs(&checked.project, &m);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        on_server += 1;
        let found = commands_differ(&checked.project, &m);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        on_commands += checked.project.commands.len();
    }
    assert!(on_edge >= 20 && on_server >= 20, "only {on_edge} edge plans and {on_server} server engines compared");
    assert!(on_commands >= 3, "only {on_commands} commands compared");
}

const TWO_SUPPRESSED_ALARMS: &str = r#"
pump:
  standby: { source: modbus://plc/coil/0, type: bool }
  flow: { source: modbus://plc/holding/0, type: float32, range: [0, 100] }
  speed: { source: modbus://plc/holding/2, type: float32, range: [0, 100] }
  per_turn:
    derived: "pump.flow / pump.speed"
    type: float64
    range: [0, 100]
    alarms:
      low: { limit: 5, on_delay: 3s, priority: 2, message: Low, suppressed_when: pump.standby }
  doubled:
    derived: "pump.flow * 2"
    type: float64
    range: [0, 200]
    alarms:
      low: { limit: 10, on_delay: 3s, priority: 2, message: Low, suppressed_when: "pump.per_turn < 4" }
"#;

const STANDBY_FLOW_SPEED_BY_SECOND: [(i64, bool, f64, f64); 9] = [
    (0, true, 2.0, 1.0),
    (10, false, 2.0, 1.0),
    (12, false, 2.0, 0.0),
    (20, false, 2.0, 1.0),
    (25, true, 2.0, 1.0),
    (30, false, 2.0, 1.0),
    (35, false, 2.0, 0.0),
    (45, false, 2.0, 1.0),
    (50, false, 50.0, 1.0),
];

#[test]
fn req_tst_013_req_alm_018_a_scenario_and_the_server_tell_the_operator_the_same() {
    let files = Files::from([
        ("config/connections.yaml".to_string(), "plc: { host: 127.0.0.1 }\n".to_string()),
        ("config/tags/pump.yaml".to_string(), TWO_SUPPRESSED_ALARMS.to_string()),
    ]);
    let checked = check(&files);
    assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
    let clock = Arc::new(ManualClock::new(at(T0)));
    let journal = AlarmJournal::open_in_memory(&checked.project).unwrap();
    let server = Server::new(&checked.project, &[], HEARTBEAT, journal, clock.clone());
    let (mut timeline, mut assertions, mut told) = ("timeline:\n".to_string(), Vec::new(), BTreeSet::new());
    for second in 0..60 {
        let now = at(T0 + second * SECOND);
        clock.set(now);
        let step = STANDBY_FLOW_SPEED_BY_SECOND.iter().find(|(at, ..)| *at == second);
        if let Some((_, standby, flow, speed)) = step {
            let values = [("standby", Value::Bool(*standby)), ("flow", Value::Number(*flow)), ("speed", Value::Number(*speed))];
            let samples = values.map(|(name, value)| {
                let tag = TagPath::parse(&format!("pump.{name}")).unwrap();
                DataMessage::Sample(SampleMessage { tag, value: Some(value), quality: Quality::Good, ts: now, clock_suspect: false })
            });
            server.ingest_own(&samples).unwrap();
            writeln!(timeline, "  - {{ t: {second}s, set: {{ pump.standby: {standby}, pump.flow: {flow}, pump.speed: {speed} }} }}")
                .unwrap();
        } else {
            server.tick().unwrap();
        }
        for tag in ["pump.per_turn", "pump.doubled"] {
            let state = server.journal().alarm(&TagPath::parse(tag).unwrap(), "low").unwrap().state;
            let says = match (state.active, state.annunciated()) {
                (false, _) => "normal",
                (true, true) => "active",
                (true, false) => "suppressed",
            };
            told.insert((tag, says));
            assertions.push(format!("  - {{ at: {second}s, expect: {{ {tag}.low: {says} }} }}\n"));
        }
    }
    assert_eq!(told.len(), 6, "both alarms pass through all three states: {told:?}");
    for asked in assertions.iter().cloned().chain([assertions.concat()]) {
        let outcome = iron_core::sim::run("s.yaml", &format!("{timeline}assertions:\n{asked}"), &checked.project, &[]);
        assert!(outcome.passed, "{:#?}", outcome.failures);
    }
}
