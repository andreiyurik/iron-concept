use iron_core::{plcopen, Diagnostic, Files};
use iron_testkit::repo;

const PLC: &str = "ps_plc";
const PUMP: &str = "plc/ps_plc/pump.st";
const STATION: &str = "plc/ps_plc/station.st";
const TASK: &str = "plc/ps_plc/task.st";
const XML: &str = "from_codesys.xml";
const PLAIN_TEXT: &str = "http://www.3s-software.com/plcopenxml/interfaceasplaintext";
const EVERYTHING: &str = include_str!("fixtures/everything.st");

fn example() -> Files {
    iron_core::project::load(&repo::path("examples/pump_logic")).unwrap()
}

fn with_everything() -> Files {
    let mut files = example();
    files.insert("plc/ps_plc/everything.st".into(), EVERYTHING.into());
    let task =
        files[TASK].replace("RESOURCE cpu ON PLC\n", "RESOURCE cpu ON PLC\n  VAR_GLOBAL CONSTANT\n    ceiling : REAL := 9.5;\n  END_VAR\n");
    let task = task.replace("CONFIGURATION station_plc\n", "CONFIGURATION station_plc\n  VAR_GLOBAL\n    shared : INT := 3;\n  END_VAR\n");
    files.insert(TASK.into(), task);
    files
}

fn exported(files: &Files) -> String {
    plcopen::export(files, PLC).unwrap_or_else(|d| panic!("{d:#?}")).xml
}

fn imported(files: &Files, xml: &str) -> plcopen::Imported {
    plcopen::import(files, PLC, XML, xml).unwrap_or_else(|d| panic!("{d:#?}"))
}

fn refused(xml: &str) -> Vec<Diagnostic> {
    plcopen::import(&example(), PLC, XML, xml).err().unwrap_or_default()
}

fn replaced(xml: &str, from: &str, to: &str) -> String {
    assert!(xml.contains(from), "no {from:?}");
    xml.replacen(from, to, 1)
}

fn without_plain_text(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    let open = format!("<data name=\"{PLAIN_TEXT}\"");
    while let Some(at) = rest.find(&open) {
        out.push_str(&rest[..at]);
        rest = &rest[at + rest[at..].find("</data>").unwrap() + "</data>".len()..];
    }
    out + rest
}

fn lines_in_any_order(xml: &str) -> Vec<String> {
    let mut lines: Vec<String> = without_plain_text(xml).lines().map(str::to_string).collect();
    lines.sort();
    lines
}

fn xml_with_a_comment_after_a_type() -> String {
    replaced(&exported(&with_everything()), "  END_STRUCT;\nEND_TYPE\n", "  END_STRUCT;\nEND_TYPE\n(* after *)\n")
}

fn without_program(files: &Files) -> Files {
    files.iter().filter(|(file, _)| !file.starts_with("plc/")).map(|(f, t)| (f.clone(), t.clone())).collect()
}

#[test]
fn req_plc_013_the_same_program_gives_the_same_bytes_and_lists_every_address() {
    let files = with_everything();
    assert_eq!(exported(&files), exported(&files));
    let golden = std::fs::read_to_string(repo::path("crates/iron-core/tests/fixtures/pump_logic.xml")).unwrap();
    assert_eq!(exported(&example()), golden);
    let export = plcopen::export(&files, PLC).unwrap();
    assert_eq!(export.points.len(), 13);
    let current = export.points.iter().find(|p| p.variable == "pump_1_motor_current").unwrap();
    assert_eq!(
        (current.ty.as_str(), current.address.as_str(), current.path.as_str()),
        ("REAL", "modbus://ps_plc/input/0x0010", "pump_1.motor_current")
    );
    let shown = serde_json::to_value(&export.cycles).unwrap();
    assert_eq!(shown, serde_json::json!([{ "task": "main_task", "interval": "100 ms", "priority": "1", "program": "Station" }]));
}

#[test]
fn req_plc_019_out_and_in_again_gives_the_same_source() {
    for files in [example(), with_everything()] {
        let xml = exported(&files);
        for returned in [xml.clone(), without_plain_text(&xml), xml.replace("tc6_0200", "tc6_0201"), xml.replace('\n', "\r\n")] {
            let back = imported(&files, &returned);
            assert_eq!(back.files, Files::new(), "{:?}", back.changed);
            assert_eq!((back.changed.len(), back.added.len(), back.not_in_the_export.len()), (0, 0, 0));
        }
    }
}

