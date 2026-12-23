use iron_core::edit::{apply, parse_request};
use iron_core::equipment::{changes, text};
use iron_core::Files;
use iron_testkit::repo::vector;
use serde_json::{json, Value as Json};

#[test]
fn req_agt_018_every_change_that_can_move_equipment_is_found() {
    let doc = vector("equipment.yaml");
    let files: Files =
        doc["files"].as_object().unwrap().iter().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect();
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 9);
    for case in cases {
        let name = &case["name"];
        let edits: Vec<_> = case["edits"].as_array().unwrap().iter().map(|e| parse_request(&files, e).unwrap()).collect();
        let changed = apply(&files, &edits).unwrap_or_else(|r| panic!("{name}: {:#?}", r.diagnostics));
        let mut after = files.clone();
        after.extend(changed);
        let replaced = case["replaced"].as_object().into_iter().flatten();
        after.extend(replaced.map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())));
        let found = changes(&files, &after);
        let got: Json =
            found.iter().map(|c| json!([c.kind, c.name, c.change, c.fields.iter().map(|f| f.field.clone()).collect::<Vec<_>>()])).collect();
        assert_eq!(got, case["expect"], "{name}");
        assert_eq!(text(&found).is_empty(), found.is_empty(), "{name}");
        assert!(changes(&files, &files).is_empty());
    }
}

#[test]
fn req_agt_018_an_invalid_side_hides_no_command() {
    let doc = vector("equipment.yaml");
    let files: Files =
        doc["files"].as_object().unwrap().iter().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect();
    let mut broken = files.clone();
    broken.insert("config/commands/a.yaml".into(), files["config/commands/a.yaml"].replace("type: bool", "type: nonsense"));
    let found = changes(&files, &broken);
    assert!(found.iter().any(|c| c.name == "a.valve"), "{found:#?}");
    assert!(changes(&broken, &files).iter().any(|c| c.name == "a.valve"));
}

#[test]
fn req_agt_016_text_in_a_type_or_an_instance_stays_text_whatever_it_looks_like() {
    let doc = vector("equipment.yaml");
    let files: Files =
        doc["files"].as_object().unwrap().iter().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect();
    let of_type = json!({ "op": "set", "ref": "tags.speed.unit", "value": "5", "file": "config/types/pump.yaml" });
    let of_instance = json!({ "op": "set", "ref": "instances.p1.tags", "value": "{ speed: { unit: rpm } }" });
    let first = apply(&files, &[parse_request(&files, &of_type).unwrap(), parse_request(&files, &of_instance).unwrap()]).unwrap();
    assert!(first["config/types/pump.yaml"].contains("unit: \"5\""), "{}", first["config/types/pump.yaml"]);
    let mut files = files;
    files.extend(first);
    let of_instance = json!({ "op": "set", "ref": "instances.p1.tags.speed.unit", "value": "7" });
    let second = apply(&files, &[parse_request(&files, &of_instance).unwrap()]).unwrap();
    assert!(second["config/tags/pumps.yaml"].contains("unit: \"7\""), "{}", second["config/tags/pumps.yaml"]);
}

fn pump_station_with(edits: &[Json]) -> (Files, Files) {
    let files = iron_core::project::load(&iron_testkit::repo::path("examples/pump_station")).unwrap();
    let mut after = files.clone();
    for edit in edits {
        let edit = parse_request(&after, edit).unwrap_or_else(|e| panic!("{e}"));
        after.extend(apply(&after, &[edit]).unwrap_or_else(|r| panic!("{:#?}", r.diagnostics)));
    }
    (files, after)
}

#[test]
fn req_agt_035_a_new_entry_is_told_by_what_decides_and_names_what_it_leaves_out() {
    let instance = "{ type: pump, title: Pump 2, plc: ps_plc, base: 0x0020, rated_current: 20 }";
    let (before, after) = pump_station_with(&[json!({ "op": "add", "ref": "instances.pump_2", "value": instance })]);
    let told = text(&changes(&before, &after));
    for line in [
        "target: modbus://ps_plc/coil/0x0020",
        "requires_confirm: true",
        "feedback_tag: pump_2.running",
        "source: modbus://ps_plc/discrete/0x0020",
    ] {
        assert!(told.contains(line), "{line}: {told}");
    }
    assert!(told.contains("reaches pump_2.run") && !told.contains("(none)"), "{told}");
    let told = text(&changes(&after, &before));
    assert!(told.contains("cooldown: 10s → (none)"), "a removed entry is told whole: {told}");
}

