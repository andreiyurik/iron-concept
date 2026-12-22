use iron_config::schema::{
    FieldSpec, FileKind, Location, ALARM_FIELDS, COMMANDS, CONNECTIONS, DASHBOARDS, HISTORIAN, LIVENESS_FIELDS, NOTIFICATIONS, STEP_FIELDS,
    TAGS, TYPES, WIDGETS,
};
use iron_config::{validate, Files};

fn unknown(kind: &FileKind, body: &str) -> Vec<String> {
    let file = match kind.location {
        Location::Directory(dir) => format!("{dir}a.yaml"),
        Location::File(file) => file.to_string(),
    };
    let report = validate(&Files::from([(file, body.to_string())]));
    report.diagnostics.iter().filter(|d| d.message.starts_with("unknown field")).map(|d| d.location.path.clone()).collect()
}

fn each(fields: &[FieldSpec], kind: &FileKind, body: impl Fn(&str) -> String) {
    for field in fields {
        assert_eq!(unknown(kind, &body(field.name)), Vec::<String>::new(), "{} is in the schema of {}", field.name, kind.what);
    }
    assert_eq!(unknown(kind, &body("not_in_the_schema")).len(), 1, "an unlisted field is refused in {}", kind.what);
}

#[test]
fn every_field_the_schema_lists_is_a_known_field_to_validate() {
    each(TAGS.fields, &TAGS, |f| format!("a:\n  t:\n    {f}: x\n"));
    each(&ALARM_FIELDS, &TAGS, |f| format!("a:\n  t:\n    alarms:\n      high:\n        {f}: x\n"));
    each(COMMANDS.fields, &COMMANDS, |f| format!("a:\n  c:\n    {f}: x\n"));
    each(CONNECTIONS.fields, &CONNECTIONS, |f| format!("h:\n  {f}: x\n"));
    each(TYPES.fields, &TYPES, |f| format!("{f}: x\n"));
    each(DASHBOARDS.fields, &DASHBOARDS, |f| format!("{f}: x\n"));
    for widget in WIDGETS {
        let fields: Vec<FieldSpec> = widget.fields.iter().filter(|f| f.name != "type").copied().collect();
        each(&fields, &DASHBOARDS, |f| format!("widgets: [{{ type: {}, {f}: x }}]\n", widget.name));
    }
    each(HISTORIAN.fields, &HISTORIAN, |f| format!("{f}:\n  raw: 90d\n"));
    each(NOTIFICATIONS.fields, &NOTIFICATIONS, |f| format!("{f}: x\n"));
    each(&LIVENESS_FIELDS, &NOTIFICATIONS, |f| format!("liveness:\n  {f}: x\n"));
    each(&STEP_FIELDS, &NOTIFICATIONS, |f| format!("policies:\n  critical:\n    - {f}: x\n"));
}
