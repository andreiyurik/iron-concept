use iron_core::{project, Files};
use iron_testkit::dir::TempDir;
use iron_testkit::repo;
use iron_testkit::terminal::{number_shown, person_accepts, person_answers, person_types, without_a_terminal, Seen};
use serde_json::Value as Json;
use std::path::Path;
use std::process::{Command, Output};

const VALVE: &str = "params:\n  plc: { type: text }\ncommands:\n  open: { target: \"modbus://{plc}/coil/16\", type: bool, protection: \"spring return\" }\n";
const COOLDOWN: [&str; 4] = ["edit", "set", "station.run.cooldown", "5s"];

fn station(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    let site = dir.join("site");
    let files = project::load(&repo::path("examples/pump_logic")).unwrap();
    project::write(&site, &Files::new(), &files).unwrap();
    std::fs::write(site.join("config/types/valve.yaml"), VALVE).unwrap();
    assert!(iron(&site, &["plc", "export"]).output().unwrap().status.success());
    let exported = std::fs::read_to_string(site.join("ps_plc.xml")).unwrap();
    std::fs::write(site.join("ps_plc.xml"), exported.replacen("PT := T#3s", "PT := T#4s", 1)).unwrap();
    dir
}

fn iron(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_iron"));
    command.current_dir(dir).args(args);
    command
}

