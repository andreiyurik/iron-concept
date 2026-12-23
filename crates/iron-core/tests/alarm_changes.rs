use iron_core::alarm_changes::{alarm_changes, text, AlarmChange};
use iron_core::edit::{apply, parse_request};
use iron_core::Files;
use iron_testkit::repo::vector;
use serde_json::{json, Map, Value as Json};

fn shown(change: &AlarmChange) -> Json {
    let fields: Map<String, Json> = change
        .fields
        .iter()
        .map(|f| {
            let mut told = vec![json!(f.field.before), json!(f.field.after)];
            told.extend(f.weaker.map(|why| json!(why)));
            (f.field.field.clone(), Json::Array(told))
        })
        .collect();
    let mut shown =
        json!({ "change": change.change, "weaker": change.weaker, "causes": change.causes, "alarms": change.alarms, "fields": fields });
    if let Some(because) = change.because {
        shown["because"] = json!(because);
    }
    shown
}

#[test]
fn req_cli_042_every_alarm_that_changed_is_found_from_the_effective_tags_and_grouped_by_cause() {
    let doc = vector("alarm-changes.yaml");
    let files: Files =
        doc["files"].as_object().unwrap().iter().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect();
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    assert!(alarm_changes(&files, &files).is_empty());
    for case in cases {
        let name = &case["name"];
        let mut after = files.clone();
        for edit in case["edits"].as_array().unwrap() {
            let edit = parse_request(&after, edit).unwrap_or_else(|e| panic!("{name}: {e}"));
            after.extend(apply(&after, &[edit]).unwrap_or_else(|r| panic!("{name}: {:#?}", r.diagnostics)));
        }
        let replaced = case["replaced"].as_object().into_iter().flatten();
        after.extend(replaced.map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())));
        let found = alarm_changes(&files, &after);
        let got: Json = found.iter().map(shown).collect();
        assert_eq!(got, case["expect"], "{name}: {got:#}");
        let told = text(&found);
        assert_eq!(told.contains("weaker or gone"), found.iter().any(|c| c.weaker), "{told}");
        assert!(found.iter().flat_map(|c| &c.fields).all(|f| told.contains(&format!("    {}: ", f.field.field))), "{told}");
    }
}
