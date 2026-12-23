use iron_core::{project, Files};
use iron_testkit::dir::TempDir;
use iron_testkit::repo;
use iron_testkit::terminal::{person_accepts, person_answers, without_a_terminal};
use serde_json::Value as Json;
use std::path::Path;
use std::process::{Command, Output};

const VALVE: &str = "params:\n  plc: { type: text }\ncommands:\n  open: { target: \"modbus://{plc}/coil/16\", type: bool, protection: \"spring return\" }\n";
const COOLDOWN: [&str; 4] = ["edit", "set", "station.run.cooldown", "5s"];

fn station(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    let files = project::load(&repo::path("examples/pump_logic")).unwrap();
    project::write(dir.path(), &Files::new(), &files).unwrap();
    std::fs::write(dir.join("config/types/valve.yaml"), VALVE).unwrap();
    assert!(iron(&dir, &["plc", "export"]).output().unwrap().status.success());
    let exported = std::fs::read_to_string(dir.join("ps_plc.xml")).unwrap();
    std::fs::write(dir.join("ps_plc.xml"), exported.replacen("PT := T#3s", "PT := T#4s", 1)).unwrap();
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

fn every_kind_of_operation() -> Vec<(Vec<String>, &'static str)> {
    let package = repo::path("examples/protected_pump");
    let package = package.to_str().unwrap();
    let siren = ["generate", "command", "site.siren", "--target", "modbus://ps_plc/coil/0x0013", "--type", "bool"];
    let rule = ["generate", "rule", "station.reset.night", "--at", "02:00", "--value", "false"];
    [
        (&COOLDOWN[..], "cooldown: 5s"),
        (&["edit", "remove", "station.reset"], "-  reset:"),
        (&siren, "+  siren:"),
        (&rule, "night:"),
        (&["generate", "instance", "valve_1", "--type", "valve", "--params", "plc: ps_plc"], "valve_1"),
        (&["package", "add", package], "FUNCTION_BLOCK"),
        (&["plc", "import", "ps_plc.xml"], "T#4s"),
    ]
    .into_iter()
    .map(|(args, shown)| (args.iter().map(ToString::to_string).collect(), shown))
    .collect()
}

#[test]
fn req_agt_040_without_a_terminal_no_operation_writes_what_can_move_equipment() {
    let dir = station("accept-nobody");
    let before = files(&dir);
    for (args, shown) in every_kind_of_operation() {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = without_a_terminal(&iron(&dir, &args));
        let out = said(&output);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {out}");
        assert!(out.contains(shown) && out.contains("can move equipment"), "{args:?}: {out}");
        assert!(out.contains("Nothing was written") && out.contains("in their own terminal"), "{args:?}: {out}");
        assert!(out.contains(&format!("  iron {} {}", args[0], args[1])), "{args:?}: {out}");
        assert_eq!(files(&dir), before, "{args:?}");
    }
    let json = without_a_terminal(&iron(&dir, &[&COOLDOWN[..], &["--json"]].concat()));
    let doc: Json = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!((json.status.code(), doc["status"].as_str()), (Some(1), Some("needs_person")), "{doc:#}");
    let mut piped = Command::new("sh");
    piped.current_dir(dir.path()).args(["-c", "yes yes | \"$@\"", "sh", env!("CARGO_BIN_EXE_iron")]).args(COOLDOWN);
    let output = without_a_terminal(&piped);
    assert_eq!((output.status.code(), files(&dir)), (Some(1), before), "standard input is not a person: {}", said(&output));
}

#[test]
fn req_agt_040_at_a_terminal_only_yes_writes_and_it_writes_the_change_that_was_shown() {
    for (args, shown) in every_kind_of_operation() {
        let dir = station("accept-person");
        let before = files(&dir);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        for answer in ["no", "", "y"] {
            let seen = person_answers(&iron(&dir, &args), |_| answer);
            assert!(seen.screen.contains(shown) && seen.screen.contains("can move equipment"), "{args:?}: {}", seen.screen);
            assert!(!seen.output.status.success(), "{args:?} answered {answer:?}: {}", said(&seen.output));
            assert!(said(&seen.output).contains("nothing written"), "{args:?}: {}", said(&seen.output));
            assert_eq!(files(&dir), before, "{args:?} answered {answer:?}");
        }
        let dry = iron(&dir, &[&args[..], &["--dry-run", "--json"]].concat()).output().unwrap();
        let dry: Json = serde_json::from_slice(&dry.stdout).unwrap();
        let seen = person_answers(&iron(&dir, &args), |_| "yes");
        assert!(seen.output.status.success(), "{args:?}: {}", said(&seen.output));
        assert!(seen.screen.contains(dry["diff"].as_str().unwrap()), "{args:?}: {}", seen.screen);
        assert!(!said(&seen.output).contains("--- a/"), "the diff is shown once: {}", said(&seen.output));
        let after = files(&dir);
        assert_ne!(after, before, "{args:?}");
        for (file, text) in after.iter().filter(|(file, text)| before.get(*file) != Some(text)) {
            assert!(seen.screen.contains(&format!("+++ b/{file}")), "{args:?} wrote {file} unseen: {text}");
        }
    }
}

#[test]
fn req_agt_041_a_project_that_changed_while_the_person_read_is_refused() {
    for changed in ["config/commands/station.yaml", "config/connections.yaml"] {
        let dir = station("accept-changed");
        let path = dir.join(changed);
        let now = std::fs::read_to_string(&path).unwrap() + "# someone else\n";
        let seen = person_answers(&iron(&dir, &COOLDOWN), |_| {
            std::fs::write(&path, &now).unwrap();
            "yes"
        });
        assert!(!seen.output.status.success(), "{changed}: {}", said(&seen.output));
        assert!(said(&seen.output).contains("changed while you read"), "{}", said(&seen.output));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), now);
        assert!(!files(&dir)["config/commands/station.yaml"].contains("cooldown"));
    }
}

#[test]
fn req_agt_040_what_cannot_move_equipment_and_a_dry_run_ask_nobody() {
    let dir = station("accept-harmless");
    let harmless = without_a_terminal(&iron(&dir, &["edit", "set", "pump_1.fault.alarms.trip.priority", "2"]));
    assert!(harmless.status.success(), "{}", said(&harmless));
    let before = files(&dir);
    for (args, _) in every_kind_of_operation() {
        let args: Vec<&str> = args.iter().map(String::as_str).chain(["--dry-run"]).collect();
        let output = without_a_terminal(&iron(&dir, &args));
        assert!(output.status.success() && said(&output).contains("nothing written (--dry-run)"), "{args:?}: {}", said(&output));
    }
    assert_eq!(files(&dir), before);
}

#[test]
fn req_agt_040_the_answer_of_an_accepted_change_is_still_one_json_document() {
    let dir = station("accept-json");
    let output = person_accepts(&iron(&dir, &[&COOLDOWN[..], &["--json"]].concat()));
    let doc: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((doc["status"].as_str(), doc["equipment"][0]["name"].as_str()), (Some("ok"), Some("station.run")), "{doc:#}");
}