#[test]
fn req_plc_019_a_program_taken_whole_from_the_file_exports_to_the_same_file() {
    let files = with_everything();
    let xml = exported(&files);
    for returned in [xml.clone(), without_plain_text(&xml)] {
        let mut fresh = without_program(&files);
        let back = imported(&fresh, &returned);
        assert!(back.changed.is_empty() && back.added.len() == back.files.len());
        fresh.extend(back.files);
        let report = iron_core::validate(&fresh);
        assert_eq!(report.errors(), 0, "{}", report.text());
        assert_eq!(lines_in_any_order(&exported(&fresh)), lines_in_any_order(&xml));
    }
}

#[test]
fn req_plc_019_an_edit_in_the_plc_tool_changes_only_what_differs() {
    let files = with_everything();
    let xml = exported(&files);
    let body = replaced(&xml, "PT := T#3s", "PT := T#4s");
    let back = imported(&files, &body);
    assert_eq!(back.changed, ["FUNCTION_BLOCK FB_Pump"]);
    assert_eq!(back.files, [(PUMP.to_string(), files[PUMP].replace("T#3s", "T#4s"))].into());
    let mut windows = files.clone();
    windows.insert(PUMP.into(), files[PUMP].replace('\n', "\r\n"));
    assert_eq!(imported(&windows, &body).files[PUMP], files[PUMP].replace("T#3s", "T#4s").replace('\n', "\r\n"));
    let cycle = replaced(&xml, "interval=\"PT0.1S\"", "interval=\"PT0.02S\"");
    let back = imported(&files, &cycle);
    assert_eq!(back.changed, ["CONFIGURATION station_plc"]);
    let task = &back.files[TASK];
    assert!(task.contains("INTERVAL := T#20ms") && task.contains("PROGRAM station WITH main_task : Station;"), "{task}");
    assert!(task.contains("shared : INT := 3;"), "{task}");
    let renamed = xml.replace("name=\"Station\"", "name=\"station\"");
    assert_eq!(imported(&files, &replaced(&renamed, "PROGRAM Station", "PROGRAM station")).changed, ["PROGRAM station"]);
}

#[test]
fn req_plc_019_a_type_in_a_shared_block_is_changed_alone() {
    let files = with_everything();
    let xml = exported(&files)
        .replace("low, normal, high", "low, normal, high, trip")
        .replace("<value name=\"high\" />", "<value name=\"high\" /><value name=\"trip\" />");
    for returned in [xml.clone(), without_plain_text(&xml)] {
        let back = imported(&files, &returned);
        assert_eq!(back.changed, ["TYPE Level"]);
        let text = &back.files["plc/ps_plc/everything.st"];
        assert!(text.contains("(low, normal, high, trip)") && text.matches("TYPE").count() == EVERYTHING.matches("TYPE").count(), "{text}");
        let mut after = files.clone();
        after.extend(back.files.clone());
        assert_eq!(iron_core::validate(&after).errors(), 0);
    }
}

#[test]
fn req_plc_020_what_the_export_lacks_stays_and_is_named() {
    let files = example();
    let xml = exported(&files);
    let (start, end) = (xml.find("      <pou name=\"FB_Pump\"").unwrap(), xml.find("      <pou name=\"Station\"").unwrap());
    let configuration = xml.find("      <configuration ").unwrap()..xml.find("    </configurations>").unwrap();
    let mut partial = xml.clone();
    partial.replace_range(configuration, "");
    partial.replace_range(start..end, "");
    let back = imported(&files, &partial);
    assert_eq!(back.not_in_the_export, ["CONFIGURATION station_plc", "FUNCTION_BLOCK FB_Pump"]);
    assert_eq!(back.files, Files::new());
}

#[test]
fn req_plc_020_comments_an_export_loses_are_named() {
    let mut files = example();
    let commented = files[PUMP].replace("  current_limit : REAL;", "  current_limit : REAL; (* amperes *)");
    files.insert(PUMP.into(), commented);
    let xml = without_plain_text(&exported(&files));
    assert!(imported(&files, &xml).diagnostics.is_empty(), "an untouched declaration keeps its comments");
    let edited = replaced(&xml, "<variable name=\"reset\">", "<variable name=\"reset_now\">");
    let back = imported(&files, &edited);
    assert!(back.files[PUMP].contains("reset_now") && !back.files[PUMP].contains("amperes"));
    let named: Vec<(&str, usize)> = back.diagnostics.iter().map(|d| (d.code, d.location.line)).collect();
    assert_eq!(named, [("IRON-W152", 1)]);
    let mut inside = example();
    let commented = inside[TASK].replacen("RESOURCE", "(* the CPU *)\n  RESOURCE", 1);
    inside.insert(TASK.into(), commented);
    let export = plcopen::export(&inside, PLC).unwrap();
    assert_eq!(export.diagnostics.iter().map(|d| (d.code, d.location.file.as_str())).collect::<Vec<_>>(), [("IRON-W152", TASK)]);
    let trailing = xml_with_a_comment_after_a_type();
    let back = imported(&with_everything(), &trailing);
    assert!(
        back.diagnostics.iter().any(|d| d.message.contains("before or after the declaration of TYPE Sample")),
        "{:#?}",
        back.diagnostics
    );
    let mut outside = example();
    outside.get_mut(PUMP).unwrap().push_str("(* the end *)\n");
    let export = plcopen::export(&outside, PLC).unwrap();
    assert_eq!(
        export.diagnostics.iter().map(|d| (d.code, d.location.line)).collect::<Vec<_>>(),
        [("IRON-W152", outside[PUMP].lines().count())]
    );
}

