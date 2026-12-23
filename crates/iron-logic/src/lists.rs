use crate::addresses::sections;
use crate::outline::{attribute, Content, Kind, Object, Outline, Scope, Type};
use crate::{options, Problem};
use ironplc_dsl::common::{
    ConstantRef, EnumeratedSpecificationValues, EnumeratedValue, EnumeratedValuesInitializer, IntegerRef, LateResolvedInitialValue, Library,
};
use ironplc_dsl::core::{FileId, Id};
use ironplc_dsl::textual::{For, LateBound, NamedVariable, PathHead, StructuredVariable, SymbolicVariableKind};
use ironplc_dsl::visitor::Visitor;
use ironplc_parser::token::{Token, TokenType};
use ironplc_parser::tokenize_program;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

pub type File<'a> = (&'a str, &'a str, &'a Outline);
type Lists = BTreeMap<String, BTreeSet<String>>;

const QUALIFIED_ONLY: &str = "qualified_only";

pub fn declared(object: &Object, own: bool) -> BTreeSet<String> {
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

#[derive(Default)]
pub struct Unqualified {
    pub texts: BTreeMap<String, String>,
    pub written_with_a_list: BTreeSet<(String, usize)>,
}

pub fn unqualified(outlines: &[File]) -> Result<Unqualified, Problem> {
    let lists = lists(outlines)?;
    let mut changed = Unqualified::default();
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
            changed.written_with_a_list.insert(((*file).to_string(), member.span.start));
            for token in [list, dot] {
                out.replace_range(token.span.start..token.span.end, &" ".repeat(token.span.end - token.span.start));
            }
        }
        if out != *text {
            changed.texts.insert((*file).to_string(), out);
        }
    }
    Ok(changed)
}

fn is_qualified_only(file: &str, text: &str, object: &Object) -> bool {
    let tokens = tokenize_program(&text[object.span.clone()], &FileId::from_string(file), &options(), 0, 0).0;
    let before = tokens.iter().take_while(|t| !matches!(t.token_type, TokenType::VarGlobal | TokenType::Identifier));
    before.filter_map(attribute).any(|name| name.eq_ignore_ascii_case(QUALIFIED_ONLY))
}

fn values(ty: &Type) -> impl Iterator<Item = &String> {
    let values = if let Type::Enumeration { values, .. } = ty { values.as_slice() } else { &[] };
    values.iter().map(|(name, _)| name)
}

fn introduced(object: &Object) -> Vec<&String> {
    if let Content::Type { ty, .. } = &object.content {
        return values(ty).collect();
    }
    let own = sections(&object.content).iter().filter(|s| s.scope != Scope::External);
    own.flat_map(|s| &s.variables).flat_map(|v| values(&v.ty).chain([&v.name])).collect()
}

#[derive(Default)]
struct Names {
    qualified: BTreeMap<String, Vec<(Kind, String)>>,
    reached_bare: BTreeSet<String>,
    enumerations: BTreeSet<String>,
}

fn names(outlines: &[File]) -> Names {
    let mut names = Names::default();
    for (file, text, outline) in outlines {
        for object in &outline.objects {
            match object.kind {
                Kind::Globals | Kind::Type if is_qualified_only(file, text, object) => {
                    for name in introduced(object) {
                        let written = (object.kind, format!("{}.{name}", object.name));
                        names.qualified.entry(name.to_ascii_lowercase()).or_default().push(written);
                    }
                }
                Kind::Globals | Kind::Type | Kind::Configuration => {
                    names.reached_bare.extend(introduced(object).iter().map(|name| name.to_ascii_lowercase()));
                }
                Kind::Function | Kind::Program => drop(names.reached_bare.insert(object.name.to_ascii_lowercase())),
                Kind::FunctionBlock => {}
            }
            if matches!(object.content, Content::Type { ty: Type::Enumeration { .. }, .. }) {
                names.enumerations.insert(object.name.to_ascii_lowercase());
            }
        }
    }
    let Names { qualified, reached_bare, .. } = &mut names;
    qualified.retain(|name, _| !reached_bare.contains(name));
    names
}

