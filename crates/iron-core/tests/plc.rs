use iron_core::explain::{explain, Query};
use iron_core::{equipment, plc, sim, Files};
use iron_testkit::dir::TempDir;
use iron_testkit::repo;

const PUMP: &str = "plc/ps_plc/pump.st";
const STATION: &str = "plc/ps_plc/station.st";
const TASK: &str = "plc/ps_plc/task.st";
const PUMP_TYPE: &str = "config/types/pump.yaml";
const PUMP_2_LIMIT: &str = "motor_current := pump_2_motor_current,\n         current_limit := 12.0";
const SCENARIO: &str = "test/sim/scenarios/s.yaml";

fn example() -> Files {
    iron_core::project::load(&repo::path("examples/pump_logic")).unwrap()
}

fn changed(file: &str, from: &str, to: &str) -> Files {
    let mut files = example();
    let text = files.get_mut(file).unwrap();
    assert!(text.contains(from), "{file} has no {from:?}");
    *text = text.replace(from, to);
    files
}

fn found(files: &Files) -> Vec<(&'static str, String, usize)> {
    plc::validate(files).diagnostics.into_iter().map(|d| (d.code, d.location.file, d.location.line)).collect()
}

fn failed(files: &Files) -> Vec<String> {
    sim::test(files, sim::TIME_LIMIT).unwrap().into_iter().filter(|o| !o.passed).map(|o| o.name).collect()
}

fn scenario(files: &mut Files, text: &str) -> sim::Outcome {
    files.retain(|file, _| !file.starts_with("test/"));
    files.insert(SCENARIO.to_string(), text.to_string());
    sim::test(files, sim::TIME_LIMIT).unwrap().remove(0)
}

#[test]
fn req_plc_001_a_program_belongs_to_the_connection_its_directory_names() {
    assert_eq!(found(&example()), []);
    let moved = |to: &str| {
        let mut files = example();
        for file in [PUMP, STATION, TASK] {
            let text = files.remove(file).unwrap();
            files.insert(file.replace("plc/ps_plc/", to), text);
        }
        found(&files)
    };
    assert_eq!(moved("plc/other/"), [("IRON-E151", "plc/other/pump.st".to_string(), 1)]);
    assert_eq!(moved("plc/").iter().map(|d| d.0).collect::<Vec<_>>(), ["IRON-E151"; 3]);
}

#[test]
fn req_plc_001_a_file_directly_in_plc_is_shared_by_every_program() {
    let mut files = example();
    let block = files.remove(PUMP).unwrap();
    files.insert("plc/pump.st".into(), block.clone());
    assert_eq!(found(&files), []);
    files.insert("plc/pump.st".into(), block.replace("fault := TRUE;", "fault := nothing;"));
    let problems = found(&files);
    assert!(!problems.is_empty() && problems.iter().all(|d| d.1 == "plc/pump.st"), "{problems:?}");
}

#[test]
fn req_plc_002_the_site_runs_the_same_configuration_with_and_without_the_program() {
    let with = example();
    let mut without = with.clone();
    without.retain(|file, _| !file.starts_with(plc::PLC_DIR));
    assert!(without.len() < with.len());
    let hash = |files: &Files| iron_config::config_hash(&iron_core::check(files).project);
    assert_eq!(hash(&with), hash(&without));
    assert_eq!(iron_config::load(&repo::path("examples/pump_logic")).unwrap(), without);
    assert_eq!(found(&without), []);
}

#[test]
fn req_plc_003_a_compiler_problem_is_reported_at_its_line_of_structured_text() {
    let files = changed(STATION, "pump_1_running := pump_1.running;", "pump_1_running := pump_1.runing;");
    let line = files[STATION].lines().position(|l| l.contains("runing")).unwrap() + 1;
    assert_eq!(found(&files), [("IRON-E150", STATION.to_string(), line)]);
    let report = plc::validate(&files);
    assert!(report.diagnostics[0].hint.contains("P4084"), "{:?}", report.diagnostics[0]);
    assert!(sim::test(&files, sim::TIME_LIMIT).is_err());
}

#[test]
fn req_plc_004_one_program_instance_with_a_cycle_time_in_whole_milliseconds() {
    let codes = |files: Files| found(&files).into_iter().map(|d| d.0).collect::<Vec<_>>();
    let mut untimed = example();
    untimed.remove(TASK);
    assert_eq!(codes(untimed), ["IRON-E155"]);
    assert_eq!(codes(changed(TASK, "T#100ms", "T#1.5ms")), ["IRON-E155"]);
    let twice = "PROGRAM station WITH main_task : Station;\n    PROGRAM again WITH main_task : Station;";
    let twice = plc::validate(&changed(TASK, "PROGRAM station WITH main_task : Station;", twice));
    assert_eq!((twice.errors(), twice.diagnostics[0].code), (1, "IRON-E150"));
    assert!(twice.diagnostics[0].hint.contains("single PROGRAM"), "{:?}", twice.diagnostics[0]);
}

#[test]
fn req_plc_005_tags_and_commands_agree_with_the_variables_of_the_program() {
    let renamed = changed(STATION, "pump_1_fault", "pump_1_failure");
    let line = renamed[PUMP_TYPE].lines().position(|l| l == "  fault:").unwrap() + 1;
    assert_eq!(found(&renamed), [("IRON-E152", PUMP_TYPE.to_string(), line)]);
    let codes = |files: Files| found(&files).into_iter().map(|d| d.0).collect::<Vec<_>>();
    assert_eq!(codes(changed(PUMP_TYPE, "type: float32", "type: float64")), ["IRON-E153"; 2], "once per pump");
    let mut output = changed(STATION, "  station_reset : BOOL;\n", "");
    let text = output.get_mut(STATION).unwrap();
    *text = text.replace("VAR_OUTPUT\n", "VAR_OUTPUT\n  station_reset : BOOL;\n");
    assert_eq!(codes(output), ["IRON-E154"]);
    assert_eq!(codes(changed(PUMP_TYPE, "  running:", "  Contactor:")), ["IRON-E156"; 2], "once per pump");
}

#[test]
fn req_plc_006_a_program_input_nothing_drives_is_a_warning_at_its_declaration() {
    let files = changed(STATION, "  station_reset : BOOL;\n", "  station_reset : BOOL;\n  door_open : BOOL;\n");
    let line = files[STATION].lines().position(|l| l.contains("door_open")).unwrap() + 1;
    assert_eq!(found(&files), [("IRON-W150", STATION.to_string(), line)]);
    assert!(plc::validate(&files).is_valid());
}