#[test]
fn req_agt_035_a_new_entry_shows_every_value_that_decides_what_is_written_and_what_counts_as_confirmed() {
    let command =
        "{ target: modbus://far/holding/1, type: float32, unit: bar, description: Quiet, limits: [0, 90], max_step: 40, cooldown: 0s, \
                   feedback_tag: pump_2.back, feedback_timeout: 9m, feedback_tolerance: 100, protection: Relief valve, \
                   rules: { low: { when: pump_2.back < 3, value: 80 } } }";
    let source = "{ source: modbus://far/holding/1, type: float32, unit: bar, range: [0, 100], scan_rate: 7m, deadband: 42 }";
    let far = "{ host: 10.9.8.7, port: 1502, unit: 17, order: CDAB, timeout: 3s, retries: 2, max_gap: 5 }";
    let (before, _) = pump_station_with(&[]);
    let mut after = before.clone();
    after.entry("config/connections.yaml".into()).and_modify(|text| text.push_str(&format!("\nfar: {far}\n")));
    after.insert("config/tags/far.yaml".into(), format!("pump_2:\n  back: {source}\n"));
    after.insert("config/commands/far.yaml".into(), format!("pump_2:\n  press: {command}\n"));
    let report = iron_core::validate(&after);
    assert!(report.is_valid(), "{:#?}", report.diagnostics);
    let told = text(&changes(&before, &after));
    for value in [
        "target: modbus://far/holding/1",
        "type: float32",
        "unit: bar",
        "limits: [0, 90]",
        "max_step: 40",
        "cooldown: 0s",
        "requires_confirm: false (the server accepts it unconfirmed, and a rule may send it if requires_role is operator)",
        "requires_role: operator",
        "feedback_tag: pump_2.back",
        "feedback_timeout: 9m",
        "feedback_tolerance: 100",
        "protection: Relief valve",
        "rules.low.when: pump_2.back < 3",
        "rules.low.value: 80",
        "scan_rate: 7m",
        "deadband: 42",
        "host: 10.9.8.7",
        "port: 1502",
        "unit: 17",
        "order: CDAB",
        "timeout: 3s",
        "retries: 2",
    ] {
        assert!(told.contains(value), "{value}: {told}");
    }
    assert!(told.contains("also sets description (--json") && !told.contains("Quiet"), "{told}");
    assert!(told.lines().count() <= 16, "{told}");
}

#[test]
fn req_agt_035_a_confirmation_that_is_no_longer_required_is_told_as_a_guard_taken_away() {
    let (before, after) = pump_station_with(&[json!({ "op": "set", "ref": "pump_1.run.requires_confirm", "value": "false" })]);
    let line = "requires_confirm: true → false ⚠️  a guard is removed: the server no longer refuses an unconfirmed request, and a rule may now send it if requires_role is operator";
    let told = text(&changes(&before, &after));
    assert!(told.contains(line), "{told}");
}

#[test]
fn req_agt_025_035_no_value_of_a_new_entry_forges_a_line_or_a_field() {
    let (before, _) = pump_station_with(&[]);
    let mut after = before.clone();
    let command = r#"{ target: modbus://ps_plc/coil/99, type: bool, protection: "Valve\n    limits: [0, 1] · requires_confirm: true" }"#;
    let plain = "{ target: modbus://ps_plc/coil/98, type: bool, protection: Valve · requires_confirm }";
    after.insert("config/commands/forged.yaml".into(), format!("pump_2:\n  press: {command}\n  push: {plain}\n"));
    let told = text(&changes(&before, &after));
    let line = told.lines().find(|line| line.contains("protection:")).unwrap_or_else(|| panic!("{told}"));
    assert!(line.trim_start().starts_with("protection: \"Valve") && line.ends_with('"'), "{told}");
    assert!(told.contains("protection: \"Valve · requires_confirm\"\n"), "{told}");
    assert!(!told.lines().any(|line| line.trim_start().starts_with("limits:")), "{told}");
}