#[derive(Default)]
struct References {
    enumerations: BTreeSet<String>,
    found: Vec<Id>,
}

impl Visitor<Infallible> for References {
    type Value = ();

    fn visit_named_variable(&mut self, node: &NamedVariable) -> Result<(), Infallible> {
        self.found.push(node.name.clone());
        Ok(())
    }

    fn visit_late_bound(&mut self, node: &LateBound) -> Result<(), Infallible> {
        self.found.push(node.value.clone());
        Ok(())
    }

    fn visit_structured_variable(&mut self, node: &StructuredVariable) -> Result<(), Infallible> {
        match node.record.as_ref() {
            SymbolicVariableKind::Named(named) if self.enumerations.contains(&named.name.lower_case) => Ok(()),
            _ => node.recurse_visit(self),
        }
    }

    fn visit_path_head(&mut self, node: &PathHead) -> Result<(), Infallible> {
        if let PathHead::Named(name) = node {
            self.found.push(name.clone());
        }
        Ok(())
    }

    fn visit_for(&mut self, node: &For) -> Result<(), Infallible> {
        self.found.push(node.control.clone());
        node.recurse_visit(self)
    }

    fn visit_enumerated_value(&mut self, node: &EnumeratedValue) -> Result<(), Infallible> {
        self.found.extend(node.type_name.is_none().then(|| node.value.clone()));
        Ok(())
    }

    fn visit_enumerated_specification_values(&mut self, _: &EnumeratedSpecificationValues) -> Result<(), Infallible> {
        Ok(())
    }

    fn visit_enumerated_values_initializer(&mut self, node: &EnumeratedValuesInitializer) -> Result<(), Infallible> {
        node.initial_value.iter().try_for_each(|value| self.visit_enumerated_value(value))
    }

    fn visit_late_resolved_initial_value(&mut self, node: &LateResolvedInitialValue) -> Result<(), Infallible> {
        if let LateResolvedInitialValue::Value(name) = node {
            self.found.push(name.clone());
        }
        node.recurse_visit(self)
    }

    fn visit_constant_ref(&mut self, node: &ConstantRef) -> Result<(), Infallible> {
        self.found.extend(node.list.is_none().then(|| node.name.clone()));
        Ok(())
    }

    fn visit_integer_ref(&mut self, node: &IntegerRef) -> Result<(), Infallible> {
        if let IntegerRef::Constant(name) = node {
            self.found.push(name.clone());
        }
        Ok(())
    }
}

pub fn bare(outlines: &[File], parsed: &[Library], written_with_its_list: &BTreeSet<(String, usize)>) -> Vec<Problem> {
    let Names { qualified, enumerations, .. } = names(outlines);
    if qualified.is_empty() {
        return Vec::new();
    }
    let mut references = References { enumerations, found: Vec::new() };
    for library in parsed {
        let Ok(()) = references.walk(library);
    }
    let mut found = Vec::new();
    for name in &references.found {
        let Some(written) = qualified.get(&name.lower_case) else { continue };
        let (file, start) = (name.span.file_id.to_string(), name.span.start);
        let Some((_, _, outline)) = outlines.iter().find(|(own, _, _)| *own == file) else { continue };
        let Some(object) = outline.objects.iter().find(|o| o.span.contains(&start)) else { continue };
        let hides = introduced(object).into_iter().any(|own| own.eq_ignore_ascii_case(&name.lower_case));
        if hides || object.kind == Kind::Configuration || written_with_its_list.contains(&(file, start)) {
            continue;
        }
        let owner = if written[0].0 == Kind::Type { "enumeration" } else { "list" };
        let written: Vec<&str> = written.iter().map(|(_, name)| name.as_str()).collect();
        found.push(Problem::ours(
            &name.span,
            format!("{} is used without the name of its {owner}", name.original),
            &format!(
                "Write {}: the {owner} has the attribute {QUALIFIED_ONLY}, so CODESYS and TwinCAT do not build the bare name.",
                written.join(" or ")
            ),
        ));
    }
    found
}