#[test]
fn req_plc_007_a_scenario_runs_the_program_cycle_by_cycle_and_fails_when_the_logic_is_broken() {
    assert_eq!(sim::test(&example(), sim::TIME_LIMIT).unwrap().len(), 6);
    assert_eq!(failed(&example()), Vec::<String>::new());
    for (file, from, to, caught_by) in [
        (PUMP, "PT := T#3s", "PT := T#30s", "no_feedback_starts_standby"),
        (PUMP, "PT := T#2s", "PT := T#500ms", "overcurrent_latches"),
        (PUMP, "ELSIF reset_pressed.Q THEN", "ELSE", "overcurrent_latches"),
        (PUMP, "request AND NOT fault", "request", "both_failed_stop"),
        (STATION, "duty_is_pump_2 := NOT duty_is_pump_2;", "duty_is_pump_2 := FALSE;", "duty_rotates"),
        (PUMP, "running := contactor AND contactor_closed;", "running := contactor;", "no_feedback_starts_standby"),
        (PUMP, "ELSIF reset_pressed.Q THEN", "ELSIF reset THEN", "held_reset_keeps_fault"),
        (
            STATION,
            "reset := station_reset,\n         contactor_closed := pump_2",
            "reset := FALSE,\n         contactor_closed := pump_2",
            "standby_overcurrent_returns_duty",
        ),
        (
            STATION,
            "station_running := pump_1.running OR pump_2.running",
            "station_running := pump_1.running",
            "standby_overcurrent_returns_duty",
        ),
        (
            STATION,
            PUMP_2_LIMIT,
            "motor_current := pump_2_motor_current,\n         current_limit := 999.0",
            "standby_overcurrent_returns_duty",
        ),
        (STATION, "  ELSIF pump_2.fault THEN\n    duty_is_pump_2 := FALSE;\n", "", "standby_overcurrent_returns_duty"),
    ] {
        let failed = failed(&changed(file, from, to));
        assert!(failed.iter().any(|name| name == caught_by), "{to}: {failed:?}");
    }
}

#[test]
fn req_plc_008_a_scenario_drives_what_the_program_reads_and_never_what_it_computes() {
    let outcome = |timeline: &str| {
        scenario(
            &mut example(),
            &format!("timeline:\n  - {timeline}\nassertions:\n  - {{ at: 1s, expect: {{ station.running: false }} }}\n"),
        )
    };
    for (timeline, said) in [
        ("{ t: 0s, set: { pump_1.running: true } }", "computed by the PLC program"),
        ("{ t: 0s, command: { station.stop: true } }", "unknown command"),
        ("{ t: 0s, command: { station.run: 1 } }", "wrong value type"),
    ] {
        let outcome = outcome(timeline);
        assert!(outcome.failures.iter().any(|f| f.contains(said)), "{timeline}: {:?}", outcome.failures);
    }
    let mut without = example();
    without.retain(|file, _| !file.starts_with(plc::PLC_DIR));
    let unreachable = scenario(
        &mut without,
        "timeline:\n  - { t: 0s, command: { station.run: true } }\nassertions:\n  - { at: 1s, expect: { pump_1.fault.trip: normal } }\n",
    );
    assert!(unreachable.failures[0].contains("no PLC program"), "{:?}", unreachable.failures);
}

#[test]
fn req_plc_009_an_assertion_on_a_tag_names_what_it_expected_and_what_it_got() {
    let outcome = scenario(
        &mut example(),
        "assertions:\n  - { at: 1s, expect: { pump_1.motor_current: 0, pump_1.running: true, pump_1.nothing: true } }\n",
    );
    assert_eq!(
        outcome.failures,
        [
            "at 1s: expected pump_1.running true, got false".to_string(),
            "at 1s: 'pump_1.nothing' is not a tag or an alarm (write <tag path> or <tag path>.<alarm name>)".to_string(),
        ]
    );
}

#[test]
fn req_plc_010_a_program_that_never_ends_its_cycle_fails_the_scenario() {
    let endless = "  started(CLK := station_run);\n  WHILE station_run DO\n    started(CLK := station_run);\n  END_WHILE;\n";
    let files = changed(STATION, "  started(CLK := station_run);\n", endless);
    let outcomes = sim::test(&files, sim::TIME_LIMIT).unwrap();
    assert!(outcomes.iter().all(|o| !o.passed));
    assert!(outcomes[0].failures[0].contains("endless loop"), "{:?}", outcomes[0].failures);
}

#[test]
fn req_plc_007_a_scaled_tag_exchanges_its_raw_value_with_the_program() {
    let scaled = "    type: int16\n    scaling: { raw: [0, 400], engineering: [0, 40] }";
    let mut files = changed(PUMP_TYPE, "    simulate: \"follow:if({instance}.contactor_closed, 8, 0):500ms\"\n    type: float32", scaled);
    let text = files.get_mut(STATION).unwrap();
    *text = text
        .replace("_motor_current : REAL;", "_motor_current : INT;")
        .replace("motor_current := pump_1_motor_current", "motor_current := INT_TO_REAL(pump_1_motor_current) / 10.0")
        .replace("motor_current := pump_2_motor_current", "motor_current := INT_TO_REAL(pump_2_motor_current) / 10.0");
    let run = |current: &str, state: &str| {
        let text = format!(
            "timeline:\n  - {{ t: 0s, set: {{ pump_1.motor_current: {current} }} }}\nassertions:\n  - {{ at: 5s, expect: {{ pump_1.fault.trip: {state} }} }}\n"
        );
        scenario(&mut files.clone(), &text).failures
    };
    assert_eq!(run("12.5", "active"), Vec::<String>::new());
    assert_eq!(run("11.5", "normal"), Vec::<String>::new());
}

#[test]
fn req_plc_011_explain_names_the_variable_and_which_way_it_flows() {
    let files = example();
    let answer = |name: &str| explain(&files, &Query::Ref(name.to_string())).unwrap();
    let fault = answer("pump_1.fault");
    assert_eq!(
        fault.json["plc"],
        serde_json::json!({ "program": "plc/ps_plc/", "variable": "pump_1_fault", "type": "BOOL", "flow": "the program computes it" })
    );
    assert!(fault.text.contains("plc/ps_plc/ variable pump_1_fault : BOOL, the program computes it"), "{}", fault.text);
    assert_eq!(answer("pump_1.motor_current").json["plc"]["flow"], "the program reads it");
    assert_eq!(answer("station.run").json["plc"]["variable"], "station_run");
    let greenhouse = iron_core::project::load(&repo::path("examples/greenhouse")).unwrap();
    assert!(explain(&greenhouse, &Query::Ref("zone_1.air_temperature".into())).unwrap().json.get("plc").is_none());
}