fn files(dir: &Path) -> Files {
    project::load(dir).unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn said(output: &Output) -> String {
    text(&output.stdout) + &text(&output.stderr)
}

struct Kind {
    prepare: fn(&Path),
    args: Vec<&'static str>,
    shown: Vec<&'static str>,
}

const ADD: [&str; 3] = ["package", "add", "../damper"];
const MAP: &str = "Tag No=name, Description=description, Address=source, Range Min=range.0, Range Max=range.1, Unit=unit";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn damper(site: &Path, limit: u32) {
    let package = site.parent().unwrap().join("damper");
    let kind = format!("params:\n  plc: {{ type: text }}\ntags:\n  position: {{ source: \"modbus://{{plc}}/input/9\", type: float32, unit: \"%\", range: [0, 100] }}\ncommands:\n  set_position: {{ target: \"modbus://{{plc}}/holding/9\", type: float32, limits: [0, {limit}] }}\n");
    put(&package.join("config/types/damper.yaml"), &kind);
    put(&package.join("config/tags/bench.yaml"), "instances:\n  one: { type: damper, plc: bench }\n");
    put(&package.join("config/connections.yaml"), "bench: { host: 192.0.2.1 }\n");
    put(&package.join("package.yaml"), "name: damper\ndescription: A damper\n");
    put(&package.join("LICENSE"), "Use it.\n");
    put(&package.join("tools/run.sh"), "true\n");
}

fn installed_damper(site: &Path) {
    damper(site, 80);
    let added = person_accepts(&iron(site, &ADD));
    assert!(added.status.success(), "{}", said(&added));
    damper(site, 90);
}

fn every_kind_of_operation() -> Vec<Kind> {
    let kind =
        |prepare: fn(&Path), args: &[&'static str], shown: &[&'static str]| Kind { prepare, args: args.to_vec(), shown: shown.to_vec() };
    let nothing: fn(&Path) = |_| {};
    let siren = ["generate", "command", "site.siren", "--target", "modbus://ps_plc/coil/0x0013", "--type", "bool"];
    let notes = ["has no scenarios", "LICENSE is installed", "not installed", "tools/"];
    vec![
        kind(nothing, &COOLDOWN, &["cooldown: 5s"]),
        kind(nothing, &["edit", "remove", "station.reset"], &["-  reset:"]),
        kind(nothing, &siren, &["+  siren:"]),
        kind(nothing, &["generate", "rule", "station.reset.night", "--at", "02:00", "--value", "false"], &["night:", "IRON-W004"]),
        kind(nothing, &["generate", "instance", "valve_1", "--type", "valve", "--params", "plc: ps_plc"], &["+  valve_1"]),
        kind(|site| damper(site, 80), &ADD, &[&["set_position"], &notes[..]].concat()),
        kind(installed_damper, &["package", "update", "damper"], &[&["limits: [0, 90]"], &notes[..]].concat()),
        kind(installed_damper, &["package", "remove", "damper"], &["-  set_position"]),
        kind(nothing, &["plc", "import", "ps_plc.xml"], &["T#4s"]),
    ]
}

#[test]
fn req_agt_040_without_a_terminal_no_operation_writes_what_can_move_equipment() {
    for Kind { prepare, args, shown } in every_kind_of_operation() {
        let dir = station("accept-nobody");
        prepare(&dir.join("site"));
        let site = dir.join("site");
        let before = files(&site);
        let dry = without_a_terminal(&iron(&site, &[&args[..], &["--dry-run"]].concat()));
        assert!(dry.status.success() && said(&dry).contains("nothing written (--dry-run)"), "{args:?}: {}", said(&dry));
        let output = without_a_terminal(&iron(&site, &args));
        let out = said(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {out}");
        shown.iter().for_each(|text| assert!(out.contains(text), "{args:?} without {text}: {out}"));
        assert!(
            out.contains("can move equipment") && out.contains("Nothing was written") && out.contains("in their own terminal"),
            "{out}"
        );
        assert!(out.contains(&format!("  iron {} {}", args[0], args[1])), "{args:?}: {out}");
        assert_eq!(files(&site), before, "{args:?}");
    }
}

#[test]
fn req_agt_040_standard_input_is_not_a_person_and_json_says_a_person_is_needed() {
    let dir = station("accept-piped");
    let site = dir.join("site");
    let before = files(&site);
    let json = without_a_terminal(&iron(&site, &[&COOLDOWN[..], &["--json"]].concat()));
    let doc: Json = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!((json.status.code(), doc["status"].as_str()), (Some(1), Some("needs_person")), "{doc:#}");
    let mut piped = Command::new("sh");
    piped.current_dir(&site).args(["-c", "seq 1000 9999 | \"$@\"", "sh", env!("CARGO_BIN_EXE_iron")]).args(COOLDOWN);
    let output = without_a_terminal(&piped);
    assert_eq!((output.status.code(), files(&site)), (Some(1), before), "{}", said(&output));
}

fn nothing_was_written(site: &Path, before: &Files, seen: &Seen, why: &str) {
    assert!(!seen.output.status.success(), "{why}: {}", said(&seen.output));
    assert!(said(&seen.output).contains("nothing written"), "{why}: {}", said(&seen.output));
    assert_eq!(&files(site), before, "{why}");
}

#[test]
fn req_agt_040_041_042_at_a_terminal_only_the_number_writes_and_everything_is_said_before_the_question() {
    for Kind { prepare, args, shown } in every_kind_of_operation() {
        let dir = station("accept-person");
        let site = dir.join("site");
        prepare(&site);
        let before = files(&site);
        let declined = person_answers(&iron(&site, &args), |_| "yes".into());
        nothing_was_written(&site, &before, &declined, &format!("{args:?}"));
        let dry = iron(&site, &[&args[..], &["--dry-run", "--json"]].concat()).output().unwrap();
        let dry: Json = serde_json::from_slice(&dry.stdout).unwrap();
        let seen = person_answers(&iron(&site, &args), number_shown);
        let after_the_answer = said(&seen.output);
        assert!(seen.output.status.success(), "{args:?}: {after_the_answer}");
        for text in shown.iter().chain(&[dry["diff"].as_str().unwrap()]) {
            assert!(seen.screen.contains(text), "{args:?} without {text}: {}", seen.screen);
            assert!(!after_the_answer.contains(text), "{args:?} says twice {text}: {after_the_answer}");
        }
        let place = format!("\nin {}\nType ", site.canonicalize().unwrap().display());
        let (above, _) = seen.screen.rsplit_once(&place).unwrap_or_else(|| panic!("{args:?}: {}", seen.screen));
        let summary = above.lines().last().unwrap();
        assert!(summary.contains(" can move equipment: "), "{args:?}: {summary}");
        for change in dry["equipment"].as_array().unwrap() {
            assert!(summary.contains(change["name"].as_str().unwrap()), "{args:?}: {summary}");
        }
        let after = files(&site);
        assert_ne!(after, before, "{args:?}");
        for (file, _) in after.iter().filter(|(file, text)| before.get(*file) != Some(text) && !file.ends_with("LICENSE")) {
            assert!(seen.screen.contains(&format!("+++ b/{file}")), "{args:?} wrote {file} unseen");
        }
    }
}

#[test]
fn req_agt_040_nothing_typed_before_the_question_and_nothing_without_enter_accepts() {
    let dir = station("accept-pasted");
    let site = dir.join("site");
    let before = files(&site);
    let mut slow = Command::new("sh");
    slow.current_dir(&site).args(["-c", "sleep 1; exec \"$@\"", "sh", env!("CARGO_BIN_EXE_iron")]).args(COOLDOWN);
    let seen = person_types(&slow, "yes\n", |_| String::new());
    nothing_was_written(&site, &before, &seen, "pasted before the question");
    let seen = person_types(&iron(&site, &COOLDOWN), "", |screen| number_shown(screen) + "\u{4}\u{4}");
    nothing_was_written(&site, &before, &seen, "the number and the end of the input");
    let numbers: std::collections::BTreeSet<String> =
        (0..5).map(|_| number_shown(&person_answers(&iron(&site, &COOLDOWN), |_| String::new()).screen)).collect();
    assert!(numbers.len() > 1 && numbers.iter().all(|n| n.len() == 4 && n.parse::<u32>().is_ok()), "{numbers:?}");
}

fn station_with_a_newer_pump_program(statement: &str) -> TempDir {
    let dir = station("accept-program");
    let site = dir.join("site");
    let package = dir.join("protected_pump");
    project::write(&package, &Files::new(), &files(&repo::path("examples/protected_pump"))).unwrap();
    let path = package.join("plc/protected_pump.st");
    let program = std::fs::read_to_string(&path).unwrap();
    let (last, comment) = ("END_FUNCTION_BLOCK", "rated current protection, see the motor manual; ".repeat(9));
    assert_eq!(program.matches(last).count(), 1);
    let commented = |statement: &str| program.replace(last, &format!("  (* {comment}*) {statement}\n{last}"));
    put(&path, &commented(""));
    let added = person_accepts(&iron(&site, &["package", "add", "../protected_pump"]));
    assert!(added.status.success(), "{}", said(&added));
    put(&path, &commented(statement));
    dir
}

const UPDATE_PUMP: [&str; 3] = ["package", "update", "protected_pump"];
const ABOVE: &str = " lines stand above this question";

#[test]
fn req_agt_042_a_statement_after_a_long_comment_is_shown_before_a_program_is_replaced() {
    let dir = station_with_a_newer_pump_program("fault := FALSE;");
    let seen = person_answers(&iron(&dir.join("site"), &UPDATE_PUMP), |_| String::new());
    assert!(seen.screen.contains("*) fault := FALSE;"), "{}{}", seen.screen, said(&seen.output));
    assert!(!seen.screen.contains(ABOVE), "{}", seen.screen);
}

#[test]
fn req_agt_042_a_change_longer_than_the_terminal_keeps_says_next_to_the_question_how_long_it_is() {
    let dir = station_with_a_newer_pump_program(&format!("fault := FALSE;{}", "\n".repeat(20_000)));
    let site = dir.join("site");
    let seen = person_answers(&iron(&site, &UPDATE_PUMP), |_| String::new());
    let lines: Vec<&str> = seen.screen.lines().collect();
    let question = lines.iter().rposition(|line| line.starts_with("Type ")).unwrap();
    let notice = lines[question - 3];
    let (count, advice) = notice.split_once(ABOVE).unwrap_or_else(|| panic!("no notice: {:?}", &lines[question - 6..]));
    let above = lines[..question - 3].iter().rposition(|line| !line.is_empty()).unwrap() + 1;
    assert_eq!(count.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<usize>().unwrap(), above, "{notice}");
    assert!(above > 20_000 && advice.contains("--dry-run"), "{notice}");
    let dry = said(&without_a_terminal(&iron(&site, &[&UPDATE_PUMP[..], &["--dry-run"]].concat())));
    assert!(dry.contains("*) fault := FALSE;") && dry.lines().count() > 20_000);
}

#[test]
fn req_agt_042_a_shape_after_a_long_description_is_shown_before_a_mimic_is_changed() {
    let dir = station("accept-mimic");
    let site = dir.join("site");
    let button =
        "<g data-iron-command=\"station.reset\" data-iron-command-value=\"true\"><rect width=\"9\" height=\"9\"/><text>Reset</text></g>";
    put(
        &site.join("config/mimics/pumps.svg"),
        &format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 640 320\">{button}</svg>\n"),
    );
    let cover = "<rect x=\"0\" y=\"0\" width=\"640\" height=\"320\" fill=\"white\"/>";
    let fragment = format!("<g><desc>{}</desc>{cover}</g>", "level sensor drawing notes ".repeat(20));
    let edits = serde_json::json!([{ "op": "add", "file": "config/mimics/pumps.svg", "parent": [], "index": 1, "fragment": fragment }]);
    let seen = person_answers(&iron(&site, &["edit", "--edits", &edits.to_string()]), |_| String::new());
    assert!(seen.screen.contains(cover), "{}{}", seen.screen, said(&seen.output));
}

fn vent(name: &str, description: &str, when: &str) -> String {
    format!("  {name}:\n    target: modbus://ps_plc/coil/40\n    type: bool\n    protection: relay\n    description: \"{description}\"\n    rules:\n      hot: {{ when: \"{when}\", value: true }}\n")
}

#[test]
fn req_agt_042_no_text_is_cut_and_only_long_whitespace_is_folded_with_its_length() {
    let dir = station("accept-long");
    let site = dir.join("site");
    let when = |limit: u32| {
        format!("{}pump_1.motor_current > {limit}{}", "pump_1.motor_current > 1 && ".repeat(12), " && pump_1.motor_current > 2".repeat(12))
    };
    let gap = |width: usize| format!("x{}y", " ".repeat(width));
    put(&site.join("config/commands/site.yaml"), &format!("site:\n{}", vent("vent", &gap(30), &when(10))));
    let word = "w".repeat(9000);
    for (description, shown) in
        [(gap(20), gap(20)), (gap(31), "x[31 spaces]y".into()), (gap(9000), "x[9000 spaces]y".into()), (word.clone(), word)]
    {
        let edits = serde_json::json!([
            { "op": "set", "ref": "site.vent.description", "value": description },
            { "op": "set", "ref": "site.vent.rules.hot.when", "value": when(90) },
        ]);
        let seen = person_answers(&iron(&site, &["edit", "--edits", &edits.to_string()]), |_| String::new());
        let field = |name: &str| seen.screen.lines().find(|line| line.contains(name) && line.contains(" → ")).unwrap().to_string();
        let (before, after) = (field("description:"), field("rules.hot.when:"));
        assert!(before.contains("x[30 spaces]y") && before.contains(&shown), "{before}");
        assert!(after.contains(&when(10)) && after.contains(&when(90)), "{after}");
        let added = seen.screen.lines().find(|line| line.starts_with('+') && line.contains("description:")).unwrap();
        assert!(added.contains(&shown), "{added}");
    }
}

#[test]
fn req_agt_042_every_command_and_connection_is_named_next_to_the_question_before_tags() {
    let dir = station("accept-names");
    let site = dir.join("site");
    let numbered = |prefix: &str| (0..15).map(|n| format!("{prefix}{n:02}")).collect::<Vec<_>>();
    let (tags, commands) = (numbered("a"), numbered("b"));
    let when = tags.iter().map(|tag| format!("site.{tag} > 1")).collect::<Vec<_>>().join(" && ");
    let tag = |name: &String| format!("  {name}: {{ source: \"modbus://ps_plc/holding/50\", type: float32, unit: bar, range: [0, 10] }}\n");
    put(&site.join("config/tags/site.yaml"), &format!("site:\n{}", tags.iter().map(tag).collect::<String>()));
    let all: String = commands.iter().map(|name| vent(name, "plain", "site.a00 > 1")).collect();
    put(&site.join("config/commands/site.yaml"), &format!("site:\n{all}{}", vent("zz_vent", "plain", &when)));
    let set = |name: String, value: serde_json::Value| serde_json::json!({ "op": "set", "ref": name, "value": value });
    let mut edits: Vec<Json> = tags.iter().map(|tag| set(format!("site.{tag}.range"), serde_json::json!([0, 20]))).collect();
    edits.extend(commands.iter().map(|name| set(format!("site.{name}.description"), "other".into())));
    edits.push(set("site.zz_vent.rules.hot.value".into(), false.into()));
    edits.push(set("ps_plc.host".into(), "192.168.60.66".into()));
    let edits = Json::from(edits).to_string();
    let seen = person_answers(&iron(&site, &["edit", "--edits", &edits]), |_| String::new());
    let summary =
        seen.screen.lines().rfind(|line| line.contains(" can move equipment: ")).unwrap_or_else(|| panic!("{}", said(&seen.output)));
    let names = commands.iter().map(|name| format!("site.{name}")).collect::<Vec<_>>().join(", ");
    assert_eq!(summary, format!("32 changes can move equipment: ps_plc, {names}, site.zz_vent, and 15 more"));
}

#[test]
fn req_agt_041_a_project_that_changed_while_the_person_read_is_refused() {
    for changed in ["config/commands/station.yaml", "config/connections.yaml"] {
        let dir = station("accept-changed");
        let site = dir.join("site");
        let path = site.join(changed);
        let now = std::fs::read_to_string(&path).unwrap() + "# someone else\n";
        let seen = person_answers(&iron(&site, &COOLDOWN), |screen| {
            std::fs::write(&path, &now).unwrap();
            number_shown(screen)
        });
        assert!(!seen.output.status.success(), "{changed}: {}", said(&seen.output));
        assert!(said(&seen.output).contains("changed while you read"), "{}", said(&seen.output));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), now);
        assert!(!files(&site)["config/commands/station.yaml"].contains("cooldown"));
    }
}

