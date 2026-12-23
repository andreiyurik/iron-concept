use crate::lists::{declared, File};
use crate::outline::Kind;
use crate::Problem;

const UNDEFINED_VARIABLE: &str = "P4007";
const UNDEFINED_INSTANCE: &str = "P4012";
const CALL_OF_AN_ELEMENT: &str = "P4123";
const SUGGESTION: &str = "did you mean";

pub fn with_a_hint(problem: Problem, outlines: &[File]) -> Problem {
    let hint = match problem.code.as_deref() {
        Some(UNDEFINED_VARIABLE | UNDEFINED_INSTANCE) => of_a_missing_list(&problem, outlines),
        Some(CALL_OF_AN_ELEMENT) => text_from(&problem, outlines).and_then(of_a_call_through_an_index),
        _ => None,
    };
    match hint {
        Some(help) => Problem { help, ..problem },
        None => problem,
    }
}

fn text_from<'a>(problem: &Problem, outlines: &[File<'a>]) -> Option<&'a str> {
    let (_, text, _) = outlines.iter().find(|(file, _, _)| *file == problem.file)?;
    text.get(problem.start..)
}

fn word(text: &str) -> &str {
    text.split(|c: char| !is_part_of_a_word(c)).next().unwrap_or_default()
}

fn is_part_of_a_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn of_a_call_through_an_index(text: &str) -> Option<String> {
    let (mut depth, mut subscript) = (0_usize, None);
    for (at, c) in text.char_indices() {
        match c {
            '[' if depth == 0 => (depth, subscript) = (1, Some(at)),
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '(' if depth == 0 => break,
            _ => {}
        }
    }
    let path = text[..subscript?].trim_end();
    let start = path.rfind(|c: char| !is_part_of_a_word(c)).map_or(0, |at| at + 1);
    let name = &path[start..];
    Some(format!("Declare each instance under a name of its own, such as {name}_1 and {name}_2, and call each by its name: {path}_1(...);"))
}

fn of_a_missing_list(problem: &Problem, outlines: &[File]) -> Option<String> {
    let text = text_from(problem, outlines)?;
    let list = word(text);
    let member = word(text[list.len()..].trim_start().strip_prefix('.')?.trim_start());
    if list.is_empty() || member.is_empty() || member.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let lists = || {
        let objects = outlines.iter().flat_map(|(file, _, outline)| outline.objects.iter().map(move |object| (file, object)));
        objects.filter(|(_, object)| object.kind == Kind::Globals)
    };
    let holder = lists().find(|(_, object)| declared(object, false).contains(&member.to_ascii_lowercase()));
    let instead = holder.map(|(file, object)| format!(" The list in {file} declares {member}: write {}.{member}.", object.name));
    let instead = instead.unwrap_or_default();
    if let Some((file, _)) = lists().find(|(_, object)| object.name.eq_ignore_ascii_case(list)) {
        return Some(format!("The list {list} in {file} has no variable {member}.{instead}"));
    }
    if problem.message.contains(SUGGESTION) {
        return None;
    }
    Some(format!("Declare {list} here. If it is a list of global variables, put its VAR_GLOBAL block in {list}.st: a list is named after its file.{instead}"))
}