#[test]
fn req_plc_012_every_change_of_a_program_is_left_to_a_person() {
    let edited = changed(PUMP, "PT := T#3s", "PT := T#4s");
    let found = |before: &Files, after: &Files| {
        let changes = equipment::changes(before, after);
        changes.iter().map(|c| serde_json::json!([c.kind, c.name, c.change, c.commands])).collect::<Vec<_>>()
    };
    let expected = |how: &str| [serde_json::json!(["program", PUMP, how, ["station.reset", "station.run"]])];
    assert_eq!(found(&example(), &edited), expected("changed"));
    let mut without = example();
    without.remove(PUMP);
    assert_eq!(found(&without, &example()), expected("added"));
    assert_eq!(found(&example(), &without), expected("removed"));
    assert!(equipment::text(&equipment::changes(&example(), &edited)).contains("PLC program plc/ps_plc/pump.st changed"));
}

#[test]
fn req_agt_015_plc_cycles_stop_at_the_time_limit() {
    let mut files = example();
    files.retain(|file, _| !file.starts_with("test/"));
    files.insert(SCENARIO.to_string(), "assertions:\n  - { at: 1000d, expect: { pump_1.running: false } }\n".to_string());
    let stopped = sim::test(&files, std::time::Duration::from_millis(300)).unwrap();
    assert!(stopped[0].failures[0].contains("time limit"), "{stopped:?}");
}

fn moved(variable: &str, to: &str) -> Files {
    let line = format!("  {variable};\n");
    let mut files = changed(STATION, &line, "");
    let text = files.get_mut(STATION).unwrap();
    *text = text.replacen(&format!("{to}\n"), &format!("{to}\n{line}"), 1);
    files
}

fn line_of(text: &str, part: &str) -> usize {
    text.lines().position(|l| l.contains(part)).unwrap() + 1
}

#[test]
fn req_plc_015_a_variable_in_the_wrong_section_is_an_error_where_it_shows() {
    let dead_protection = moved("pump_2_motor_current : REAL", "VAR_OUTPUT");
    let line = line_of(&dead_protection[STATION], "pump_2_motor_current : REAL");
    assert_eq!(found(&dead_protection), [("IRON-E157", STATION.to_string(), line)]);
    let overwritten = moved("pump_1_fault : BOOL", "VAR_INPUT");
    let line = line_of(&overwritten[STATION], "pump_1_fault := pump_1.fault");
    assert_eq!(found(&overwritten), [("IRON-E154", STATION.to_string(), line)]);
    let forgotten = changed(STATION, "  pump_2_fault := pump_2.fault;\n", "");
    let line = line_of(&forgotten[STATION], "pump_2_fault : BOOL");
    assert_eq!(found(&forgotten), [("IRON-E157", STATION.to_string(), line)]);
    let cleared = changed(STATION, "  started(CLK := station_run);\n", "  started(CLK := station_run);\n  station_reset := FALSE;\n");
    assert_eq!(found(&cleared), [], "a program may clear the request it has served");
}

#[test]
fn req_plc_015_every_way_of_assigning_counts() {
    let assigning = |statement: &str, block: &str| {
        let mut files = changed(STATION, "  pump_2_fault := pump_2.fault;\n", &format!("  {statement}\n"));
        let text = files.get_mut(STATION).unwrap();
        *text = text.replace("  started : R_TRIG;", "  started : R_TRIG;\n  copied : BOOL;");
        if block.starts_with("FUNCTION_BLOCK") {
            *text = text.replace("  copied : BOOL;", "  copy : FB_Copy;");
        }
        files.insert("plc/ps_plc/copy.st".to_string(), block.to_string());
        found(&files)
    };
    let output =
        "FUNCTION_BLOCK FB_Copy\nVAR_INPUT\n  a : BOOL;\nEND_VAR\nVAR_OUTPUT\n  b : BOOL;\nEND_VAR\n  b := a;\nEND_FUNCTION_BLOCK\n";
    let in_out = "FUNCTION F_Copy : BOOL\nVAR_INPUT\n  a : BOOL;\nEND_VAR\nVAR_IN_OUT\n  b : BOOL;\nEND_VAR\n  b := a;\n  F_Copy := a;\nEND_FUNCTION\n";
    assert_eq!(assigning("copy(a := pump_2.fault, b => pump_2_fault);", output), []);
    assert_eq!(assigning("copied := F_Copy(a := pump_2.fault, b := pump_2_fault);", in_out), []);
    assert_eq!(assigning("copy(a := pump_2_fault);", output).iter().map(|d| d.0).collect::<Vec<_>>(), ["IRON-E157"]);
}

#[test]
fn req_plc_006_an_input_the_program_never_reads_is_a_warning() {
    let files = changed(STATION, "motor_current := pump_2_motor_current", "motor_current := pump_1_motor_current");
    let line = line_of(&files[STATION], "pump_2_motor_current : REAL");
    assert_eq!(found(&files), [("IRON-W151", STATION.to_string(), line)]);
}

fn refused(files: &Files, at: &str, said: &str) {
    let report = plc::validate(files);
    let first = &report.diagnostics[0];
    assert_eq!((report.errors(), first.code, first.location.file.as_str()), (1, "IRON-E150", STATION), "{:#?}", report.diagnostics);
    assert_eq!(first.location.line, line_of(&files[STATION], at));
    assert!(first.message.contains(said), "{}", first.message);
}

#[test]
fn req_plc_016_code_the_compiler_cannot_survive_is_refused_at_its_line() {
    let with = |statement: &str| {
        let text = format!("  started(CLK := station_run);\n  {statement}\n");
        changed(STATION, "  started(CLK := station_run);\n", &text)
    };
    let sum = |terms: usize| format!("station_running := 0.0 < 1.0{};", " + pump_1_motor_current".repeat(terms));
    assert_eq!(found(&with(&sum(200))), []);
    refused(&with(&sum(700)), "0.0 < 1.0", "too many operators here: at most 256");
    let ifs = |n: usize| format!("{}started(CLK := FALSE);{}", "IF station_run THEN ".repeat(n), " END_IF;".repeat(n));
    assert_eq!(found(&with(&ifs(100))), []);
    refused(&with(&ifs(5000)), "IF station_run THEN IF", "nests more than");
    refused(&with(&format!("station_running := {}station_run{};", "(".repeat(5000), ")".repeat(5000))), "((((", "nests more than");
    let branches = " ELSIF station_run THEN started(CLK := FALSE);".repeat(2000);
    refused(&with(&format!("IF station_run THEN started(CLK := FALSE);{branches} END_IF;")), "ELSIF station_run", "ELSIF");
    let nested = format!("IF station_run THEN started(CLK := FALSE);{} ELSE ", branches[..branches.len() / 10].trim_end()).repeat(60);
    refused(&with(&format!("{nested}started(CLK := FALSE);{}", " END_IF;".repeat(60))), "IF station_run", "blocks around it");
    refused(&with(&format!("station_running := a{};", ".a".repeat(30))), "a.a.a", "members and subscripts");
    refused(&with(&format!("station_running := {}0{};", "a[".repeat(30), "]".repeat(30))), "a[a[", "members and subscripts");
}

