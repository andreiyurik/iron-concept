use iron_core::{plc, plcopen, sim, Diagnostic, Files};
use iron_testkit::dir::TempDir;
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
    let of_this_version = replaced(&golden, r#"productVersion="0.0.0""#, concat!(r#"productVersion=""#, env!("CARGO_PKG_VERSION"), '"'));
    assert_eq!(exported(&example()), of_this_version);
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
        replaced(&xml, "<pous>", &format!("<pous>\n<pou name=\"Unit\" pouType=\"functionBlock\"><interface />\n{inside}\n</pou>"))
            .replace("name=\"FB_Pump\" />", "name=\"Unit\" />")
            .replace(": FB_Pump;", ": Unit;")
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
        (
            without_plain_text(&variable("<variable name=\"v\"><type><pointer><baseType><INT /></baseType></pointer></type></variable>")),
            "<pointer>",
        ),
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

#[test]
fn req_plc_013_every_elementary_type_is_written_as_itself_and_none_as_a_name() {
    const TYPES: [&str; 23] = [
        "BOOL", "BYTE", "WORD", "DWORD", "LWORD", "SINT", "INT", "DINT", "LINT", "USINT", "UINT", "UDINT", "ULINT", "REAL", "LREAL",
        "TIME", "DATE", "TOD", "DT", "LTIME", "LDATE", "LTOD", "LDT",
    ];
    let members: String = TYPES.iter().map(|ty| format!("    of_{ty} : {ty};\n")).collect();
    let members = members + "    with_a_value : TIME := T#5s;\n    in_small_letters : time := T#5s;\n";
    let mut files = example();
    files.insert("plc/ps_plc/ST_All.st".into(), format!("TYPE ST_All :\nSTRUCT\n{members}END_STRUCT\nEND_TYPE\n"));
    let xml = exported(&files);
    for ty in TYPES {
        assert!(!xml.contains(&format!("<derived name=\"{ty}\"")), "{ty} is written as a name");
        assert!(xml.contains(&format!("<{ty} />")), "{ty} is missing");
    }
    assert_eq!(imported(&files, &xml).files, Files::new());
}

#[test]
fn req_plc_013_a_tag_on_a_commands_variable_is_not_said_to_be_computed() {
    let mut files = example();
    let station = files.get_mut("config/tags/station.yaml").unwrap();
    station.push_str("  run:\n    source: modbus://ps_plc/coil/0x0000\n    type: bool\n");
    let export = plcopen::export(&files, PLC).unwrap();
    let flows: Vec<_> = export.points.iter().filter(|p| p.variable == "station_run").map(|p| (p.kind, p.flow)).collect();
    assert_eq!(flows, [("command", "the program reads it"), ("tag", "a command writes it, the program reads it")]);
}

fn documented_limit(xml: &str) -> String {
    replaced(
        xml,
        "<variable name=\"current_limit\">",
        "<variable name=\"current_limit\"><documentation><xhtml xmlns=\"http://www.w3.org/1999/xhtml\">amperes at 400 V</xhtml></documentation>",
    )
}

#[test]
fn req_plc_020_a_pragma_in_the_plain_text_is_kept() {
    let xml = exported(&example());
    let xml = replaced(&xml, "FUNCTION_BLOCK FB_Pump", "{attribute 'no_copy'}\nFUNCTION_BLOCK FB_Pump");
    let xml = replaced(&xml, "  current_limit : REAL;", "  {attribute 'hide'}\n  current_limit : REAL;");
    let back = imported(&example(), &xml);
    let mut after = example();
    after.extend(back.files);
    assert!(
        after[PUMP].contains("{attribute 'no_copy'}\nFUNCTION_BLOCK") && after[PUMP].contains("{attribute 'hide'}\n"),
        "{}",
        after[PUMP]
    );
    assert_eq!(iron_core::validate(&after).errors(), 0, "{:#?}", iron_core::validate(&after).diagnostics);
    assert_eq!(imported(&after, &exported(&after)).files, Files::new());
    let unsimulated = |files: &Files| {
        let report = iron_core::validate(files);
        let found = report.diagnostics.iter().filter(|d| d.code == "IRON-W153").map(|d| (d.message.clone(), d.location.line));
        found.collect::<Vec<_>>()
    };
    assert_eq!(unsimulated(&after), [("IRON does not simulate what the attribute no_copy does".to_string(), 1)]);
    after.insert(PUMP.into(), after[PUMP].replace("'no_copy'", "'pack_mode' := '1'"));
    assert!(unsimulated(&after)[0].0.contains("attribute pack_mode does"), "{:?}", unsimulated(&after));
    let elsewhere = "<data name=\"http://www.3s-software.com/plcopenxml/attributes\" handleUnknown=\"implementation\"><Attributes><Attribute Name=\"noinit\" Value=\"\" /></Attributes></data>";
    let back = imported(&example(), &replaced(&xml, "<addData>", &format!("<addData>{elsewhere}")));
    assert!(back.diagnostics.iter().any(|d| d.message.contains("the pragma noinit of")), "{:#?}", back.diagnostics);
    let conditional = replaced(&xml, "{attribute 'hide'}", "{IF defined (test)}");
    assert!(refused(&conditional)[0].message.contains("pragma"), "{:#?}", refused(&conditional));
}

#[test]
fn req_plc_020_a_comment_held_only_by_the_structure_is_named() {
    let files = example();
    let xml = documented_limit(&without_plain_text(&exported(&files)));
    let named = |files: &Files| {
        let back = imported(files, &xml);
        back.diagnostics.iter().filter(|d| d.code == "IRON-W152" && d.message.contains("amperes at 400 V")).count()
    };
    assert_eq!(named(&files), 1, "unchanged");
    assert_eq!(named(&without_program(&files)), 1, "added");
    let mut commented = files.clone();
    commented.insert(PUMP.into(), files[PUMP].replace("  current_limit : REAL;", "  current_limit : REAL; (* amperes at 400 V *)"));
    assert_eq!(named(&commented), 0, "the text in Git has it");
    let above = "  // amperes\n  // at 400 V\n  current_limit : REAL;";
    commented.insert(PUMP.into(), files[PUMP].replace("  current_limit : REAL;", above));
    assert_eq!(named(&commented), 0, "the text in Git has it in two lines");
    for word in ["reset", "fault", "BOOL"] {
        let back = imported(&files, &xml.replace("amperes at 400 V", word));
        let said = format!("the comment \"{word}\"");
        assert!(back.diagnostics.iter().any(|d| d.message.contains(&said)), "{word}: {:#?}", back.diagnostics);
    }
}

#[test]
fn req_plc_020_a_file_that_contradicts_itself_is_refused() {
    let xml = exported(&with_everything());
    let spelled_out = replaced(&xml, "<simpleValue value=\"-1.5\" />", "<simpleValue value=\"REAL#-1.5\" />");
    let spelled_out = replaced(&spelled_out, "lower=\"1\" upper=\"2\"", "lower=\"1\" upper=\"(1 + 1)\"").replace("1..2]", "1..1+1]");
    assert_eq!(imported(&with_everything(), &spelled_out).emptied, Vec::<String>::new());
    let first = |xml: &str| plcopen::import(&with_everything(), PLC, XML, xml).err().map(|d| d[0].message.clone()).unwrap_or_default();
    let value = first(&replaced(&xml, "<simpleValue value=\"-1.5\" />", "<simpleValue value=\"-2.5\" />"));
    assert!(value.contains("TYPE Sample") && value.contains("value : REAL := -2.5"), "{value}");
    assert!(!value.contains([';', '\n']), "{value:?}");
    let name = first(&replaced(&xml, "<variable name=\"total\">", "<variable name=\"totals\">"));
    assert!(name.contains("FUNCTION_BLOCK FB_Record") && name.contains("total"), "{name}");
    assert!(name.contains(" in VAR") && !name.contains([';', '\n']), "{name:?}");
    assert!(first(&replaced(&xml, "<variable name=\"total\">", "<variable name=\"total\" address=\"%MD4\">")).contains("total AT %MD4"));
    assert!(first(&replaced(&xml, "<localVars retain=\"true\">", "<localVars persistent=\"true\">")).contains("PERSISTENT"));
    let twice = replaced(&xml, "<interface>", "<interface /><interface>");
    assert!(first(&twice).contains("more than one interface"), "{}", first(&twice));
    let text = "<xhtml xmlns=\"http://www.w3.org/1999/xhtml\">";
    let twice = replaced(&xml, &format!("<ST>\n            {text}"), &format!("<ST><xhtml />\n            {text}"));
    assert!(first(&twice).contains("marked-up text"), "{}", first(&twice));
}

#[test]
fn req_plc_019_a_body_emptied_in_the_plc_tool_has_its_own_line() {
    let xml = exported(&example());
    let at = xml.find("<pou name=\"FB_Pump\"").unwrap();
    let body = at + xml[at..].find("<body>").unwrap()..at + xml[at..].find("</body>").unwrap() + "</body>".len();
    let mut emptied = xml.clone();
    emptied.replace_range(body, "");
    let back = imported(&example(), &emptied);
    assert_eq!((back.emptied.clone(), back.changed.len()), (vec!["FUNCTION_BLOCK FB_Pump".to_string()], 0));
    assert!(back.text().contains("lost all its code: FUNCTION_BLOCK FB_Pump"), "{}", back.text());
}

#[test]
fn req_plc_019_a_comment_at_the_end_of_a_line_stays_with_its_type() {
    let mut files = example();
    let types = "TYPE\n  First : INT(0..5); // the first\n  Second : INT(0..6); // the second\nEND_TYPE\n";
    files.insert("plc/ps_plc/types.st".into(), types.into());
    let xml =
        replaced(&exported(&files), "<range lower=\"0\" upper=\"6\"", "<range lower=\"0\" upper=\"7\"").replace("INT(0..6)", "INT(0..7)");
    let first = xml.find("<dataType name=\"First\">").unwrap();
    let first = &xml[first..first + xml[first..].find("</dataType>").unwrap()];
    assert!(first.contains("// the first") && !first.contains("second"), "{first}");
    assert_eq!(imported(&files, &xml).files["plc/ps_plc/types.st"], types.replace("0..6", "0..7"));
}

#[test]
fn req_plc_021_a_flood_of_namespaces_or_attributes_is_refused() {
    let nest: String =
        (0..50).map(|n| format!("<n{n} {}>", (0..400).map(|k| format!("xmlns:p{n}_{k}=\"u\" ")).collect::<String>())).collect();
    let flood = format!("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">{nest}{}", "<y xmlns:z=\"u\"/>".repeat(20_000));
    let many = format!("<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">{}</project>", "<y xmlns:z=\"u\"/>".repeat(2_000));
    let wide = format!("<project {}/>", (0..200).map(|n| format!("a{n}=\"\" ")).collect::<String>());
    for (xml, said) in [(flood, "attributes"), (many, "namespace"), (wide, "attributes")] {
        let found = refused(&xml);
        assert!(found.len() == 1 && found[0].message.contains(said), "{said}: {found:#?}");
    }
}

#[test]
fn req_plc_023_a_program_too_large_to_check_is_refused_before_it_is_read() {
    let xml = exported(&example());
    let huge = replaced(&xml, "station_running := ", &format!("{}station_running := ", "station_running := FALSE;\n".repeat(60_000)));
    let found = refused(&huge);
    assert!(found.len() == 1 && found[0].message.contains("larger than 1 MB"), "{found:#?}");
    assert!(found[0].location.line > 1, "{found:#?}");
    let unused = replaced(FOREIGN, "Count := Count + 1;", &"Count := Count + 1;\n".repeat(60_000));
    let unused = unused.replace("<Method name=\"Reset\"", "<Attributes name=\"Reset\"").replace("</Method>", "</Attributes>");
    let unused = unused.replace("plcopenxml/method", "plcopenxml/attributes");
    let found = foreign(&unused).expect_err("what follows an oversized block would be missing without a word");
    assert!(found[0].message.contains("larger than 1 MB"), "{found:#?}");
}

#[test]
fn req_plc_022_an_unknown_connection_is_refused_before_a_diff() {
    for name in ["ps_plcc", "../ps_plc"] {
        let said = plcopen::connection(&example(), Some(name.into())).unwrap_err();
        assert!(said.contains(name) && said.contains("ps_plc"), "{said}");
    }
    assert_eq!(plcopen::connection(&example(), Some(PLC.into())), Ok(PLC.to_string()));
}

#[test]
fn req_plc_013_the_next_step_follows_the_protocol() {
    let steps = |uri: &str| {
        let mut export = plcopen::export(&example(), PLC).unwrap();
        export.points.iter_mut().for_each(|p| p.address = p.address.replace("modbus://", &format!("{uri}://")));
        export.text("x.xml")
    };
    assert!(steps("modbus").contains("Map these variables"));
    let opcua = steps("opcua");
    assert!(opcua.contains("symbol configuration") && !opcua.contains("Map these"), "{opcua}");
    let mqtt = steps("mqtt");
    assert!(mqtt.contains("MQTT library") && !mqtt.contains("Map these"), "{mqtt}");
    let s7 = steps("s7");
    assert!(s7.contains("TIA Portal does not import") && !s7.contains("Project > Import"), "{s7}");
}

const FOREIGN: &str = include_str!("fixtures/foreign.xml");
const FOREIGN_NAMES: &str = "plc/fill_plc/names.yaml";

fn around_the_foreign_program() -> Files {
    let config = [
        ("config/connections.yaml", "fill_plc: { host: 192.168.60.20 }\n"),
        (
            "config/tags/fill.yaml",
            "fill:\n  start_button: { source: 'modbus://fill_plc/discrete/0', type: bool }\n  emergency_stop: { source: 'modbus://fill_plc/discrete/1', type: bool }\n  valve: { source: 'modbus://fill_plc/discrete/2', type: bool }\n  batches: { source: 'modbus://fill_plc/input/0', type: int16, range: [0, 1000] }\n  status: { source: 'modbus://fill_plc/holding/1', type: uint16, range: [0, 1000] }\n  level_raw: { source: 'modbus://fill_plc/holding/2', type: float32, range: [0, 1000] }\n  level: { source: 'modbus://fill_plc/holding/4', type: float32, range: [0, 1000] }\n",
        ),
        (
            "config/commands/fill.yaml",
            "fill:\n  start: { target: 'modbus://fill_plc/coil/0', type: bool, description: Start one batch, requires_role: operator, feedback_tag: fill.valve, feedback_timeout: 2s }\n",
        ),
        (
            FOREIGN_NAMES,
            "fill.start_button: xStartBtn\nfill.emergency_stop: xEStop\nfill.valve: xValveQ\nfill.batches: iBatches\nfill.status: wStatus\nfill.level_raw: rLevelRaw\nfill.level: rLevel\nfill.start: xRemoteStart\n",
        ),
        (
            "test/sim/scenarios/batch.yaml",
            "name: one batch\ntimeline:\n  - { t: 0s, set: { fill.level_raw: 250 } }\n  - { t: 1s, command: { fill.start: true } }\n  - { t: 5s, set: { fill.emergency_stop: true } }\nassertions:\n  - { at: 1200ms, expect: { fill.valve: false } }\n  - { at: 2s, expect: { fill.valve: true, fill.batches: 0, fill.status: 1, fill.level: 25 } }\n  - { at: 4s, expect: { fill.valve: false, fill.batches: 1 } }\n  - { at: 6s, expect: { fill.status: 2 } }\n",
        ),
    ];
    config.into_iter().map(|(file, text)| (file.to_string(), text.to_string())).collect()
}

fn foreign(xml: &str) -> Result<plcopen::Imported, Vec<Diagnostic>> {
    plcopen::import(&around_the_foreign_program(), "fill_plc", XML, xml)
}

fn with_the_foreign_program() -> Files {
    let mut files = around_the_foreign_program();
    files.extend(foreign(FOREIGN).unwrap_or_else(|d| panic!("{d:#?}")).files);
    files
}

#[test]
fn req_plc_024_a_program_not_written_for_iron_runs_under_its_own_names() {
    let files = with_the_foreign_program();
    let report = plc::validate(&files);
    let of_the_program = report.diagnostics.iter().map(|d| d.code).filter(|code| !code.starts_with("IRON-W0"));
    assert_eq!(of_the_program.collect::<Vec<_>>(), ["IRON-W154"], "{:#?}", report.diagnostics);
    let outcomes = sim::test(&files, sim::TIME_LIMIT).unwrap();
    assert!(outcomes.len() == 1 && outcomes[0].passed, "{outcomes:#?}");
}

#[test]
fn req_plc_025_a_variable_list_keeps_its_name_addresses_and_comments_both_ways() {
    let files = with_the_foreign_program();
    let list = &files["plc/fill_plc/GVL.st"];
    for part in ["VAR_GLOBAL\n", "VAR_GLOBAL CONSTANT\n", "wStatus AT %MW1 : WORD;", "rLevelFactor : REAL := 0.1;"] {
        assert!(list.contains(part), "{part}: {list}");
    }
    let xml = plcopen::export(&files, "fill_plc").unwrap_or_else(|d| panic!("{d:#?}")).xml;
    assert_eq!(xml.matches("<globalVars name=\"GVL\"").count(), 2);
    let listed = plcopen::export(&files, "fill_plc").unwrap().text("x.xml");
    assert!(listed.lines().any(|line| line.contains("wStatus AT %MW1 ") && line.contains("fill.status")), "{listed}");
    assert!(xml.contains("<variable name=\"wStatus\" address=\"%MW1\">") && xml.contains("<value name=\"Done\" value=\"20\" />"), "{xml}");
    let back = plcopen::import(&files, "fill_plc", XML, &xml).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!((back.files, back.unchanged.len()), (Files::new(), 7), "{:#?}", back.changed);
    let edited = replaced(&xml.replace("rLevelFactor : REAL := 0.1", "rLevelFactor : REAL := 0.2"), "value=\"0.1\"", "value=\"0.2\"");
    let back = plcopen::import(&files, "fill_plc", XML, &edited).unwrap();
    assert_eq!(back.changed, ["VAR_GLOBAL GVL"]);
    assert_eq!(back.files, [("plc/fill_plc/GVL.st".to_string(), list.replace("0.1", "0.2"))].into());
    let escape = FOREIGN.replace("name=\"GVL\"", "name=\"../GVL\"");
    let elsewhere = foreign(&escape).map(|back| back.files.into_keys().collect::<Vec<_>>()).unwrap_or_default();
    assert!(elsewhere.iter().all(|file| !file.contains("..")), "{elsewhere:?}");
}

#[test]
fn req_plc_026_what_no_task_reaches_is_left_out_by_name_and_what_one_reaches_refuses_the_file() {
    let back = foreign(FOREIGN).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(back.left_out, ["FUNCTION_BLOCK FB_Counter", "FUNCTION_BLOCK FB_Shift"]);
    assert!(back.files.keys().all(|file| !file.contains("counter") && !file.contains("shift")), "{:?}", back.files.keys());
    let named = |part: &str| back.diagnostics.iter().filter(|d| d.code == "IRON-W152" && d.message.contains(part)).count();
    for part in ["FB_Counter: the method Reset", "FB_Shift: it uses FUNCTION_BLOCK FB_Counter", "calls CheckBounds by itself"] {
        assert_eq!(named(part), 1, "{part}: {:#?}", back.diagnostics);
    }
    assert!(back.text().contains("not imported: FUNCTION_BLOCK FB_Shift"));
    let reached = replaced(FOREIGN, "fbDelay(IN", "fbLost(); fbDelay(IN").replace(
        "<variable name=\"fbDelay\">",
        "<variable name=\"fbLost\"><type><derived name=\"FB_Shift\" /></type></variable><variable name=\"fbDelay\">",
    );
    let refused = foreign(&reached).expect_err("a block the program runs was left out");
    assert!(refused[0].code == "IRON-E158" && refused[0].message.contains("the method Reset"), "{refused:#?}");
    let mut files = with_the_foreign_program();
    files.insert(
        "plc/fill_plc/fb_counter.st".into(),
        "FUNCTION_BLOCK FB_Counter\nVAR n : INT; END_VAR\nn := 1;\nEND_FUNCTION_BLOCK\n".into(),
    );
    assert!(plcopen::import(&files, "fill_plc", XML, FOREIGN).is_err(), "the text in Git would silently differ from the PLC");
    let counter = &FOREIGN[FOREIGN.find("<pou name=\"FB_Counter\"").unwrap()..FOREIGN.find("<pou name=\"FB_Shift\"").unwrap()];
    let header = &FOREIGN[..FOREIGN.find("<types>").unwrap()];
    let only_the_blocked = format!("{header}<types><pous>{counter}</pous></types></project>");
    let nothing = foreign(&only_the_blocked).expect_err("an import of nothing passed");
    assert!(nothing[0].message.contains("FB_Counter: the method Reset"), "{nothing:#?}");
    let unknown = replaced(FOREIGN, "<derived name=\"FB_Counter\" />", "<derived name=\"FB_OfALibrary\" />");
    let refused_by_the_compiler = foreign(&unknown).unwrap_or_else(|d| panic!("{d:#?}"));
    let named = &refused_by_the_compiler.diagnostics;
    assert!(named.iter().any(|d| d.message.contains("FB_Shift: the compiler refuses it")), "{named:#?}");
    let drawn = replaced(
        FOREIGN,
        "<task name=\"MainTask\"",
        "<task name=\"VISU_TASK\" interval=\"PT0.1S\" priority=\"31\"><pouInstance name=\"VisuElems.Visu_Prg\" typeName=\"\" /></task>\n<task name=\"MainTask\"",
    );
    let drawn = foreign(&drawn).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(drawn.files, back.files);
    assert!(drawn.diagnostics.iter().any(|d| d.message.contains("VisuElems.Visu_Prg in the task VISU_TASK")), "{:#?}", drawn.diagnostics);
    let library = replaced(FOREIGN, "fbStart(CLK", "Lib_Log(1); fbStart(CLK");
    let mut after = around_the_foreign_program();
    after.extend(foreign(&library).unwrap().files);
    assert!(plc::validate(&after).errors() > 0, "a program that calls a library is refused by the compiler");
}

#[test]
fn req_plc_024_025_a_shared_list_and_a_packages_list_are_named_like_the_programs_own() {
    let own = "plc/fill_plc/GVL.st";
    let moved = |to: &str| {
        let mut files = with_the_foreign_program();
        let list = files.remove(own).unwrap();
        files.insert(to.to_string(), list);
        files
    };
    let shared = moved("plc/GVL.st");
    let outcomes = sim::test(&shared, sim::TIME_LIMIT).unwrap_or_else(|report| panic!("{}", report.text()));
    assert!(outcomes.len() == 1 && outcomes[0].passed, "{outcomes:#?}");
    let from_a_package = moved("packages/fill/plc/GVL.st");
    let of_the_program = |files: &Files| {
        let report = plc::validate(files);
        report.diagnostics.into_iter().filter(|d| d.code.starts_with("IRON-E15")).map(|d| d.message).collect::<Vec<_>>()
    };
    assert_eq!(of_the_program(&from_a_package), Vec::<String>::new());
    assert_eq!(plc::check(&from_a_package).logic.iter().map(|l| l.tags.len()).collect::<Vec<_>>(), [7]);

    let xml = plcopen::export(&shared, "fill_plc").unwrap_or_else(|d| panic!("{d:#?}")).xml;
    assert_eq!(plcopen::import(&shared, "fill_plc", XML, &xml).unwrap_or_else(|d| panic!("{d:#?}")).files, Files::new());
    let edited = replaced(&xml.replace("rLevelFactor : REAL := 0.1", "rLevelFactor : REAL := 0.2"), "value=\"0.1\"", "value=\"0.2\"");
    let back = plcopen::import(&shared, "fill_plc", XML, &edited).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(back.files.keys().collect::<Vec<_>>(), ["plc/GVL.st"]);
    let refused = plcopen::import(&from_a_package, "fill_plc", XML, &edited).expect_err("an import changed a package");
    assert_eq!(refused[0].location.file, "packages/fill/plc/GVL.st");

    let mut twice = with_the_foreign_program();
    twice.insert("plc/GVL.st".into(), "VAR_GLOBAL\n  other : INT;\nEND_VAR\n".into());
    assert!(of_the_program(&twice)[0].contains("a list of global variables named GVL too"), "{:?}", of_the_program(&twice));
}

#[test]
fn req_plc_024_a_wrong_name_is_an_error_at_its_line() {
    let said = |from: &str, to: &str, code: &str| {
        let mut files = with_the_foreign_program();
        let names = replaced(&files[FOREIGN_NAMES], from, to);
        files.insert(FOREIGN_NAMES.into(), names);
        let report = plc::validate(&files);
        let first = report.diagnostics.iter().find(|d| d.code == code).cloned();
        first.map(|d| (d.code, d.location.file, d.location.line, d.message)).unwrap_or_default()
    };
    for (from, to, line, part) in [
        ("fill.valve: xValveQ", "fill.valv: xValveQ", 3, "fill.valv is no tag or command"),
        ("xValveQ", "xValve", 3, "no variable xValve"),
        ("xValveQ", "GVL.wStatus", 3, "no variable GVL.wStatus"),
        ("xValveQ", "stLast", 3, "holds one value"),
        ("xValveQ", "[a]", 3, "names no variable"),
        ("iBatches", "iBatches: 2", 4, ""),
    ] {
        let (code, file, at, message) = said(from, to, "IRON-E159");
        assert_eq!((code, file.as_str(), at), ("IRON-E159", FOREIGN_NAMES, line), "{to}: {message}");
        assert!(message.contains(part), "{to}: {message}");
    }
    assert_eq!(said("fill.status: wStatus", "fill.status: rLevel", "IRON-E156").0, "IRON-E156");
    assert_eq!(said("fill.batches: iBatches", "fill.batches: eStep", "IRON-E153").0, "IRON-E153");
    let mut unwritten = with_the_foreign_program();
    let program =
        replaced(&unwritten["plc/fill_plc/prg_fill.st"], "  xStartBtn AT %IX0.0", "  xNever : BOOL := FALSE;\n  xStartBtn AT %IX0.0");
    unwritten.insert("plc/fill_plc/prg_fill.st".into(), program.replace("OR GVL.xRemoteStart", "OR xNever"));
    unwritten.insert(FOREIGN_NAMES.into(), unwritten[FOREIGN_NAMES].replace("xRemoteStart", "xNever"));
    let report = plc::validate(&unwritten);
    assert!(report.diagnostics.iter().any(|d| d.code == "IRON-E159" && d.message.contains("holds constant")), "{:#?}", report.diagnostics);
    let mut alone = around_the_foreign_program();
    alone.retain(|file, _| !file.starts_with("test/"));
    assert_eq!(plc::validate(&alone).diagnostics.iter().filter(|d| d.code == "IRON-E159").count(), 1);
    for elsewhere in [
        "fill_plc/Names.yaml",
        "fill_plc/names.yml",
        "fill_plc/NAMES.YAML",
        "names.yaml",
        "fill_plc/lists/names.yaml",
        "fill_plc/tags.yaml",
    ] {
        let dir = TempDir::new("plc-names");
        let site = dir.path().join("site");
        let mut files = with_the_foreign_program();
        let names = files.remove(FOREIGN_NAMES).unwrap();
        let place = format!("plc/{elsewhere}");
        files.insert(place.clone(), names);
        iron_core::project::create(&site, &files).unwrap();
        let report = plc::validate(&iron_core::project::load(&site).unwrap());
        let lost = report.diagnostics.iter().filter(|d| d.code == "IRON-E159" && d.location.file == place).count();
        assert_eq!(lost, 1, "{place}: {:#?}", report.diagnostics);
    }
}

#[test]
fn req_plc_024_names_are_reviewed_like_the_program() {
    let before = with_the_foreign_program();
    let mut after = before.clone();
    after.insert(FOREIGN_NAMES.into(), before[FOREIGN_NAMES].replace("xRemoteStart", "xEStop2"));
    let changes = iron_core::equipment::changes(&before, &after);
    assert_eq!(changes.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), [FOREIGN_NAMES]);
    assert!(changes[0].commands.contains("fill.start"));
}

