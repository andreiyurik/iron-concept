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
    let instance = "{ type: pump, title: Pump 2, plc: ps_plc, contacts: 0x0010, current: 0x0016, start: 0x0010 }";
    let (before, after) = pump_station_with(&[json!({ "op": "add", "ref": "instances.pump_2", "value": instance })]);
    let told = text(&changes(&before, &after));
    for line in [
        "target: modbus://ps_plc/coil/0x0010",
        "requires_confirm: true",
        "feedback_tag: pump_2.running",
        "source: modbus://ps_plc/discrete/0x0010",
    ] {
        assert!(told.contains(line), "{line}: {told}");
    }
    assert!(told.contains("reaches pump_2.run") && told.contains("also sets cooldown") && !told.contains("(none)"), "{told}");
    let told = text(&changes(&after, &before));
    assert!(told.contains("cooldown: 10s → (none)"), "a removed entry is told whole: {told}");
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