#[test]
fn req_plc_016_an_array_too_large_to_compile_is_refused_before_it_is_expanded() {
    let huge = |declared: &str| changed(STATION, "  started : R_TRIG;", &format!("  started : R_TRIG;\n  {declared}"));
    assert_eq!(found(&huge("log : ARRAY[0..999] OF REAL;")), []);
    refused(&huge("log : ARRAY[0..200000000] OF REAL;"), "PROGRAM Station", "array elements");
    refused(&huge("log : ARRAY[0..999, 0..999] OF TON;"), "PROGRAM Station", "array elements");
    let mut nested = huge("log : Table;");
    let types = "TYPE\n  Row : ARRAY[1..30000] OF REAL;\n  Table : ARRAY[1..30000] OF Row;\nEND_TYPE\n";
    nested.insert("plc/ps_plc/types.st".to_string(), types.to_string());
    let report = plc::validate(&nested);
    assert_eq!(report.errors(), 1, "{:#?}", report.diagnostics);
    assert!(report.diagnostics[0].message.contains("holds more than"), "{}", report.diagnostics[0].message);
}

#[test]
fn req_plc_017_a_variable_at_an_address_is_a_variable_and_nothing_else() {
    let at = |declared: &str| changed(STATION, "  started : R_TRIG;", &format!("  started : R_TRIG;\n{declared}"));
    let door = at("  door AT %IX0.0 : BOOL;");
    assert_eq!(found(&door), [("IRON-W150", STATION.to_string(), line_of(&door[STATION], "door AT"))]);
    refused(&changed(STATION, "started(CLK := station_run)", "started(CLK := %IX0.0)"), "%IX0.0", "without a name");
    for (one, other, shares) in [
        ("%MW0 : INT", "%MW0 : INT", true),
        ("%MW0 : INT", "%MW1 : INT", false),
        ("%MW0 : DINT", "%MW1 : INT", true),
        ("%MW0 : ARRAY[0..3] OF INT", "%MW3 : INT", true),
        ("%MW0 : ARRAY[0..3] OF INT", "%MW4 : INT", false),
        ("%MX2.0 : BOOL", "%MX2.1 : BOOL", false),
        ("%MW1 : INT", "%MX2.1 : BOOL", true),
        ("%MW2 : INT", "%MX2.1 : BOOL", true),
        ("%MD1 : REAL", "%MW2 : INT", true),
        ("%MW0 : STRING(10)", "%MW5 : INT", true),
        ("%IW0 : INT", "%QW0 : INT", false),
        ("%MW0.1.2 : INT", "%QW0 : INT", true),
    ] {
        let files = at(&format!("  one AT {one};\n  other AT {other};"));
        let errors: Vec<_> = plc::validate(&files).diagnostics.into_iter().filter(|d| d.code == "IRON-E150").collect();
        assert_eq!(errors.len(), usize::from(shares), "{one} and {other}: {errors:#?}");
        assert!(errors.iter().all(|d| d.message.contains("share")), "{errors:#?}");
    }
    let assumed = |declared: &str| found(&at(declared)).into_iter().filter(|(code, _, _)| *code == "IRON-W154").collect::<Vec<_>>();
    let neighbours = "  a AT %MW0 : INT;\n  b AT %MW1 : INT;\n  c AT %MW2 : INT;\n  d AT %QW4 : INT;\n  e AT %QW5 : INT;";
    let line = line_of(&at(neighbours)[STATION], "b AT");
    assert_eq!(assumed(neighbours), [("IRON-W154", STATION.to_string(), line)]);
    assert_eq!(assumed("  a AT %MW0 : INT;\n  b AT %MW2 : INT;\n  c AT %MB8 : BYTE;\n  d AT %MB9 : BYTE;"), []);
    let mut inside = example();
    let block = inside[PUMP].replacen("VAR_INPUT", "VAR\n  door AT %IX0.0 : BOOL;\nEND_VAR\nVAR_INPUT", 1);
    inside.insert(PUMP.into(), block);
    assert!(plc::validate(&inside).diagnostics[0].message.contains("inside FUNCTION_BLOCK"));
}

#[test]
fn req_plc_018_files_as_windows_tools_write_them() {
    let dir = TempDir::new("plc-files");
    let site = dir.path().join("site");
    iron_core::project::create(&site, &example()).unwrap();
    let write = |file: &str, bytes: &[u8]| std::fs::write(site.join(file), bytes).unwrap();
    let validate = || found(&iron_core::project::load(&site).unwrap());
    let pump = example()[PUMP].replace('\n', "\r\n");
    write(PUMP, &[b"\xef\xbb\xbf", pump.as_bytes()].concat());
    write("plc/ps_plc/.#pump.st", b"\xff not a program");
    #[cfg(unix)]
    std::os::unix::fs::symlink("someone@host.1234:1", site.join("plc/ps_plc/.#station.st")).unwrap();
    assert_eq!(validate(), []);
    write(PUMP, &[pump.as_bytes(), b"(* \xcd\xe0\xf1\xee\xf1 *)\r\n"].concat());
    assert_eq!(validate(), [("IRON-E150", PUMP.to_string(), pump.lines().count() + 1)]);
}

#[test]
fn req_plc_017_in_out_variables_of_a_block_are_refused() {
    let files = changed(STATION, "END_VAR\nVAR_OUTPUT", "END_VAR\nVAR_IN_OUT\n  shared : INT;\nEND_VAR\nVAR_OUTPUT");
    refused(&files, "shared : INT", "VAR_IN_OUT");
}

#[test]
fn req_plc_003_notation_the_common_tools_write_is_accepted() {
    let mut files =
        changed(PUMP, "  running := contactor AND contactor_closed;", "  // both\n  running := contactor AND contactor_closed;");
    let text = files.get_mut(PUMP).unwrap();
    *text = text.replacen("\nVAR\n", "\nVAR\nEND_VAR\nVAR\n", 1);
    assert!(text.contains("// both") && text.contains("VAR\nEND_VAR"));
    assert_eq!(iron_core::validate(&files).diagnostics, []);
}

fn with_block(source: &str) -> Files {
    let mut files = example();
    files.insert("plc/ps_plc/added.st".into(), source.into());
    files
}