#[test]
fn req_plc_031_the_list_says_how_many_registers_a_value_takes_and_their_order() {
    let listed = |order: &str, query: &str| {
        let mut files = example();
        let connections = files["config/connections.yaml"].clone();
        files.insert("config/connections.yaml".into(), format!("{}{order}", connections.trim_end()));
        let of_the_type = files["config/types/pump.yaml"].clone();
        let line = of_the_type.lines().find(|l| l.contains("source:") && l.contains("/input/")).unwrap();
        files.insert("config/types/pump.yaml".into(), of_the_type.replace(line, &with_the_query(line, query)));
        let exported = plcopen::export(&files, "ps_plc").unwrap_or_else(|d| panic!("{d:#?}"));
        (exported.text("x.xml"), serde_json::to_value(&exported.points).unwrap())
    };
    let current = |text: &str| text.lines().find(|l| l.contains("pump_1_motor_current")).unwrap().to_string();
    let (text, json) = listed("", "");
    assert!(current(&text).contains(", 2 registers, high word first (ABCD)  tag "), "{text}");
    assert!(text.lines().filter(|l| l.contains("BOOL")).all(|l| !l.contains("register")), "{text}");
    let point = json.as_array().unwrap().iter().find(|p| p["path"] == "pump_1.motor_current").unwrap();
    assert_eq!((&point["registers"], &point["order"]), (&serde_json::json!(2), &serde_json::json!("ABCD")));
    let of_the_connection = "\n  order: CDAB\n";
    assert!(current(&listed(of_the_connection, "").0).contains(", 2 registers, low word first (CDAB)"));
    let (own, _) = listed(of_the_connection, "?order=BADC");
    assert!(current(&own).contains(", 2 registers, high word first, bytes swapped (BADC)"), "{own}");
}

fn with_the_query(line: &str, query: &str) -> String {
    match line.strip_suffix('"') {
        Some(open) => format!("{open}{query}\""),
        None => format!("{line}{query}"),
    }
}