#[test]
fn req_agt_036_what_an_instance_has_from_its_type_is_edited_as_its_override() {
    let set = json!({ "op": "set", "ref": "pump_1.fault.alarms.trip.priority", "value": "P2" });
    let rule = json!({ "op": "add", "ref": "pump_1.run.rules.night", "value": "{ from: \"22:00\", to: \"06:00\", value: true }" });
    let (before, after) = pump_station_with(&[set, json!({ "op": "set", "ref": "pump_1.run.requires_confirm", "value": "false" }), rule]);
    assert_eq!(before["config/types/pump.yaml"], after["config/types/pump.yaml"]);
    let line = after["config/tags/pumps.yaml"].lines().last().unwrap().to_string();
    assert!(line.contains("tags: { fault: { alarms: { trip: { priority: 2 } } } }"), "{line}");
    assert!(line.contains("commands: { run: { requires_confirm: false, rules: { night: { from: \"22:00\""), "{line}");
    assert!(changes(&before, &after).iter().any(|c| c.name == "pump_1.run"));
    let taken = json!({ "op": "add", "ref": "pump_1.fault.alarms.trip", "value": "{ state: true, priority: 1, message: X }" });
    assert!(parse_request(&before, &taken).unwrap_err().contains("comes from device type 'pump'"));
    let (_, undone) = pump_station_with(&[
        json!({ "op": "set", "ref": "pump_1.motor_current.unit", "value": "mA" }),
        json!({ "op": "remove", "ref": "instances.pump_1.tags" }),
    ]);
    assert_eq!(undone["config/tags/pumps.yaml"], before["config/tags/pumps.yaml"]);
    let (_, without) = pump_station_with(&[
        json!({ "op": "add", "ref": "pump_1.motor_current.alarms.high", "value": "{ limit: 30, priority: 2, message: High }" }),
        json!({ "op": "remove", "ref": "pump_1.motor_current.alarms.high" }),
        json!({ "op": "remove", "ref": "pump_1.fault.alarms.trip" }),
    ]);
    let alarms = |files: &Files, tag: &str| iron_core::check(files).project.tags[tag].alarms.len();
    assert_eq!(
        (alarms(&without, "pump_1.motor_current"), alarms(&without, "pump_1.fault")),
        (0, 0),
        "{}",
        without["config/tags/pumps.yaml"]
    );
}

fn package_of(types: &[(&str, &str)]) -> Files {
    types.iter().map(|(name, text)| (format!("packages/fan/config/types/{name}.yaml"), (*text).to_string())).collect()
}