#[test]
fn req_plc_003_a_string_length_in_either_brackets_is_accepted() {
    for length in ["(20)", "[20]"] {
        let files = with_block(&format!(
            "FUNCTION_BLOCK FB_Label\nVAR\n  label : STRING{length} := 'a';\nEND_VAR\nlabel := 'b';\nEND_FUNCTION_BLOCK\n"
        ));
        assert!(iron_core::validate(&files).errors() == 0, "{:#?}", iron_core::validate(&files).diagnostics);
    }
    let foreign = with_block("FUNCTION_BLOCK FB_More EXTENDS FB_Pump\nEND_FUNCTION_BLOCK\n");
    let report = iron_core::validate(&foreign);
    assert!(
        report.errors() > 0 && report.diagnostics.iter().all(|d| !d.hint.contains("--") && !d.message.contains("--")),
        "{:#?}",
        report.diagnostics
    );
}

#[test]
fn req_plc_023_a_program_too_large_to_check_is_refused_before_it_is_compiled() {
    let block = |variables: usize, body: &str| {
        let names: String = (0..variables).map(|n| format!("v{n} : INT;\n")).collect();
        with_block(&format!("FUNCTION_BLOCK FB_Large\nVAR\n{names}END_VAR\n{body}END_FUNCTION_BLOCK\n"))
    };
    let start = std::time::Instant::now();
    for (files, line, said) in [
        (block(1, &" ".repeat(1 << 20)), 5, "larger than 1 MB"),
        (block(1, &"v0:=v0;".repeat(70_000)), 5, "more than 250000 words"),
        (block(20_000, ""), 1, "declares 20000 variables"),
    ] {
        let report = plc::validate(&files);
        assert_eq!(report.errors(), 1, "{:#?}", report.diagnostics);
        let first = &report.diagnostics[0];
        assert_eq!(
            (first.code, first.location.file.as_str(), first.location.line),
            ("IRON-E150", "plc/ps_plc/added.st", line),
            "{first:#?}"
        );
        assert!(first.message.contains(said), "{}", first.message);
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn req_plc_027_code_the_compiler_would_read_again_and_again_is_refused_at_its_line() {
    let with = |statement: &str| {
        let text = format!("  started(CLK := station_run);\n  {statement}\n");
        changed(STATION, "  started(CLK := station_run);\n", &text)
    };
    let terms = " + 1".repeat(60);
    for never_ended in [
        format!("station_running := 1{terms} + cou{}nt{terms};", "(".repeat(104)),
        format!("station_running := {}1 1;", "(".repeat(20)),
        format!("{})x : x))))", "a[1, ".repeat(20)),
        format!("{}started(CLK := );", ";IF station_run THEN".repeat(40)),
        format!("station_running := {}1;", "MAX(1, ".repeat(20)),
    ] {
        let start = std::time::Instant::now();
        refused(&with(&never_ended), &never_ended[..24], "too much is nested");
        assert!(start.elapsed().as_secs() < 30, "{never_ended}: {:?}", start.elapsed());
    }
    let largest_of_ten = format!("station_running := 0 < {}1{};", "MAX(1, ".repeat(9), ")".repeat(9));
    assert_eq!(found(&with(&largest_of_ten)), []);
    let grouped = |depth: usize| format!("station_running := {}station_run{};", "(".repeat(depth), ")".repeat(depth));
    assert_eq!(found(&with(&grouped(11))), []);
}

#[test]
fn req_plc_027_types_the_compiler_would_copy_into_one_another_are_refused() {
    let chain = |length: usize| {
        let links: String = (1..length).map(|n| format!("  S{n} : STRUCT inner : S{}; END_STRUCT;\n", n - 1)).collect();
        with_block(&format!("TYPE\n  S0 : STRUCT value : INT; END_STRUCT;\n{links}END_TYPE\n"))
    };
    assert_eq!(found(&chain(60)), []);
    let report = plc::validate(&chain(3000));
    assert_eq!(report.errors(), 1, "{:#?}", report.diagnostics);
    assert!(report.diagnostics[0].message.contains("more than 250000 variables"), "{:#?}", report.diagnostics);
}

#[test]
fn req_plc_028_a_block_too_long_for_the_compilers_jumps_is_refused_and_not_simulated() {
    let long = |statements: usize| {
        let body = "x := x + y;\nr := r + 1.0;\n".repeat(statements / 2);
        with_block(&format!("FUNCTION_BLOCK FB_Long\nVAR\n  b : BOOL;\n  x : INT;\n  y : INT;\n  r : REAL;\nEND_VAR\nIF b THEN\n{body}END_IF;\nEND_FUNCTION_BLOCK\nFUNCTION_BLOCK FB_Runs\nVAR\n  long : FB_Long;\nEND_VAR\nlong();\nEND_FUNCTION_BLOCK\n"))
    };
    let used = |mut files: Files| {
        let station = files[STATION].replacen("  started : R_TRIG;", "  started : R_TRIG;\n  long : FB_Long;", 1);
        let station = station.replacen("  started(CLK := station_run);\n", "  started(CLK := station_run);\n  long();\n", 1);
        files.insert(STATION.into(), station);
        files
    };
    assert_eq!(found(&used(long(1000))), []);
    for statements in [4_400, 8_800] {
        let report = plc::validate(&used(long(statements)));
        assert_eq!(report.errors(), 1, "{:#?}", report.diagnostics);
        let first = &report.diagnostics[0];
        assert_eq!((first.location.file.as_str(), first.location.line), ("plc/ps_plc/added.st", 1), "{first:#?}");
        assert!(first.message.contains("too much code to simulate; the longest is FB_Long"), "{}", first.message);
    }
}

#[test]
fn req_plc_003_notation_of_existing_programs_keeps_its_meaning() {
    let mut files = example();
    let task = "CONFIGURATION c\nRESOURCE r ON PLC\nTASK t(INTERVAL := T#100ms, PRIORITY := 1);\nPROGRAM m WITH t : Main;\nEND_RESOURCE\nEND_CONFIGURATION\n";
    files.retain(|file, _| !file.starts_with("plc/") && !file.starts_with("test/") && !file.starts_with("config/"));
    files.insert("config/connections.yaml".into(), "p: { host: 192.168.60.20 }\n".into());
    files.insert("config/tags/t.yaml".into(), "r: { v: { source: 'modbus://p/holding/0', type: int32, range: [0, 100] } }\n".into());
    files.insert("plc/p/task.st".into(), task.into());
    let block = "FUNCTION_BLOCK FB_Keep\nVAR_INPUT\n  a : DINT := 7;\nEND_VAR\nVAR_OUTPUT\n  b : DINT;\nEND_VAR\nb := a;\nEND_FUNCTION_BLOCK\nTYPE E : (one := 5, two, three := 9) DINT;\nEND_TYPE\nTYPE S : STRUCT\n  n : DINT;\nEND_STRUCT\nEND_TYPE\nFUNCTION Bump\nVAR_IN_OUT\n  n : DINT;\nEND_VAR\nn := n + 1;\nEND_FUNCTION\n";
    files.insert("plc/p/keep.st".into(), block.into());
    files.insert(
        "plc/p/GVL.st".into(),
        "VAR_GLOBAL CONSTANT\n  limit : DINT := 3;\nEND_VAR\nVAR_GLOBAL PERSISTENT RETAIN\n  total : DINT := 40;\nEND_VAR\n".into(),
    );
    for (body, expected) in [
        ("keep(a := 4); keep(a := , ); r_v := keep.b;", 4),
        ("keep(a := , b => r_v);", 7),
        ("kind := E.two; IF kind = two AND kind <> E.one THEN r_v := 6; END_IF;", 6),
        ("Bump(GVL.total); r_v := GVL.total * 0 + GVL.limit;", 3),
        ("word_1.3 := TRUE; r_v := WORD_TO_DINT(word_1);", 8),
        ("FOR i := 1 TO 5 DO IF i < 5 THEN CONTINUE; END_IF; r_v := r_v * 0 + i; END_FOR;", 5),
        ("r_v := +2; IF r_v = 2 THEN RETURN; END_IF; r_v := 1;", 2),
        ("falling(CLK := FALSE); IF falling.Q THEN r_v := 1; ELSE r_v := 2; END_IF;", 2),
        ("r_v := STRING_TO_DINT('12ab');", 12),
        ("part.n := 11; r_v := part.n;", 11),
        ("r_v := TIME_TO_DINT(TIME()) * 0 + LEN(text_1);", 2),
        ("IF TIME() >= T#1s500ms THEN r_v := 1; ELSE r_v := 2; END_IF;", 1),
    ] {
        let program = format!("PROGRAM Main\nVAR_OUTPUT\n  r_v : DINT;\nEND_VAR\nVAR\n  keep : FB_Keep;\n  kind : E;\n  part : S;\n  word_1 : WORD;\n  i : DINT;\n  falling : F_TRIG;\n  text_1 : STRING(5) := 'ab';\nEND_VAR\n{body}\nEND_PROGRAM\n");
        files.insert("plc/p/main.st".into(), program);
        let text = format!("name: s\ntimeline: []\nassertions:\n  - {{ at: 2s, expect: {{ r.v: {expected} }} }}\n");
        let report = iron_core::validate(&files);
        assert_eq!(report.errors(), 0, "{body}: {:#?}", report.diagnostics);
        let outcome = scenario(&mut files, &text);
        assert!(outcome.passed, "{body}: {:?}", outcome.failures);
    }
}

#[test]
fn req_plc_025_a_list_is_a_name_in_front_of_its_variables() {
    let mut files = example();
    let program = files[STATION].replacen("station_running := ", "GVL.count := GVL . count + 1;\n  station_running := ", 1);
    files.insert(STATION.into(), program.clone());
    files.insert("plc/ps_plc/GVL.st".into(), "{attribute 'qualified_only'}\nVAR_GLOBAL\n  count : INT;\nEND_VAR\n".into());
    assert_eq!(iron_core::validate(&files).errors(), 0, "{:#?}", iron_core::validate(&files).diagnostics);
    let first = |files: &Files| plc::validate(files).diagnostics.first().map(|d| (d.location.line, d.message.clone())).unwrap_or_default();
    let mut hidden = files.clone();
    hidden.insert(STATION.into(), program.replace("  started : R_TRIG;", "  started : R_TRIG;\n  count : INT;"));
    let (line, said) = first(&hidden);
    assert!(
        line == line_of(&hidden[STATION], "GVL.count") && said.contains("GVL.count has the name of a variable declared here"),
        "{line} {said}"
    );
    let mut twice = files.clone();
    twice.insert("plc/ps_plc/GVL_2.st".into(), "VAR_GLOBAL\n  Count : INT;\nEND_VAR\n".into());
    assert!(first(&twice).1.contains("declared in plc/ps_plc/GVL.st too"), "{:?}", first(&twice));
    let mut wrong = files.clone();
    wrong.insert(STATION.into(), program.replace("GVL.count :=", "GVL.cuont :="));
    assert_eq!(first(&wrong).0, line_of(&wrong[STATION], "GVL.cuont"));
}

const QUALIFIED: &str = "{attribute 'qualified_only'}\n";

fn with_a_list(list: &str, line: &str) -> Files {
    let mut files = example();
    let program = files[STATION].replacen("station_running := ", &format!("{line}\n  station_running := "), 1);
    files.insert(STATION.into(), program);
    files.insert("plc/ps_plc/site.st".into(), list.into());
    files
}

fn hints(files: &Files) -> Vec<(String, usize, String)> {
    plc::validate(files).diagnostics.into_iter().map(|d| (d.location.file, d.location.line, d.hint)).collect()
}

#[test]
fn req_plc_029_a_bare_name_of_a_qualified_only_list_is_refused_with_the_name_to_write() {
    let list = |attribute: &str| format!("{attribute}VAR_GLOBAL\n  count : INT;\nEND_VAR\n");
    let bare = |attribute: &str| with_a_list(&list(attribute), "count := site.count + Count;");
    let in_each_spelling =
        [QUALIFIED, "{ATTRIBUTE 'Qualified_Only'}\n", "(* counters *)\n{attribute 'hide'} {attribute 'qualified_only' := ''}\n"];
    for attribute in in_each_spelling {
        let files = bare(attribute);
        let line = line_of(&files[STATION], "count := site.count");
        let found = hints(&files);
        assert_eq!(found.len(), 2, "{attribute}: {found:#?}");
        for (file, at, hint) in found {
            assert_eq!((file.as_str(), at), (STATION, line));
            assert!(hint.starts_with("Write site.count: "), "{hint}");
        }
        assert_eq!(hints(&with_a_list(&list(attribute), "site.count := site.count + SITE.Count;")), []);
        assert!(iron_core::plcopen::export(&files, "ps_plc").is_err());
    }
    for without in ["", "(* {attribute 'qualified_only'} *)\n", "// {attribute 'qualified_only'}\n"] {
        assert_eq!(hints(&bare(without)), [], "{without}");
    }
}

#[test]
fn req_plc_029_a_name_that_means_something_else_is_no_bare_use() {
    let list =
        format!("{QUALIFIED}VAR_GLOBAL CONSTANT\n  a : INT := 1;\n  limit : INT := 2;\n  size : INT := limit;\n  b : INT := 3;\nEND_VAR\n");
    let block = "TYPE T : STRUCT\n  size : INT;\n  b : INT;\nEND_STRUCT\nEND_TYPE\nFUNCTION_BLOCK FB_Own\nVAR_INPUT\n  a, limit : INT;\nEND_VAR\nVAR_OUTPUT\n  b : INT;\nEND_VAR\nVAR\n  t : T := (size := 4, b := 5);\nEND_VAR\n  b := LIMIT(a, limit, t.size);\nEND_FUNCTION_BLOCK\n";
    let mut files = with_a_list(&list, "own(a := site.a, limit := LIMIT(1, 2, 3), b => taken);");
    let program = files[STATION].replacen("  started : R_TRIG;", "  started : R_TRIG;\n  own : FB_Own;\n  taken : INT;", 1);
    files.insert(STATION.into(), program.clone());
    files.insert("plc/ps_plc/own.st".into(), block.into());
    assert_eq!(hints(&files), []);
    files.insert(STATION.into(), program.replace("limit := LIMIT(1, 2, 3)", "limit := limit"));
    assert!(hints(&files)[0].2.starts_with("Write site.limit: "), "{:?}", hints(&files));
    files.insert(STATION.into(), program.replace("  taken : INT;", "  taken : INT;\n  many : ARRAY[1..size] OF INT;"));
    assert!(hints(&files)[0].2.starts_with("Write site.size: "), "{:?}", hints(&files));
}

#[test]
fn req_plc_029_a_value_of_a_qualified_only_enumeration_needs_its_type() {
    let with = |attribute: &str, line: &str| {
        let mut files = with_a_list(&format!("{attribute}TYPE E_Mode : (off, automatic);\nEND_TYPE\n"), line);
        let program = files[STATION].replacen("  started : R_TRIG;", "  started : R_TRIG;\n  mode : E_Mode;", 1);
        files.insert(STATION.into(), program);
        files
    };
    let bare = "mode := automatic;";
    assert_eq!(hints(&with("", bare)), []);
    assert_eq!(hints(&with(QUALIFIED, "mode := E_Mode.automatic;")), []);
    let mut files = with(QUALIFIED, bare);
    let found = hints(&files);
    assert_eq!((found.len(), found[0].1), (1, line_of(&files[STATION], bare)), "{found:#?}");
    assert!(found[0].2.starts_with("Write E_Mode.automatic: the enumeration has"), "{found:#?}");
    files.insert("plc/ps_plc/other.st".into(), "TYPE E_Other : (automatic, by_hand);\nEND_TYPE\n".into());
    assert!(hints(&files).iter().all(|(_, _, hint)| !hint.starts_with("Write E_Mode")), "the bare name is that of E_Other");
}

#[test]
fn req_plc_030_an_undeclared_name_with_a_member_is_answered_with_both_causes() {
    let list = "VAR_GLOBAL\n  count : INT;\nEND_VAR\n";
    let hint = |line: &str| hints(&with_a_list(list, line)).remove(0).2;
    for (line, name) in [("GVL.other := 1;", "GVL"), ("motor.speed := 1;", "motor"), ("station_running := tmr1.Q;", "tmr1")] {
        let both = format!("Declare {name} here. If it is a list of global variables, put its VAR_GLOBAL block in {name}.st: a list is named after its file. IronPLC");
        assert!(hint(line).starts_with(&both), "{}", hint(line));
    }
    let held = hint("GVL.count := 1;");
    assert!(held.contains("named after its file. The list in plc/ps_plc/site.st declares count: write site.count. IronPLC"), "{held}");
    let missing = hint("site.cuont := 1;");
    assert!(missing.starts_with("The list site in plc/ps_plc/site.st has no variable cuont. IronPLC"), "{missing}");
    for line in ["cuont := 1;", "station_running := pmp_1.fault;", "station_running := status.3;"] {
        assert!(hint(line).starts_with("IronPLC"), "{line}: {}", hint(line));
    }
}

#[test]
fn req_plc_030_a_call_through_an_index_is_answered_with_what_to_write() {
    let mut files = changed(STATION, "  started : R_TRIG;", "  started : R_TRIG;\n  edges : ARRAY[1..2] OF R_TRIG;");
    let program = files[STATION].replacen("station_running := ", "edges[1](CLK := station_run);\n  station_running := ", 1);
    files.insert(STATION.into(), program.clone());
    let (_, line, hint) = hints(&files).remove(0);
    assert_eq!(line, line_of(&program, "edges[1]("));
    assert!(hint.starts_with("Declare each instance under a name of its own, such as edges_1 and edges_2"), "{hint}");
    let block = "FUNCTION_BLOCK FB_Edges\nVAR_INPUT\n  e : ARRAY[1..2] OF R_TRIG;\nEND_VAR\nEND_FUNCTION_BLOCK\n";
    let mut nested = files.clone();
    nested.insert("plc/ps_plc/edges.st".into(), block.into());
    let inner =
        program.replace("edges : ARRAY[1..2] OF R_TRIG;", "w : FB_Edges;\n  k : ARRAY[1..2] OF INT;").replace("edges[1](", "w.e[k[1]](");
    nested.insert(STATION.into(), inner);
    let (_, _, inner) = hints(&nested).remove(0);
    assert!(inner.contains("such as e_1 and e_2, and call each by its name: w.e_1(...);"), "{inner}");
    let program = program.replace("edges : ARRAY[1..2] OF R_TRIG;", "edges_1 : R_TRIG;").replace("edges[1](", "edges_1(");
    files.insert(STATION.into(), program);
    assert_eq!(hints(&files), []);
}

const IN_LITERALS: [&str; 15] = ["t", "s", "ms", "m", "h", "d", "e", "us", "ns", "ff", "b", "f", "lt", "e5", "s500ms"];

fn a_list_named_like_literals() -> String {
    let variables: String = IN_LITERALS.iter().map(|name| format!("  {name} : INT;\n")).collect();
    format!("{QUALIFIED}VAR_GLOBAL\n{variables}END_VAR\n")
}

#[test]
fn req_plc_029_a_letter_inside_a_literal_is_no_variable() {
    let literals = [
        ("TIME", "T#2s"),
        ("TIME", "t#100ms"),
        ("TIME", "T#1h30m15s20ms"),
        ("TIME", "TIME#1d_2h"),
        ("TIME", "T#1.5s"),
        ("LTIME", "LTIME#1s500ms"),
        ("DATE", "D#2026-12-23"),
        ("TOD", "TOD#12:30:15"),
        ("DT", "DT#2026-12-23-12:30:15"),
        ("INT", "INT#5"),
        ("INT", "16#FF"),
        ("INT", "2#1010"),
        ("WORD", "WORD#16#FF"),
        ("REAL", "1.0e5"),
        ("REAL", "1.5E-3"),
        ("E_Mode", "E_Mode#off"),
        ("E_Mode", "E_Mode#ms"),
        ("STRING", "'t s ms'"),
    ];
    for (ty, literal) in literals {
        for value in [format!(" := {literal}"), String::new()] {
            let statement = if value.is_empty() { format!("made := {literal};") } else { String::new() };
            let mut files = with_a_list(&a_list_named_like_literals(), &statement);
            let program = files[STATION].replacen("  started : R_TRIG;", &format!("  started : R_TRIG;\n  made : {ty}{value};"), 1);
            files.insert(STATION.into(), program);
            files.insert("plc/ps_plc/mode.st".into(), "TYPE E_Mode : (off, ms);\nEND_TYPE\n".into());
            assert_eq!(hints(&files), [], "{ty} {literal}");
        }
    }
}

#[test]
fn req_plc_029_a_call_of_a_bare_instance_is_refused_and_a_call_of_a_function_is_not() {
    let list = format!("{QUALIFIED}VAR_GLOBAL\n  tmr : TON;\n  limit : INT;\n  twice : INT;\nEND_VAR\n");
    let files = with_a_list(&list, "tmr(IN := TRUE, PT := T#1s);");
    let found = hints(&files);
    assert_eq!((found.len(), found[0].1), (1, line_of(&files[STATION], "tmr(IN")), "{found:#?}");
    assert!(found[0].2.starts_with("Write site.tmr: "), "{found:#?}");
    assert_eq!(hints(&with_a_list(&list, "site.tmr(IN := TRUE, PT := T#1s);")), []);
    let mut calls = with_a_list(&list, "site.limit := LIMIT(1, Twice(n := 2), 3);");
    calls.insert(
        "plc/ps_plc/twice.st".into(),
        "FUNCTION Twice : INT\nVAR_INPUT\n  n : INT;\nEND_VAR\n  Twice := n * 2;\nEND_FUNCTION\n".into(),
    );
    assert_eq!(hints(&calls), []);
}

#[test]
fn req_plc_029_every_place_that_reads_a_bare_name_is_found() {
    let list = format!("{QUALIFIED}VAR_GLOBAL CONSTANT\n  size : INT := 3;\nEND_VAR\nVAR_GLOBAL\n  n : INT;\n  tmr : TON;\nEND_VAR\n");
    let refused = |declared: &str, statement: &str| {
        let mut files = with_a_list(&list, statement);
        let program = files[STATION].replacen(
            "  started : R_TRIG;",
            &format!("  started : R_TRIG;\n  i : INT;\n  many : ARRAY[1..3] OF INT;\n{declared}"),
            1,
        );
        files.insert(STATION.into(), program);
        hints(&files).iter().filter(|(_, _, hint)| hint.starts_with("Write site.")).count()
    };
    for (declared, statement) in [
        ("", "i := n;"),
        ("", "n := 1;"),
        ("", "i := many[n];"),
        ("", "many[n] := 1;"),
        ("", "i := MAX(n, 1);"),
        ("", "i := -n + 1;"),
        ("", "FOR n := 1 TO 3 DO i := 1; END_FOR;"),
        ("", "FOR i := 1 TO n DO i := i; END_FOR;"),
        ("", "WHILE n > 1 DO i := 1; END_WHILE;"),
        ("", "CASE n OF 1: i := 1; END_CASE;"),
        ("", "started(CLK := tmr.Q);"),
        ("", "site.tmr(IN := TRUE, ET => tmr);"),
        ("  other : ARRAY[1..size] OF INT;\n", ""),
        ("  other : INT := size;\n", ""),
        ("  other : STRING(size);\n", ""),
    ] {
        assert_eq!(refused(declared, statement), 1, "{declared}{statement}");
    }
}

fn structured_text_in(dir: &std::path::Path, found: &mut Vec<(String, String)>) {
    let hidden = |name: &str| name.starts_with('.') || ["target", "node_modules", "dist"].contains(&name);
    for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let (path, name) = (entry.path(), entry.file_name().into_string().unwrap());
        if entry.file_type().unwrap().is_dir() {
            if !hidden(&name) {
                structured_text_in(&path, found);
            }
        } else if name.ends_with(".st") {
            found.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
        } else if name.ends_with(".md") {
            let text = std::fs::read_to_string(&path).unwrap();
            let fenced = text.split("```iecst\n").skip(1).filter_map(|rest| rest.split("```").next());
            found.extend(fenced.map(|code| (path.display().to_string(), code.to_string())));
        }
    }
}

#[test]
fn req_plc_029_a_list_named_like_literals_changes_no_program_in_this_repository() {
    let with_the_list = |mut files: Files| {
        files.insert("plc/literals.st".into(), a_list_named_like_literals());
        files
    };
    for example in ["pump_logic", "protected_pump", "booster_station", "booster_station/packages/protected_pump"] {
        let files = iron_core::project::load(&repo::path("examples").join(example)).unwrap();
        assert_eq!(found(&with_the_list(files.clone())), found(&files), "{example}");
        assert_eq!(plc::validate(&files).errors(), 0, "{example}");
    }
    let mut texts = Vec::new();
    ["examples", "docs", "crates", "conformance"].iter().for_each(|dir| structured_text_in(&repo::path(dir), &mut texts));
    assert!(texts.len() > 10, "{}", texts.len());
    for (place, text) in texts {
        let alone: Files = [("config/connections.yaml", "p: { host: 192.168.60.20 }\n"), ("plc/p/alone.st", text.as_str())]
            .map(|(file, text)| (file.to_string(), text.to_string()))
            .into();
        assert_eq!(found(&with_the_list(alone.clone())), found(&alone), "{place}:\n{text}");
    }
}

#[test]
fn req_plc_008_a_tag_beside_a_command_shows_what_the_command_wrote_and_is_not_set() {
    let mut files = example();
    let station = files.get_mut("config/tags/station.yaml").unwrap();
    station.push_str("  run:\n    source: modbus://ps_plc/coil/0x0000\n    type: bool\n");
    let shown =
        "name: s\ntimeline:\n  - { t: 1s, command: { station.run: true } }\nassertions:\n  - { at: 2s, expect: { station.run: true } }\n";
    let outcome = scenario(&mut files, shown);
    assert!(outcome.passed, "{:?}", outcome.failures);
    let outcome = scenario(&mut files, "name: s\ntimeline:\n  - { t: 1s, set: { station.run: true } }\n");
    let expected = "at 1s: 'station.run' shows what a command writes and cannot be set; send the command in the timeline";
    assert!(outcome.failures.contains(&expected.to_string()), "{:?}", outcome.failures);
}
