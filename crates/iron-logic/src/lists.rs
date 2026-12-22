use crate::outline::{Content, Kind, Object, Outline, Scope};
use crate::{options, Problem};
use ironplc_dsl::core::FileId;
use ironplc_parser::token::{Token, TokenType};
use ironplc_parser::tokenize_program;
use std::collections::{BTreeMap, BTreeSet};

type File<'a> = (&'a str, &'a str, &'a Outline);
type Lists = BTreeMap<String, BTreeSet<String>>;

fn declared(object: &Object, own: bool) -> BTreeSet<String> {
    let Content::Unit { sections, .. } = &object.content else { return BTreeSet::new() };
    let sections = sections.iter().filter(|s| !own || s.scope != Scope::External);
    sections.flat_map(|s| &s.variables).map(|v| v.name.to_ascii_lowercase()).collect()
}

fn lists(outlines: &[File]) -> Result<Lists, Problem> {
    let mut lists = Lists::new();
    let (mut files, mut owner): (BTreeMap<String, &str>, BTreeMap<String, &str>) = Default::default();
    for (file, _, outline) in outlines {
        for list in outline.objects.iter().filter(|o| o.kind == Kind::Globals) {
            let refused = |message: String| Problem {
                code: None,
                file: (*file).to_string(),
                start: list.span.start,
                end: list.span.end,
                message,
                help: "Rename one of them.".to_string(),
            };
            if let Some(other) = files.insert(list.name.to_ascii_lowercase(), file) {
                return Err(refused(format!("{other} is a list of global variables named {} too", list.name)));
            }
            let names = declared(list, false);
            for name in &names {
                if let Some(other) = owner.insert(name.clone(), file) {
                    return Err(refused(format!(
                        "the global variable {name} is declared in {other} too, and the compiler does not tell the two apart"
                    )));
                }
            }
            lists.insert(list.name.to_ascii_lowercase(), names);
        }
    }
    Ok(lists)
}

pub fn unqualified(outlines: &[File]) -> Result<BTreeMap<String, String>, Problem> {
    let lists = lists(outlines)?;
    let mut changed = BTreeMap::new();
    if lists.is_empty() {
        return Ok(changed);
    }
    for (file, text, outline) in outlines {
        let tokens = tokenize_program(text, &FileId::from_string(file), &options(), 0, 0).0;
        let blank = [TokenType::Whitespace, TokenType::Newline, TokenType::Comment, TokenType::Pragma];
        let tokens: Vec<&Token> = tokens.iter().filter(|t| !blank.contains(&t.token_type)).collect();
        let locals: Vec<(&Object, BTreeSet<String>)> = outline.objects.iter().map(|o| (o, declared(o, true))).collect();
        let mut out = (*text).to_string();
        for at in 0..tokens.len().saturating_sub(2) {
            let [list, dot, member] = [tokens[at], tokens[at + 1], tokens[at + 2]];
            let follows_a_dot = at > 0 && tokens[at - 1].token_type == TokenType::Period;
            let names_a_list = list.token_type == TokenType::Identifier && dot.token_type == TokenType::Period && !follows_a_dot;
            let Some(members) = lists.get(&list.text.to_ascii_lowercase()).filter(|_| names_a_list) else { continue };
            let member_name = member.text.to_ascii_lowercase();
            let inside = locals.iter().find(|(o, _)| o.span.contains(&list.span.start) && o.kind != Kind::Globals);
            let hides = |name: &str| inside.is_some_and(|(_, own)| own.contains(name));
            if hides(&list.text.to_ascii_lowercase()) || !members.contains(&member_name) {
                continue;
            }
            if hides(&member_name) {
                return Err(Problem::ours(
                    &member.span,
                    format!(
                        "{}.{} has the name of a variable declared here, and the compiler does not tell the two apart",
                        list.text, member.text
                    ),
                    "Rename the local variable.",
                ));
            }
            for token in [list, dot] {
                out.replace_range(token.span.start..token.span.end, &" ".repeat(token.span.end - token.span.start));
            }
        }
        if out != *text {
            changed.insert((*file).to_string(), out);
        }
    }
    Ok(changed)
}
