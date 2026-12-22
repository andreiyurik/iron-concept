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
