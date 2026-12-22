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
    assert!(first(&replaced(&xml, "<variable name=\"total\">", "<variable name=\"total\" address=\"%MD4\">")).contains("placed at %MD4"));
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