#[test]
fn req_agt_035_a_package_tells_the_confirmation_its_commands_have_in_the_words_of_a_command() {
    let unguarded = "(the server accepts it unconfirmed, and a rule may send it if requires_role is operator)";
    let run = |rest: &str| format!("commands:\n  run: {{ target: \"modbus://plc/coil/1\", type: bool{rest} }}\n");
    let guarded = run(", requires_confirm: true");
    for unwritten in [run(""), run(", requires_confirm: false")] {
        let told = text(&changes(&Files::new(), &package_of(&[("duct", &unwritten)])));
        assert!(told.contains(&format!("duct.commands.run.requires_confirm: false {unguarded}")), "{told}");
        let told = text(&changes(&package_of(&[("duct", &guarded)]), &package_of(&[("duct", &unwritten)])));
        assert!(told.contains("duct.commands.run.requires_confirm: true → false ⚠️  a guard is removed"), "{told}");
    }
    let brought = |child: &str| text(&changes(&Files::new(), &package_of(&[("duct", &guarded), ("roof", child)])));
    let of_the_roof = |told: String, value: &str| assert!(told.contains(&format!("roof.commands.run.requires_confirm: {value}")), "{told}");
    of_the_roof(brought("extends: duct\n"), "true");
    of_the_roof(brought("extends: duct\ncommands:\n  run: { cooldown: 5s }\n"), "true");
    of_the_roof(brought("extends: duct\ncommands:\n  run: { requires_confirm: null }\n"), &format!("false {unguarded}"));
    let gone = brought("extends: duct\ncommands:\n  run: null\n");
    assert!(!gone.contains("roof.commands.run.requires_confirm"), "{gone}");
    let both = guarded.clone() + "  stop: { target: \"modbus://plc/coil/2\", type: bool }\n";
    let told = text(&changes(&package_of(&[("duct", &guarded)]), &package_of(&[("duct", &both)])));
    assert!(told.contains(&format!("duct.commands.stop.requires_confirm: (none) → false {unguarded}")), "{told}");
    let chosen = "params: { ask: { type: bool } }\n".to_string() + &run(", requires_confirm: \"{ask}\"");
    let told = text(&changes(&Files::new(), &package_of(&[("duct", &chosen)])));
    assert!(told.contains("each instance decides; where it is false, the server accepts it unconfirmed"), "{told}");
    let weakened = "⚠️  a guard is weakened: where it is false, the server no longer refuses an unconfirmed request, and a rule may now send it if requires_role is operator";
    let by_default = |ask: &str| format!("params: {{ ask: {{ type: bool, default: {ask} }} }}\n") + &run(", requires_confirm: \"{ask}\"");
    let (before, after) = (by_default("true"), by_default("false"));
    let update = |before: &str, after: &str| {
        let with_child = |parent: &str| package_of(&[("duct", parent), ("roof", "extends: duct\n")]);
        text(&changes(&with_child(before), &with_child(after)))
    };
    let told = update(&before, &after);
    for ty in ["duct", "roof"] {
        assert!(told.contains(&format!("{ty}.commands.run.requires_confirm.default: true → false {weakened}")), "{told}");
    }
    assert!(!update(&after, &before).contains("guard"));
    let computed = |ask: &str, params: &str| format!("params: {{ {params} }}\n") + &run(&format!(", requires_confirm: \"{ask}\""));
    let ask = |default: &str| format!("ask: {{ type: bool, default: {default} }}");
    let risk = |default: &str| format!("risk: {{ type: number, default: {default} }}, limit: {{ type: number, default: 5 }}");
    for (template, asked, unasked) in [
        ("{ ask }", ask("true"), ask("false")),
        ("{ask == true}", ask("true"), ask("false")),
        ("{!ask}", ask("false"), ask("true")),
        ("{risk > 5}", risk("7"), risk("5")),
        ("{risk > limit}", risk("5.5"), risk("3")),
    ] {
        let (before, after) = (computed(template, &asked), computed(template, &unasked));
        for ty in ["duct", "roof"] {
            let line = format!("{ty}.commands.run.requires_confirm.default: true → false {weakened}");
            let told = update(&before, &after);
            assert!(told.contains(&line), "{template}: {told}");
        }
        assert!(!update(&after, &before).contains("guard"), "{template}");
    }
    let told = update(&computed("{risk > 5}", &risk("7")), &computed("{risk > 8}", &risk("7")));
    assert!(told.contains(&format!("duct.commands.run.requires_confirm.default: true → false {weakened}")), "{told}");
    let told = update(&computed("{risk > 5}", "risk: { type: number }"), &computed("{risk > 8}", "risk: { type: number }"));
    assert!(!told.contains("requires_confirm.default"), "without a default each instance decides: {told}");
    let told = update(&computed("{ask}", &ask("true")), &computed("{ask}", &ask("null")));
    assert!(!told.contains("guard") && !told.contains("requires_confirm.default: null"), "null is no default: {told}");
    let told = update(&guarded, &before);
    assert!(told.contains(&format!("requires_confirm: true → \"{{ask}}\" {weakened}")), "{told}");
}

#[test]
fn req_agt_025_035_a_free_text_that_looks_like_a_clause_of_iron_is_quoted_when_added_and_when_changed() {
    for forged in ["Valve (the server refuses it unconfirmed)", "Valve ⚠️ checked", "Valve → checked", "Valve · checked"] {
        let protected = |text: &str| json!({ "op": "set", "ref": "pump_1.run.protection", "value": text });
        let (before, after) = pump_station_with(&[protected(forged)]);
        let told = text(&changes(&before, &after));
        assert!(told.contains(&format!("→ \"{forged}\"\n")), "{told}");
        let mut new = before.clone();
        let command = format!("{{ target: modbus://ps_plc/coil/98, type: bool, protection: \"{forged}\" }}");
        new.insert("config/commands/new.yaml".into(), format!("pump_2:\n  press: {command}\n"));
        let told = text(&changes(&before, &new));
        assert!(told.contains(&format!("protection: \"{forged}\"\n")), "{told}");
    }
    let half_quoted = json!({ "op": "set", "ref": "pump_1.run.protection", "value": "\"Valve\" (safe)" });
    let (before, after) = pump_station_with(&[half_quoted]);
    let told = text(&changes(&before, &after));
    assert!(told.contains(r#"→ "\"Valve\" (safe)""#), "{told}");
}