#[test]
fn req_plc_020_what_iron_cannot_carry_is_refused_at_its_line() {
    let xml = exported(&example());
    let pou = |inside: &str| {
        replaced(&xml, "<pous>", &format!("<pous>\n<pou name=\"X\" pouType=\"functionBlock\"><interface />\n{inside}\n</pou>"))
    };
    let st = "<body><ST><xhtml xmlns=\"http://www.w3.org/1999/xhtml\"></xhtml></ST></body>";
    let data = |kind: &str, inner: &str| {
        pou(&format!("{st}<addData><data name=\"http://www.3s-software.com/plcopenxml/{kind}\" handleUnknown=\"implementation\">{inner}</data></addData>"))
    };
    let variable = |inner: &str| replaced(&xml, "<localVars>", &format!("<localVars>{inner}"));
    let cases = [
        (pou("<body><LD /></body>"), "written in LD"),
        (pou("<body><FBD /></body>"), "written in FBD"),
        (pou("<body><SFC /></body>"), "written in SFC"),
        (pou("<body><IL><xhtml /></IL></body>"), "written in IL"),
        (pou(&format!("<actions><action name=\"Go\">{st}</action></actions>{st}")), "the actions of"),
        (pou("<body><ST><xhtml>a := <b>1</b>;</xhtml></ST></body>"), "marked-up text"),
        (pou("<body><ST><xhtml>END_FUNCTION_BLOCK FUNCTION_BLOCK Y</xhtml></ST></body>"), "2 declarations are here"),
        (pou(&format!("{st}<surprise />")), "the surprise of"),
        (data("method", "<Method name=\"Add\" />"), "the method Add"),
        (data("property", "<Property name=\"P\" />"), "the property P"),
        (data("novelty", ""), "the vendor data \"novelty\""),
        (without_plain_text(&variable("<variable name=\"v\" address=\"%IX0.0\"><type><BOOL /></type></variable>")), "placed at %IX0.0"),
        (
            without_plain_text(&variable("<variable name=\"v\"><type><pointer><baseType><INT /></baseType></pointer></type></variable>")),
            "<pointer>",
        ),
        (without_plain_text(&replaced(&xml, "<localVars>", "<localVars persistent=\"true\">")), "PERSISTENT"),
        (xml.replace("interval=\"PT0.1S\"", "single=\"go\""), "does not run at a fixed interval"),
    ];
    for (xml, said) in &cases {
        let found = refused(xml);
        assert!(!found.is_empty(), "accepted: {said}");
        let first = found.iter().find(|d| d.code == "IRON-E158").unwrap_or_else(|| panic!("{said}: {found:#?}"));
        assert!(first.message.contains(said) && first.location.line > 1 && first.location.file == XML, "{said}: {first:#?}");
    }
}

#[test]
fn req_plc_020_what_stays_in_the_plc_tool_is_named_once_each() {
    let xml = exported(&example());
    let vendor = |kind: &str, handle: &str, inner: &str| {
        format!("<data name=\"http://www.3s-software.com/plcopenxml/{kind}\" handleUnknown=\"{handle}\">{inner}</data>")
    };
    let libraries = "<Libraries><Library Name=\"Standard, 3.5.2.0 (System)\" /><Library Name=\"#Util\" /></Libraries>";
    let of_project = [
        vendor("libraries", "implementation", libraries),
        vendor("projectstructure", "discard", ""),
        vendor("somethingnew", "implementation", ""),
    ];
    let mut xml = replaced(&xml, "</project>", &format!("<addData>{}</addData></project>", of_project.concat()));
    let pragma = vendor("attributes", "implementation", "<Attributes><Attribute Name=\"qualified_only\" Value=\"\" /></Attributes>");
    xml = replaced(&xml, "<addData>", &format!("<addData>{pragma}{}", vendor("objectid", "discard", "<ObjectId>1</ObjectId>")));
    let back = imported(&example(), &xml);
    assert_eq!(back.files, Files::new());
    let said: Vec<&str> = back.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(said.len(), 5, "{said:#?}");
    for part in [
        "Standard, 3.5.2.0 (System); #Util",
        "projectstructure",
        "somethingnew",
        "pragma qualified_only of FUNCTION_BLOCK FB_Pump",
        "objectid",
    ] {
        assert_eq!(said.iter().filter(|m| m.contains(part)).count(), 1, "{part}: {said:#?}");
    }
    assert!(back.diagnostics.iter().all(|d| d.code == "IRON-W152"));
}

