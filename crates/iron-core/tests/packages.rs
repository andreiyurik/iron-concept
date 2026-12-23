use iron_core::ops::{find, run, Answer, Context, EquipmentChanges, Outcome, Scope};
use iron_core::package::{self, Source};
use iron_core::{equipment, project, Files};
use iron_testkit::dir::TempDir;
use iron_testkit::repo::{path, vector};
use serde_json::{json, Value as Json};
use std::path::Path;

const ONE_TAG: &str = "a: { x: { source: \"sim://step:false:true:5s\", type: bool } }\n";

fn write(root: &Path, files: &Files) {
    for (file, text) in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn texts(value: &Json) -> Files {
    value.as_object().unwrap().iter().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect()
}

fn list(value: &Json) -> Vec<&str> {
    value.as_array().into_iter().flatten().map(|v| v.as_str().unwrap()).collect()
}

fn package_op(root: &Path, args: &Json) -> Result<Outcome, String> {
    let context = Context::new(Scope::Cli(root), None, EquipmentChanges::AcceptedBy(|_| Answer::Accepted));
    run(find("package").unwrap(), &context, args.as_object().unwrap())
}

fn found(diagnostics: &Json) -> Json {
    diagnostics.as_array().unwrap().iter().map(|d| json!([d["code"], d["location"]["file"]])).collect()
}

#[test]
fn req_pkg_013_only_a_protected_address_or_a_directory_is_a_source() {
    let doc = vector("packages.yaml");
    let sources = doc["sources"].as_array().unwrap();
    assert!(sources.len() >= 20);
    for case in sources {
        let is = match Source::parse(case["source"].as_str().unwrap()) {
            Ok(Source::Remote(_)) => "remote",
            Ok(Source::LocalRepository(_)) => "local",
            Ok(Source::Directory(_)) => "directory",
            Err(why) => {
                assert!(!why.contains("secret@"), "{why}");
                "refused"
            }
        };
        assert_eq!(is, case["is"], "{case}");
    }
}

#[test]
fn req_pkg_002_003_004_007_012_install_vectors() {
    let doc = vector("packages.yaml");
    for case in doc["installs"].as_array().unwrap() {
        let name = &case["name"];
        let dir = TempDir::new("package-install");
        write(&dir.join("fan"), &texts(&case["files"]));
        let site = dir.join("site");
        write(&site, &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
        let before = project::load(&site).unwrap();
        let done = package_op(&site, &json!({ "action": "add", "name": "../fan" })).unwrap();
        if let Some(refused) = case.get("refused") {
            assert_eq!(&found(&done.json["diagnostics"]), refused, "{name}: {}", done.text);
            assert_eq!((done.ok, &done.json["written"]), (false, &json!([])), "{name}");
            assert_eq!(project::load(&site).unwrap(), before, "{name}");
            assert!(!site.join("packages").exists(), "{name}");
            continue;
        }
        assert!(done.ok, "{name}: {}", done.text);
        assert_eq!(done.json["left_out"], case["left_out"], "{name}");
        let after = project::load(&site).unwrap();
        let inside = package::contents(&after, "fan");
        assert_eq!(inside.keys().map(String::as_str).collect::<Vec<_>>(), list(&case["installed"]), "{name}");
        assert!(inside.iter().all(|(file, text)| case["files"][file] == **text), "{name}");
        assert!(!site.join("packages/fan/AGENTS.md").exists());
        assert_eq!(found(&json!(iron_core::validate(&after).diagnostics)), json!([]), "{name}");
    }
}

#[test]
fn req_pkg_002_003_005_006_009_project_vectors() {
    let doc = vector("packages.yaml");
    for case in doc["projects"].as_array().unwrap() {
        let name = &case["name"];
        let mut files = texts(&case["files"]);
        let hash = package::hash(&package::contents(&files, "fan"));
        files.values_mut().for_each(|text| *text = text.replace("HASH", &hash));
        let checked = iron_core::plc::check(&files);
        assert_eq!(&found(&json!(checked.report.diagnostics)), &case["expect"], "{name}: {}", checked.report.text());
        if case.get("tags").is_some() {
            let project = checked.project;
            assert_eq!(project.tags.keys().map(|t| t.as_str()).collect::<Vec<_>>(), list(&case["tags"]), "{name}");
            assert_eq!(project.commands.keys().map(|c| c.as_str()).collect::<Vec<_>>(), list(&case["commands"]), "{name}");
            assert!(project.connections.is_empty(), "{name}");
        }
    }
}

#[test]
fn req_pkg_001_a_project_without_packages_shows_none() {
    let files = project::load(&path("examples/greenhouse")).unwrap();
    let manifest = iron_core::manifest::build(&files).unwrap().to_json();
    assert!(manifest.get("packages").is_none());
    assert!(!manifest.to_string().contains("\"package\""));
    assert_eq!(package::check(&files), []);
    let dir = TempDir::new("no-packages");
    write(dir.path(), &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
    let done = package_op(dir.path(), &json!({ "action": "list" })).unwrap();
    assert_eq!(done.json, json!({ "status": "ok", "packages": [] }));
    assert_eq!(dir.names(), ["config"]);
}

#[test]
fn req_pkg_012_too_many_files_or_too_many_bytes_are_refused_before_they_are_read() {
    let dir = TempDir::new("package-limits");
    let site = dir.join("site");
    write(&site, &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
    let base: Files =
        [("package.yaml".to_string(), "name: fan\n".to_string()), ("config/types/fan.yaml".to_string(), "tags: {}\n".to_string())].into();
    let refused = |name: &str, more: Files| {
        write(&dir.join(name), &base);
        write(&dir.join(name), &more);
        let done = package_op(&site, &json!({ "action": "add", "name": format!("../{name}") })).unwrap();
        assert_eq!(found(&done.json["diagnostics"]), json!([["IRON-E177", "package.yaml"]]), "{name}: {}", done.text);
        assert!(!site.join("packages").exists());
    };
    let large = usize::try_from(package::MAX_BYTES).unwrap();
    refused("large", [("README.md".to_string(), "x".repeat(large))].into());
    refused("many", (0..package::MAX_FILES).map(|i| (format!("plc/bench/f{i}.st"), String::new())).collect());
}

#[cfg(unix)]
#[test]
fn req_pkg_012_a_link_or_a_pipe_in_a_directory_is_refused_and_never_followed() {
    let dir = TempDir::new("package-links");
    let site = dir.join("site");
    write(&site, &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
    std::fs::write(dir.join("secret.yaml"), "password: x\n").unwrap();
    for (name, link) in [("file", "config/types/fan_x.yaml"), ("tree", "plc"), ("text", "README.md")] {
        let fan = dir.join(name);
        write(
            &fan,
            &[("package.yaml".to_string(), "name: fan\n".to_string()), ("config/types/fan.yaml".to_string(), "tags: {}\n".to_string())]
                .into(),
        );
        std::os::unix::fs::symlink(dir.join("secret.yaml"), fan.join(link)).unwrap();
        let done = package_op(&site, &json!({ "action": "add", "name": format!("../{name}") })).unwrap();
        assert_eq!(found(&done.json["diagnostics"]), json!([["IRON-E177", link]]), "{}", done.text);
        assert!(!done.text.contains("password"));
    }
    let fan = dir.join("pipe");
    write(
        &fan,
        &[("package.yaml".to_string(), "name: fan\n".to_string()), ("config/types/fan.yaml".to_string(), "tags: {}\n".to_string())].into(),
    );
    assert!(std::process::Command::new("mkfifo").arg(fan.join("config/types/fan_x.yaml")).status().unwrap().success());
    let done = package_op(&site, &json!({ "action": "add", "name": "../pipe" })).unwrap();
    assert_eq!(found(&done.json["diagnostics"]), json!([["IRON-E177", "config/types/fan_x.yaml"]]), "{}", done.text);
}

#[test]
fn req_pkg_016_a_package_with_commands_or_blocks_can_move_equipment_and_its_changes_name_the_field() {
    let files = project::load(&path("examples/booster_station")).unwrap();
    let mut without = files.clone();
    without.retain(|file, _| !file.starts_with("packages/") && !file.ends_with("pumps.yaml"));
    let mut only_added = files.clone();
    only_added.retain(|file, _| !file.ends_with("pumps.yaml"));
    let added = equipment::changes(&without, &only_added);
    let package = added.iter().find(|c| c.kind == equipment::Kind::Package).unwrap();
    assert_eq!((package.name.as_str(), package.change), ("protected_pump", equipment::How::Added));
    let field = |change: &equipment::Change, name: &str| change.fields.iter().any(|f| f.field == name);
    assert!(field(package, "protected_pump.commands.run.target") && field(package, "plc/protected_pump.st"), "{package:#?}");

    let ty = "packages/protected_pump/config/types/protected_pump.yaml";
    let mut wider = files.clone();
    wider.insert(ty.into(), files[ty].replace("cooldown: 10s", "cooldown: 1s"));
    let changed = equipment::changes(&files, &wider);
    let of = |name: &str| changed.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}: {changed:#?}"));
    assert!(field(of("pump_1.run"), "cooldown") && field(of("pump_2.run"), "cooldown"));
    assert!(field(of("protected_pump"), "protected_pump.commands.run.cooldown"));

    let mut words = files.clone();
    words.insert(ty.into(), files[ty].replace("Suction pressure or level switch", "Level switch"));
    assert_ne!(words[ty], files[ty]);
    assert_eq!(equipment::changes(&files, &words), []);
}

#[test]
fn req_pkg_019_files_of_a_package_are_edited_by_no_operation() {
    let files = project::load(&path("examples/booster_station")).unwrap();
    let edit = |edit: Json| {
        let edit = iron_core::edit::parse_request(&files, &edit)?;
        iron_core::edit::apply(&files, &[edit]).map_err(|report| report.text())
    };
    let ty = "packages/protected_pump/config/types/protected_pump.yaml";
    let named = edit(json!({ "op": "set", "ref": "commands.run.cooldown", "value": "1s", "file": ty })).unwrap_err();
    assert!(named.contains("IRON-E070") && named.contains("override"), "{named}");
    let searched = edit(json!({ "op": "set", "ref": "commands.run.cooldown", "value": "1s" })).unwrap_err();
    assert!(searched.contains("nothing named"), "{searched}");
    let alarm = iron_core::generate::Primitive::find("alarm").unwrap();
    let fields = [("limit", "9"), ("priority", "2"), ("message", "x")].map(|(k, v)| (k.to_string(), v.to_string()));
    let generate = |name: &str| {
        let request = iron_core::generate::Request::new(alarm, name, &fields.clone().into()).unwrap();
        iron_core::generate::generate(&files, &request)
    };
    let written = generate("pump_1.motor_current.low").unwrap();
    assert_eq!(written.changed.keys().collect::<Vec<_>>(), ["config/tags/pumps.yaml"]);
    let refused = generate("pump_1.motor_current.high").unwrap_err().text();
    assert!(
        refused.contains("package 'protected_pump'") && refused.contains("iron edit set pump_1.motor_current.alarms.high"),
        "{refused}"
    );
}

#[test]
fn req_pkg_005_blocks_of_a_package_are_compiled_with_the_projects_program_and_its_bench_is_not() {
    let files = project::load(&path("examples/booster_station")).unwrap();
    let checked = iron_core::plc::check(&files);
    assert!(checked.report.is_valid(), "{}", checked.report.text());
    assert_eq!(checked.logic.iter().map(|l| l.connection.as_str()).collect::<Vec<_>>(), ["ps_plc"]);
    let site = iron_config::check(&iron_config::load(&path("examples/booster_station")).unwrap());
    assert!(site.report.is_valid() && site.project.connections.keys().eq(["ps_plc"]));
    assert_eq!(
        site.project.commands.keys().map(|c| c.as_str()).collect::<Vec<_>>(),
        ["pump_1.reset", "pump_1.run", "pump_2.reset", "pump_2.run"]
    );
    let mut without = files.clone();
    without.remove("packages/protected_pump/plc/protected_pump.st");
    assert!(iron_core::validate(&without).text().contains("plc/ps_plc/station.st"));
    let mut twice = files.clone();
    twice.insert("plc/ps_plc/own.st".into(), files["packages/protected_pump/plc/protected_pump.st"].clone());
    let clash = iron_core::validate(&twice);
    assert!(!clash.is_valid());
    assert!(clash.diagnostics.iter().any(|d| d.message.contains("FB_ProtectedPump")), "{}", clash.text());
}

#[test]
fn req_pkg_012_req_plc_024_a_package_brings_the_names_of_its_bench_and_no_other_yaml_beside_a_program() {
    let dir = TempDir::new("package-names");
    let mut pump = project::load(&path("examples/protected_pump")).unwrap();
    let bench = pump["plc/bench/bench.st"].replace("pump_running", "xRunning");
    pump.insert("plc/bench/bench.st".into(), bench);
    pump.insert("plc/bench/names.yaml".into(), "pump.running: xRunning\n".into());
    pump.insert("plc/bench/notes.yaml".into(), "a: b\n".into());
    write(&dir.join("pump"), &pump);
    let site = dir.join("site");
    write(&site, &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
    let added = package_op(&site, &json!({ "action": "add", "name": "../pump" })).unwrap();
    assert!(added.ok, "{}", added.text);
    let installed = project::load(&site).unwrap();
    assert!(installed.contains_key("packages/protected_pump/plc/bench/names.yaml"));
    assert!(!installed.contains_key("packages/protected_pump/plc/bench/notes.yaml"));
    assert_eq!(iron_core::validate(&installed).errors(), 0, "{}", iron_core::validate(&installed).text());
    let outcomes = iron_core::sim::test(&installed, iron_core::sim::TIME_LIMIT).unwrap();
    assert!(outcomes.len() == 5 && outcomes.iter().all(|o| o.passed), "{outcomes:#?}");
}

#[test]
fn req_pkg_007_the_example_holds_the_example_package_as_it_is() {
    let station = project::load(&path("examples/booster_station")).unwrap();
    let pump = project::load(&path("examples/protected_pump")).unwrap();
    let installed = package::contents(&station, "protected_pump");
    let differing: Vec<_> = pump.iter().filter(|(file, text)| installed.get(*file) != Some(text)).map(|(file, _)| file).collect();
    assert!(differing.is_empty(), "run `iron package update protected_pump` in examples/booster_station: {differing:?}");
    assert_eq!(iron_core::validate(&station).diagnostics, []);
    assert_eq!(iron_core::validate(&pump).diagnostics, []);
}

#[test]
fn req_pkg_022_a_package_that_would_take_long_to_check_is_refused_quickly() {
    let dir = TempDir::new("package-bombs");
    let site = dir.join("site");
    write(&site, &[("config/tags/a.yaml".to_string(), ONE_TAG.to_string())].into());
    let one = "tags: {}\n".to_string();
    let tags: String = (0..700).map(|i| format!("  t{i}: {{ source: \"sim://step:false:true:5s\", type: bool }}\n")).collect();
    let instances: String = (0..9_000).map(|i| format!("  i{i}: {{ type: fan }}\n")).collect();
    let keys: String = (0..30_000).map(|i| format!("k{i}:\n")).collect();
    let texts = |length: usize, message: String, alarms: &[String]| -> Files {
        let messages: String =
            alarms.iter().map(|name| format!("      {name}: {{ limit: 1, priority: 3, message: \"{message}\" }}\n")).collect();
        let head = format!("params:\n  t: {{ default: {} }}\ntags:\n", "x".repeat(length));
        let tag = "  s:\n    source: \"sim://sine:0:9:5s\"\n    type: float32\n    range: [0, 9]\n    alarms:\n";
        let instances: String = (0..100).map(|i| format!("  i{i}: {{ type: fan }}\n")).collect();
        [
            ("config/types/fan.yaml".into(), format!("{head}{tag}{messages}")),
            ("config/tags/b.yaml".into(), format!("instances:\n{instances}")),
        ]
        .into()
    };
    let instances_of_nothing: String = (0..5_000).map(|i| format!("  i{i}: {{ type: fan }}\n")).collect();
    let bombs: [(&str, Files); 9] = [
        ("one long text", texts(20_000, "{t}".repeat(3_000), &["high".to_string()])),
        ("many texts", texts(9_000, "{t}".into(), &(0..300).map(|i| format!("a{i}")).collect::<Vec<_>>())),
        (
            "defaults",
            [
                ("config/types/fan.yaml".into(), format!("params:\n  t: {{ default: {} }}\ntags: {{}}\n", "x".repeat(100_000))),
                ("config/tags/b.yaml".into(), format!("instances:\n{instances_of_nothing}")),
            ]
            .into(),
        ),
        (
            "comments",
            [
                ("config/types/fan.yaml".into(), one.clone()),
                ("plc/fan.st".into(), "(*".repeat(100_000)),
                ("plc/bench/main.st".into(), String::new()),
            ]
            .into(),
        ),
        ("open", [("config/types/fan.yaml".into(), format!("tags: {}", "[".repeat(10_000)))].into()),
        ("closed", [("config/types/fan.yaml".into(), format!("tags: {}{}", "[".repeat(5_000), "]".repeat(5_000)))].into()),
        ("anchors", [("config/types/fan.yaml".into(), format!("tags: [{}]", "&b 1,".repeat(40_000)))].into()),
        ("keys", [("config/types/fan.yaml".into(), one.clone()), ("config/connections.yaml".into(), keys)].into()),
        (
            "instances",
            [("config/types/fan.yaml".into(), format!("tags:\n{tags}")), ("config/tags/b.yaml".into(), format!("instances:\n{instances}"))]
                .into(),
        ),
    ];
    for (name, files) in bombs {
        write(&dir.join(name), &files);
        write(&dir.join(name), &[("package.yaml".to_string(), "name: fan\n".to_string())].into());
        let started = std::time::Instant::now();
        let done = package_op(&site, &json!({ "action": "add", "name": format!("../{name}") }));
        let took = started.elapsed();
        assert!(done.map_or(true, |done| !done.ok), "{name}");
        assert!(took < std::time::Duration::from_secs(25), "{name}: {took:?}");
        assert!(!site.join("packages").exists(), "{name}");
    }
}

#[test]
fn req_plc_019_req_pkg_019_a_packages_block_goes_to_the_plc_tool_and_no_import_changes_it() {
    let files = project::load(&path("examples/booster_station")).unwrap();
    let xml = iron_core::plcopen::export(&files, "ps_plc").unwrap_or_else(|found| panic!("{found:#?}")).xml;
    assert!(xml.contains("FB_ProtectedPump"));
    let same = iron_core::plcopen::import(&files, "ps_plc", "back.xml", &xml).unwrap_or_else(|found| panic!("{found:#?}"));
    assert!(same.files.is_empty(), "{:?}", same.files.keys());
    let changed = xml.replace("fault := TRUE", "fault := FALSE");
    assert_ne!(changed, xml);
    let refused = iron_core::plcopen::import(&files, "ps_plc", "back.xml", &changed).err().unwrap();
    assert_eq!(refused[0].location.file, "packages/protected_pump/plc/protected_pump.st");
}

#[test]
fn req_typ_027_what_instances_expand_to_is_bounded_in_every_project() {
    let project = |length: usize, alarms: usize, instances: usize| -> Files {
        let alarms: String = (0..alarms).map(|i| format!("      a{i}: {{ limit: 1, priority: 3, message: \"{{t}}{{t}}\" }}\n")).collect();
        let ty = format!(
            "params:\n  t: {{ default: {} }}\ntags:\n  s:\n    source: \"sim://sine:0:9:5s\"\n    type: float32\n    range: [0, 9]\n    alarms:\n{alarms}",
            "x".repeat(length)
        );
        let instances: String = (0..instances).map(|i| format!("  i{i}: {{ type: fan }}\n")).collect();
        [("config/types/fan.yaml".to_string(), ty), ("config/tags/b.yaml".to_string(), format!("instances:\n{instances}"))].into()
    };
    let found = |files: &Files| iron_core::validate(files).diagnostics.into_iter().filter(|d| d.code == "IRON-E108").collect::<Vec<_>>();
    assert_eq!(found(&project(5_000, 1, 1)), []);
    let long = found(&project(5_001, 1, 1));
    assert!(long[0].message.contains("longer than 10000 bytes"), "{long:#?}");
    assert_eq!((long[0].location.file.as_str(), long[0].location.line), ("config/types/fan.yaml", 9));
    let many = found(&project(5_000, 100, 100));
    assert_eq!(many.len(), 1, "{many:#?}");
    assert!(many[0].message.contains("the instances up to 'i66' expand to more than 64 MiB"), "{many:#?}");
    assert_eq!((many[0].location.file.as_str(), many[0].location.line), ("config/tags/b.yaml", 68));
}

#[test]
fn req_plc_023_comments_that_are_never_closed_are_refused_at_once_and_marks_in_strings_are_no_comments() {
    let main = |body: &str| -> Files {
        let text = format!("PROGRAM Main\nVAR s : STRING; END_VAR\n{body}\nEND_PROGRAM\nCONFIGURATION c RESOURCE r ON PLC TASK t (INTERVAL := T#100ms, PRIORITY := 1); PROGRAM p WITH t : Main; END_RESOURCE END_CONFIGURATION\n");
        [("config/connections.yaml".to_string(), "p: { host: 192.0.2.1 }\n".to_string()), ("plc/p/main.st".to_string(), text)].into()
    };
    let started = std::time::Instant::now();
    let refused = iron_core::validate(&main(&"(*".repeat(100_000))).diagnostics;
    assert!(refused.iter().any(|d| d.message.contains("comments are never closed") && d.location.line == 3), "{refused:#?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    let kept = iron_core::validate(&main(&"s := '(*'; (* it's /* a \" note *) // (*\n".repeat(40)));
    assert!(kept.is_valid(), "{}", kept.text());
}
