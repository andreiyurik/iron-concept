use iron_core::{check, sim, Files};

const TAGS: &str = "\
r:
  temp:
    source: \"sim://sine:20:180:60s\"
    type: float32
    unit: C
    range: [0, 300]
    alarms:
      high: { limit: 180, priority: 2, message: m, deadband: 1.0, on_delay: 3s }
  ambient: { source: \"sim://walk:20:0.5:-50:60\", type: float32, unit: C, range: [-50, 60] }
  rise:
    derived: \"r.temp - r.ambient\"
    type: float32
    unit: K
    range: [-100, 350]
    alarms:
      high: { limit: 150, priority: 3, message: m }
  power: { source: \"sim://step:true:false:1h\", type: bool, alarms: { trip: { state: false, priority: 1, message: m } } }
";

fn run(scenario: &str) -> sim::Outcome {
    let checked = check(&Files::from([("config/tags/r.yaml".to_string(), TAGS.to_string())]));
    assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
    sim::run("test/sim/scenarios/s.yaml", scenario, &checked.project, &[])
}

#[test]
fn delays_hysteresis_and_derived_alarms() {
    let o = run("\
name: ramp
timeline:
  - { t: 0s, set: { r.temp: 185, r.ambient: 20, r.power: true } }
  - { t: 10s, set: { r.temp: 179.5 } }
  - { t: 12s, set: { r.temp: 178, r.power: false } }
assertions:
  - { at: 2s, expect: { r.temp.high: normal, r.rise.high: active } }
  - { at: 3s, expect: { r.temp.high: active } }
  - { at: 11s, expect: { r.temp.high: active, r.power.trip: normal } }
  - { at: 13s, expect: { r.temp.high: normal, r.power.trip: active } }
");
    assert!(o.passed, "{:#?}", o.failures);
    assert_eq!(o.name, "ramp");
}

#[test]
fn req_alm_008_a_derived_tag_without_inputs_is_bad_and_holds_alarm_state() {
    let o = run("\
timeline:
  - { t: 0s, set: { r.temp: 250 } }
assertions:
  - { at: 1s, expect: { r.rise.high: normal } }
");
    assert!(o.passed, "{:#?}", o.failures);
}

#[test]
fn failures_say_what_was_expected() {
    let o = run("\
timeline:
  - { t: 0s, set: { r.temp: 100, r.nope: 1, r.rise: 5 } }
  - { t: 1s, fault: nats_disconnect, set: { r.temp: 100 } }
assertions:
  - { at: 2s, expect: { r.temp.high: active, r.temp: active } }
");
    assert!(!o.passed);
    let all = o.failures.join("\n");
    for needle in [
        "unknown tag 'r.nope'",
        "'r.rise' is derived",
        "'fault' is not supported yet",
        "expected r.temp.high active, got normal (r.temp = 100, quality Good)",
        "'r.temp' is not an alarm",
    ] {
        assert!(all.contains(needle), "missing {needle:?} in:\n{all}");
    }
}

#[test]
fn malformed_scenarios_and_scenarios_that_check_nothing_fail() {
    for (scenario, needle) in [
        ("", "empty"),
        ("name: nothing\n", "no assertions"),
        (
            "timeline:\n  - { t: 0s, set: { r.temp: 1 } }\nassertion:\n  - { at: 1s, expect: { r.temp.high: normal } }\n",
            "unknown key 'assertion'",
        ),
        ("timeline: { t: 0s }\nassertions: 5\n", "must be a list"),
        ("timeline:\n  - { t: 0, set: { r.temp: 1 } }\nassertions:\n  - { at: 1s, expect: { r.temp.high: normal } }\n", "not a duration"),
    ] {
        let o = run(scenario);
        assert!(!o.passed && o.failures.join("\n").contains(needle), "{scenario:?}: {:?}", o.failures);
    }
}

#[test]
fn req_alm_007_an_elapsed_delay_is_honoured_without_a_poll() {
    let o = run("\
timeline:
  - { t: 0s, set: { r.temp: 185 } }
  - { t: 10s, set: { r.temp: 170 } }
  - { t: 20s, set: { r.temp: 185 } }
assertions:
  - { at: 25s, expect: { r.temp.high: active } }
");
    assert!(o.passed, "{:#?}", o.failures);
}

#[test]
fn req_agt_015_a_run_stops_at_its_time_limit_and_says_so() {
    let scenario = "timeline:\n  - { t: 0s, set: { r.temp: 1 } }\nassertions:\n  - { at: 1s, expect: { r.temp.high: normal } }\n";
    let files = Files::from([
        ("config/tags/r.yaml".to_string(), TAGS.to_string()),
        ("test/sim/scenarios/s.yaml".to_string(), scenario.to_string()),
    ]);
    let stopped = sim::test(&files, std::time::Duration::ZERO).unwrap();
    assert!(!stopped[0].passed && stopped[0].failures[0].contains("time limit"), "{stopped:?}");
    assert!(sim::test(&files, sim::TIME_LIMIT).unwrap()[0].passed);
}

const SUPPRESSED_BY_A_STOPPED_PUMP: &str = "\
pump:
  running: { source: \"sim://step:false:true:1h\", type: bool }
  pressure:
    source: \"sim://walk:5:1:0:10\"
    type: float32
    unit: bar
    range: [0, 10]
    alarms:
      low: { limit: 2, on_delay: 10s, priority: 2, message: Low, suppressed_when: \"!pump.running\" }
";

fn run_pump(scenario: &str) -> sim::Outcome {
    let checked = check(&Files::from([("config/tags/pump.yaml".to_string(), SUPPRESSED_BY_A_STOPPED_PUMP.to_string())]));
    assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
    sim::run("test/sim/scenarios/s.yaml", scenario, &checked.project, &[])
}

#[test]
fn req_tst_013_a_suppressed_alarm_is_neither_active_nor_normal() {
    let o = run_pump(
        "\
timeline:
  - { t: 0s, set: { pump.running: false, pump.pressure: 0.5 } }
  - { t: 40s, set: { pump.running: true } }
assertions:
  - { at: 9s, expect: { pump.pressure.low: normal } }
  - { at: 30s, expect: { pump.pressure.low: suppressed } }
  - { at: 49s, expect: { pump.pressure.low: suppressed } }
  - { at: 50s, expect: { pump.pressure.low: active } }
",
    );
    assert!(o.passed, "{:#?}", o.failures);
}

#[test]
fn req_tst_013_a_condition_without_a_value_does_not_suppress() {
    let o = run_pump(
        "\
timeline:
  - { t: 0s, set: { pump.pressure: 0.5 } }
assertions:
  - { at: 10s, expect: { pump.pressure.low: active } }
",
    );
    assert!(o.passed, "{:#?}", o.failures);
}

#[test]
fn req_tst_013_a_mismatch_names_the_state_it_got_and_a_wrong_state_the_allowed_ones() {
    let o = run_pump(
        "\
timeline:
  - { t: 0s, set: { pump.running: false, pump.pressure: 0.5 } }
assertions:
  - { at: 30s, expect: { pump.pressure.low: normal } }
  - { at: 31s, expect: { pump.pressure.low: silenced } }
",
    );
    assert_eq!(
        o.failures,
        [
            "at 30s: expected pump.pressure.low normal, got suppressed (pump.pressure = 0.5, quality Good)",
            "at 31s: 'pump.pressure.low' must be `active`, `normal`, or `suppressed`",
        ]
    );
}