#[test]
fn req_plc_020_an_application_exported_whole_is_read_where_codesys_puts_it() {
    let files = with_everything();
    let xml = exported(&files);
    let between = |open: &str, close: &str| &xml[xml.find(open).unwrap() + open.len()..xml.find(close).unwrap()];
    let wrap = |kind: &str, inner: &str| {
        format!("<data name=\"http://www.3s-software.com/plcopenxml/{kind}\" handleUnknown=\"implementation\">{inner}</data>")
    };
    let types = wrap("datatype", between("<dataTypes>", "</dataTypes>"));
    let units = wrap("pou", between("<pous>", "</pous>"));
    let task = &xml[xml.find("<task ").unwrap()..xml.find("</task>").unwrap() + "</task>".len()];
    let project = &xml[..xml.find("  <types>").unwrap()];
    let application = wrap("application", &format!("<resource name=\"Application\">{task}<addData>{types}{units}</addData></resource>"));
    let whole = format!(
        "{project}<types><dataTypes /><pous /></types><instances><configurations /></instances><addData>{application}</addData></project>"
    );
    let back = imported(&files, &whole);
    assert_eq!((back.files, back.unchanged.len()), (Files::new(), 9));
    let twice = replaced(&whole, "<pous />", &format!("<pous>{}</pous>", between("<pous>", "</pous>")));
    assert!(refused(&twice)[0].message.contains("more than once"));
}

#[test]
fn req_plc_021_a_hostile_file_is_refused_before_it_costs_anything() {
    let deep = format!("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">{}", "<a>".repeat(1_000_000));
    let wide = format!("<project {}/>", (0..200_000).map(|n| format!("a{n}=\"\" ")).collect::<String>());
    let bomb = "<!DOCTYPE p [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]>\n<project>&b;</project>";
    let outside = "<!DOCTYPE p [<!ENTITY a SYSTEM \"file:///etc/passwd\">]>\n<project>&a;</project>";
    let large = " ".repeat((16 << 20) + 1);
    let cases = [
        (deep.as_str(), "nest more than 64"),
        (wide.as_str(), "longer than 8 KB"),
        (bomb, "document type"),
        (outside, "document type"),
        (large.as_str(), "larger than 16 MB"),
        ("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">\n<types></project>", "not well-formed"),
        ("<project xmlns=\"http://example.org\"/>", "not a PLCopen"),
        ("", "not well-formed"),
        ("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\" />", "holds no program"),
    ];
    let start = std::time::Instant::now();
    let unknown = format!("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">{}</project>", "<unknown/>".repeat(300_000));
    let found = refused(&unknown);
    assert_eq!((found.len(), found[100].message.as_str()), (101, "299900 more problems are not shown"));
    for (xml, said) in cases {
        let found = refused(xml);
        assert_eq!(found.len(), 1, "{said}: {found:#?}");
        assert!(found[0].message.contains(said), "{said}: {}", found[0].message);
    }
    assert!(start.elapsed().as_secs() < 30);
}

#[test]
fn req_plc_013_what_xml_or_codesys_cannot_hold_is_refused_at_its_line() {
    let refused = |file: &str, from: &str, to: &str| {
        let mut files = example();
        let text = replaced(&files[file], from, to);
        files.insert(file.into(), text);
        let found = plcopen::export(&files, PLC).err().unwrap_or_default();
        found.first().map(|d| (d.code, d.location.line))
    };
    assert_eq!(refused(PUMP, "FUNCTION_BLOCK FB_Pump\n", "FUNCTION_BLOCK FB_Pump (* \u{7} *)\n"), Some(("IRON-E158", 1)));
    assert_eq!(
        refused(PUMP, "FUNCTION_BLOCK FB_Pump\n", "(*@KEY@:DESCRIPTION*)\nx\n(*@KEY@:END_DESCRIPTION*)\nFUNCTION_BLOCK FB_Pump\n"),
        Some(("IRON-E150", 1))
    );
    assert_eq!(refused(STATION, "station_running := ", "station_runing := ").map(|d| d.0), Some("IRON-E150"));
    assert_eq!(plcopen::export(&without_program(&example()), PLC).err().unwrap()[0].code, "IRON-E158");
}
