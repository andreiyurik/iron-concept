use iron_core::alarm_changes::{alarm_changes, text, AlarmChange, Values, Verdict};
use iron_core::edit::{apply, parse_request};
use iron_core::Files;
use iron_testkit::repo::vector;
use serde_json::{json, Map, Value as Json};

fn values(values: &Values) -> Json {
    let fields: Map<String, Json> = values
        .fields
        .iter()
        .map(|f| {
            let mut told = vec![json!(f.field.before), json!(f.field.after)];
            told.extend(f.weaker.map(|why| json!(why)));
            (f.field.field.clone(), Json::Array(told))
        })
        .collect();
    json!({ "alarms": values.alarms, "fields": fields })
}

fn shown(change: &AlarmChange) -> Json {
    let mut shown = match &change.values[..] {
        [one] => values(one),
        many => json!({ "values": many.iter().map(values).collect::<Vec<_>>() }),
    };
    shown["change"] = json!(change.change);
    shown["verdict"] = json!(change.verdict);
    shown["causes"] = json!(change.causes);
    if let Some(because) = change.because {
        shown["because"] = json!(because);
    }
    shown
}

#[test]
fn req_cli_042_043_044_every_alarm_that_changed_is_found_from_the_effective_tags_and_grouped_by_cause() {
    let doc = vector("alarm-changes.yaml");
    let files = |files: &Json| -> Files {
        files.as_object().into_iter().flatten().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect()
    };
    let before = files(&doc["files"]);
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 15);
    assert_eq!(alarm_changes(&before, &before), Ok(Vec::new()));
    for case in cases {
        let name = &case["name"];
        let mut after = before.clone();
        for edit in case["edits"].as_array().into_iter().flatten() {
            let edit = parse_request(&after, edit).unwrap_or_else(|e| panic!("{name}: {e}"));
            after.extend(apply(&after, &[edit]).unwrap_or_else(|r| panic!("{name}: {:#?}", r.diagnostics)));
        }
        after.extend(files(&case["replaced"]));
        let result = alarm_changes(&before, &after);
        let told = text(&result);
        if let Some(code) = case["not_compared"].as_str() {
            for (version, result) in [("later", result), ("earlier", alarm_changes(&after, &before))] {
                let told = text(&result);
                assert!(told.lines().count() == 1 && told.contains(&format!("the {version} version")) && told.contains(code), "{told}");
                assert_eq!(result.unwrap_err()[0].first_error.code, code, "{name}");
            }
            continue;
        }
        let found = result.unwrap_or_else(|e| panic!("{name}: {e:#?}"));
        let got: Json = found.iter().map(shown).collect();
        assert_eq!(got, case["expect"], "{name}: {got:#}");
        for (verdict, title) in
            [(Verdict::Weaker, "weaker or gone:"), (Verdict::Check, "check whether they still"), (Verdict::NotWeaker, "not weaker:")]
        {
            assert_eq!(told.contains(title), found.iter().any(|c| c.verdict == verdict), "{told}");
        }
        assert!(found.iter().flat_map(|c| &c.fields).all(|field| told.contains(&format!("    {field}: "))), "{told}");
    }
}

#[test]
fn req_cli_042_a_change_that_differs_on_every_one_of_500_instances_is_one_group_with_the_weakest_shown() {
    let version = |limit: &str, message: &str| -> Files {
        let alarm = format!("{{ limit: \"{limit}\", priority: 2, message: \"{message}\" }}");
        let tag = format!(
            "{{ source: \"modbus://plc/holding/{{base}}\", type: float32, unit: A, range: [0, 9000], alarms: {{ high: {alarm} }} }}"
        );
        let instances: String = (0..500).map(|i| format!("  p{i}: {{ type: pump, base: {}, title: Pump {i} }}\n", i * 2)).collect();
        [
            ("config/connections.yaml", "plc: { host: 10.0.0.1 }\n".to_string()),
            (
                "config/types/pump.yaml",
                format!("params:\n  base: {{ type: integer }}\n  title: {{ type: text }}\ntags:\n  current: {tag}\n"),
            ),
            ("config/tags/pumps.yaml", format!("instances:\n{instances}")),
        ]
        .map(|(file, text)| (file.to_string(), text))
        .into()
    };
    let (before, after) = (version("{base + 1}", "{title} hot"), version("{base * 2 + 1}", "{title} is hot"));
    let result = alarm_changes(&before, &after);
    let told = text(&result);
    assert!(told.lines().count() <= 20, "{told}");
    assert!(told.contains("500 alarms weaker or gone") || told.contains("499 alarms weaker or gone"), "{told}");
    assert!(told.contains("p499.current.high") && told.contains("limit: 999 → 1997"), "the largest step is among the examples: {told}");
    assert!(told.contains("more with other values (--json lists them)"), "{told}");
    let found = result.unwrap();
    assert_eq!(found.iter().map(|c| c.count).sum::<usize>(), 500);
    assert_eq!(found.iter().flat_map(|c| &c.values).flat_map(|v| &v.alarms).count(), 500, "the JSON names every alarm");
}
