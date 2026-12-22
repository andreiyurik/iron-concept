use iron_core::ops::{find, run, Context, EquipmentChanges, Outcome, Scope};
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
    let context = Context::new(Scope::Cli(root), None, EquipmentChanges::Written);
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
    let request = iron_core::generate::Request::new(alarm, "pump_1.motor_current.low", &fields.into()).unwrap();
    let refused = iron_core::generate::generate(&files, &request).unwrap_err().text();
    assert!(refused.contains("package 'protected_pump'") && refused.contains("instances.pump_1.tags.motor_current"), "{refused}");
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
    let bombs: [(&str, Files); 5] = [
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