#[test]
fn req_agt_040_what_cannot_move_equipment_asks_nobody_and_new_tags_of_an_io_list_never_can() {
    let dir = station("accept-harmless");
    let harmless = without_a_terminal(&iron(&dir.join("site"), &["edit", "set", "pump_1.fault.alarms.trip.priority", "2"]));
    assert!(harmless.status.success(), "{}", said(&harmless));
    let site = dir.join("site");
    std::fs::copy(repo::path("crates/iron-cli/tests/fixtures/io-list.xlsx"), site.join("io-list.xlsx")).unwrap();
    let import = ["generate", "from-io-list", "io-list.xlsx", "--area", "station", "--connection", "ps_plc", "--map", MAP];
    let imported = without_a_terminal(&iron(&site, &import));
    let out = said(&imported);
    assert!(imported.status.success() && out.contains("2 tags generated") && out.contains("1 row skipped"), "{out}");
}

#[test]
fn req_agt_040_the_answer_of_an_accepted_change_is_still_one_json_document() {
    let dir = station("accept-json");
    let output = person_accepts(&iron(&dir.join("site"), &[&COOLDOWN[..], &["--json"]].concat()));
    let doc: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((doc["status"].as_str(), doc["equipment"][0]["name"].as_str()), (Some("ok"), Some("station.run")), "{doc:#}");
}
