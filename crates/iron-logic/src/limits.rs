use crate::outline::attribute;
use crate::{Problem, Site};
use ironplc_dsl::common::{
    ArraySubranges, DataTypeDeclarationKind, FunctionDeclaration, Library, LibraryElementKind, SignedInteger, SignedIntegerRef, Subrange,
    TypeName, VarDecl, VariableType,
};
use ironplc_dsl::core::{FileId, Id, Located, SourceSpan};
use ironplc_dsl::textual::StmtKind;
use ironplc_dsl::visitor::Visitor;
use ironplc_parser::token::{Token, TokenType};
use std::collections::BTreeMap;
use std::convert::Infallible;

pub const NESTING: usize = 256;
pub const BRANCHES: usize = 1000;
pub const PATH_STEPS: usize = 8;
pub const ELEMENTS: u64 = 65_536;
pub const SOURCE_BYTES: usize = 1 << 20;
const TOKENS: usize = 250_000;
const UNCLOSED_COMMENTS: usize = 16;
const NAMES: usize = 5_000;

#[derive(Default)]
struct Group {
    operators: usize,
    steps: usize,
}

const PRAGMAS_WITHOUT_EFFECT: [&str; 6] = ["attribute", "region", "endregion", "text", "info", "warning"];
const ATTRIBUTES_WITHOUT_EFFECT: [&str; 8] =
    ["conditionalshow", "conditionalshow_all_locals", "displaymode", "hide", "hide_all_locals", "obsolete", "qualified_only", "symbol"];
const LEAVE_OUT_THE_UNUSED: &str = "Leave out the blocks and libraries the program does not use.";

pub fn unsimulated(files: &[Vec<Token>]) -> BTreeMap<String, Site> {
    let mut found = BTreeMap::new();
    for token in files.iter().flatten() {
        let Some(name) = attribute(token).map(|name| name.to_ascii_lowercase()) else { continue };
        if !ATTRIBUTES_WITHOUT_EFFECT.contains(&name.as_str()) {
            found.entry(name).or_insert_with(|| Site::of(&token.span));
        }
    }
    found
}

pub fn too_large(sources: &[(&str, &str)]) -> Option<Problem> {
    let mut left = SOURCE_BYTES;
    for (file, text) in sources {
        if text.len() > left {
            let start = (0..=left).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
            let span = SourceSpan { start, end: start, file_id: FileId::from_string(file) };
            return Some(Problem::ours(
                &span,
                format!("the program is larger than {} MB of source here", SOURCE_BYTES >> 20),
                LEAVE_OUT_THE_UNUSED,
            ));
        }
        left -= text.len();
    }
    sources.iter().find_map(|(file, text)| {
        let start = never_closed(text.as_bytes(), UNCLOSED_COMMENTS)?;
        let span = SourceSpan { start, end: start + 2, file_id: FileId::from_string(file) };
        let help = "Close the comment that starts here, and look for others like it.";
        Some(Problem::ours(&span, format!("more than {UNCLOSED_COMMENTS} comments are never closed"), help))
    })
}

fn never_closed(text: &[u8], allowed: usize) -> Option<usize> {
    let (mut at, mut first, mut unclosed) = (0, None, 0);
    while at < text.len() {
        let end = match (text[at], text.get(at + 1)) {
            (b'(', Some(b'*')) => end_of_comment(text, at + 2, b')'),
            (b'/', Some(b'*')) => end_of_comment(text, at + 2, b'/'),
            (b'/', Some(b'/')) => Some(text[at..].iter().position(|b| matches!(b, b'\r' | b'\n')).map_or(text.len(), |length| at + length)),
            (quote @ (b'\'' | b'"'), _) => Some(end_of_string(text, at + 1, quote).unwrap_or(at + 1)),
            _ => Some(at + 1),
        };
        if end.is_none() {
            unclosed += 1;
            first = first.or(Some(at));
        }
        if unclosed > allowed {
            return first;
        }
        at = end.unwrap_or(at + 1);
    }
    None
}

fn end_of_comment(text: &[u8], mut at: usize, closing: u8) -> Option<usize> {
    while at + 1 < text.len() {
        match (text[at], text[at + 1]) {
            (b'*', next) if next == closing => return Some(at + 2),
            (b'*', _) => at += 2,
            _ => at += 1,
        }
    }
    None
}

fn end_of_string(text: &[u8], mut at: usize, quote: u8) -> Option<usize> {
    while at < text.len() {
        match text[at] {
            b'$' if text.get(at + 1) == Some(&b'\n') => return None,
            b'$' => at += 2,
            b if b == quote => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

pub fn too_long(files: &[Vec<Token>]) -> Option<Problem> {
    let counted =
        files.iter().flatten().filter(|t| !matches!(t.token_type, TokenType::Whitespace | TokenType::Newline | TokenType::Comment));
    let first_over = counted.into_iter().nth(TOKENS)?;
    Some(Problem::ours(&first_over.span, format!("the program holds more than {TOKENS} words and signs"), LEAVE_OUT_THE_UNUSED))
}

pub fn unreadable(tokens: &[Token]) -> Option<Problem> {
    too_deep(tokens).or_else(|| conditional(tokens)).or_else(|| nameless_address(tokens))
}

fn nameless_address(tokens: &[Token]) -> Option<Problem> {
    let trivia = [TokenType::Whitespace, TokenType::Newline, TokenType::Comment, TokenType::Pragma];
    let mut before = None;
    for token in tokens.iter().filter(|t| !trivia.contains(&t.token_type)) {
        let address = matches!(token.token_type, TokenType::DirectAddress | TokenType::DirectAddressIncomplete);
        if address && before != Some(&TokenType::At) {
            return Some(Problem::ours(
                &token.span,
                "an address is used without a name".to_string(),
                "Declare a variable at the address (name AT %MW0 : INT;) and use its name.",
            ));
        }
        before = Some(&token.token_type);
    }
    None
}

fn conditional(tokens: &[Token]) -> Option<Problem> {
    let pragmas = tokens.iter().filter(|t| t.token_type == TokenType::Pragma);
    let word = |t: &Token| t.text.trim_start_matches(['{', ' ', '\t']).chars().take_while(char::is_ascii_alphabetic).collect::<String>();
    let mut conditions = pragmas.filter(|t| !PRAGMAS_WITHOUT_EFFECT.contains(&word(t).to_ascii_lowercase().as_str()));
    let said = "this pragma can change what is compiled, and IRON does not evaluate it".to_string();
    conditions.next().map(|t| Problem::ours(&t.span, said, "Keep only the code the condition selects, without the pragma."))
}

fn too_deep(tokens: &[Token]) -> Option<Problem> {
    let mut groups = vec![Group::default()];
    let mut operators = 0;
    let mut branches: Vec<usize> = Vec::new();
    for token in tokens {
        let steps = groups.last().map_or(0, |g| g.steps);
        match token.token_type {
            TokenType::LeftParen => groups.push(Group { operators: 0, steps }),
            TokenType::LeftBracket => groups.push(Group { operators: 0, steps: steps + 1 }),
            TokenType::RightParen | TokenType::RightBracket if groups.len() > 1 => {
                operators -= groups.pop().map_or(0, |g| g.operators);
                if token.token_type == TokenType::RightBracket {
                    groups.last_mut().into_iter().for_each(|g| g.steps += 1);
                }
            }
            TokenType::If | TokenType::Case | TokenType::For | TokenType::While | TokenType::Repeat => branches.push(0),
            TokenType::EndIf | TokenType::EndCase | TokenType::EndFor | TokenType::EndWhile | TokenType::EndRepeat => drop(branches.pop()),
            TokenType::Elsif => branches.last_mut().into_iter().for_each(|n| *n += 1),
            _ => {}
        }
        let outer_steps = groups.iter().rev().nth(1).map_or(0, |g| g.steps);
        if let Some(group) = groups.last_mut() {
            match token.token_type {
                TokenType::Period => group.steps += 1,
                TokenType::Semicolon | TokenType::Comma | TokenType::Then | TokenType::Do | TokenType::Of | TokenType::Else => {
                    operators -= group.operators;
                    *group = Group { operators: 0, steps: outer_steps };
                }
                TokenType::Assignment | TokenType::RightArrow | TokenType::Colon => group.steps = outer_steps,
                _ if is_operator(&token.token_type) => {
                    group.operators += 1;
                    operators += 1;
                    group.steps = outer_steps;
                }
                _ => {}
            }
        }
        let depth = groups.len() + operators + branches.len();
        let steps = groups.last().map_or(0, |g| g.steps);
        let said = if depth > NESTING {
            format!("the code nests more than {NESTING} levels here, counting blocks, parentheses, and the operators of one expression")
        } else if steps > PATH_STEPS {
            format!("a variable is reached through more than {PATH_STEPS} members and subscripts here")
        } else if branches.last().is_some_and(|n| *n > BRANCHES) {
            format!("one IF has more than {BRANCHES} ELSIF branches")
        } else {
            continue;
        };
        return Some(Problem::ours(&token.span, said, "Split it: compute parts into variables, or move them into a function block."));
    }
    None
}

fn is_operator(token: &TokenType) -> bool {
    matches!(
        token,
        TokenType::Plus
            | TokenType::Minus
            | TokenType::Star
            | TokenType::Div
            | TokenType::Mod
            | TokenType::Power
            | TokenType::And
            | TokenType::Or
            | TokenType::Xor
            | TokenType::Not
            | TokenType::Equal
            | TokenType::NotEqual
            | TokenType::Less
            | TokenType::Greater
            | TokenType::LessEqual
            | TokenType::GreaterEqual
    )
}

pub fn refused_declarations(libraries: &[Library]) -> Vec<Problem> {
    let mut unsupported = Unsupported::default();
    for library in libraries {
        let Ok(()) = unsupported.walk(library);
    }
    let elements: Vec<&LibraryElementKind> = libraries.iter().flat_map(|l| &l.elements).collect();
    let mut sizes = Sizes {
        declared: elements.iter().filter_map(|e| Some((declared_name(e)?.lower_case.clone(), *e))).collect(),
        known: BTreeMap::new(),
        sum: 0,
    };
    let crowded = elements.iter().find_map(|element| too_many_names(element));
    let oversized = elements.iter().find_map(|element| {
        let name = declared_name(element)?;
        (sizes.of(&name.lower_case) > ELEMENTS).then(|| {
            Problem::ours(
                &name.span(),
                format!("{} holds more than {ELEMENTS} array elements and variables", name.original),
                "Make its arrays smaller.",
            )
        })
    });
    let lists: Vec<&LibraryElementKind> =
        elements.iter().copied().filter(|e| matches!(e, LibraryElementKind::GlobalVarDeclarations(_))).collect();
    let listed: usize = lists.iter().map(|list| names_in(list)).sum();
    let held: u64 = lists.iter().map(|list| sizes.within(list)).sum();
    let of_the_lists = (listed > NAMES || held > ELEMENTS).then(|| {
        Problem::ours(
            &SourceSpan::default(),
            format!("the global variable lists hold more than {NAMES} variables, or {ELEMENTS} array elements and variables"),
            "Group the variables in structures or function blocks, and make their arrays smaller.",
        )
    });
    unsupported.found.into_iter().chain(crowded).chain(oversized).chain(of_the_lists).collect()
}

fn names_in(element: &LibraryElementKind) -> usize {
    match element {
        LibraryElementKind::ProgramDeclaration(p) => p.variables.len(),
        LibraryElementKind::FunctionBlockDeclaration(f) => f.variables.len(),
        LibraryElementKind::FunctionDeclaration(f) => f.variables.len(),
        LibraryElementKind::GlobalVarDeclarations(variables) => variables.len(),
        LibraryElementKind::DataTypeDeclaration(DataTypeDeclarationKind::Structure(s)) => s.elements.len(),
        LibraryElementKind::ConfigurationDeclaration(c) => {
            c.global_var.len() + c.resource_decl.iter().map(|r| r.global_vars.len()).sum::<usize>()
        }
        _ => 0,
    }
}

fn too_many_names(element: &LibraryElementKind) -> Option<Problem> {
    let names = names_in(element);
    let name = declared_name(element).filter(|_| names > NAMES)?;
    Some(Problem::ours(
        &name.span(),
        format!("{} declares {names} variables; IRON checks at most {NAMES} in one place", name.original),
        "Group them in structures or function blocks.",
    ))
}

#[derive(Default)]
struct Unsupported {
    found: Vec<Problem>,
    in_function: bool,
}

impl Visitor<Infallible> for Unsupported {
    type Value = ();

    fn visit_function_declaration(&mut self, node: &FunctionDeclaration) -> Result<(), Infallible> {
        self.in_function = true;
        node.recurse_visit(self)?;
        self.in_function = false;
        Ok(())
    }

    fn visit_var_decl(&mut self, node: &VarDecl) -> Result<(), Infallible> {
        if node.var_type == VariableType::InOut && !self.in_function {
            self.found.push(Problem::ours(
                &node.span(),
                "VAR_IN_OUT of a function block or a program is not supported".to_string(),
                "Pass the value in through VAR_INPUT and take it back through VAR_OUTPUT.",
            ));
        }
        node.recurse_visit(self)
    }
}

fn declared_name(element: &LibraryElementKind) -> Option<&Id> {
    Some(match element {
        LibraryElementKind::FunctionDeclaration(f) => &f.name,
        LibraryElementKind::FunctionBlockDeclaration(f) => &f.name.id,
        LibraryElementKind::ProgramDeclaration(p) => &p.name,
        LibraryElementKind::ConfigurationDeclaration(c) => &c.name,
        LibraryElementKind::DataTypeDeclaration(declaration) => match declaration {
            DataTypeDeclarationKind::Array(a) => &a.type_name.id,
            DataTypeDeclarationKind::Structure(s) => &s.type_name.id,
            DataTypeDeclarationKind::StructureInitialization(s) => &s.type_name.id,
            DataTypeDeclarationKind::LateBound(l) => &l.data_type_name.id,
            _ => return None,
        },
        _ => return None,
    })
}

struct Sizes<'a> {
    declared: BTreeMap<String, &'a LibraryElementKind>,
    known: BTreeMap<String, u64>,
    sum: u64,
}

impl Sizes<'_> {
    fn within(&mut self, element: &LibraryElementKind) -> u64 {
        let outer = std::mem::take(&mut self.sum);
        let Ok(()) = self.visit_library_element_kind(element);
        std::mem::replace(&mut self.sum, outer)
    }

    fn of(&mut self, name: &str) -> u64 {
        if let Some(known) = self.known.get(name) {
            return *known;
        }
        let Some(element) = self.declared.get(name).copied() else { return 1 };
        self.known.insert(name.to_string(), 1);
        let size = self.within(element);
        self.known.insert(name.to_string(), size);
        size
    }
}

impl Visitor<Infallible> for Sizes<'_> {
    type Value = ();

    fn visit_stmt_kind(&mut self, _: &StmtKind) -> Result<(), Infallible> {
        Ok(())
    }

    fn visit_type_name(&mut self, node: &TypeName) -> Result<(), Infallible> {
        let size = self.of(&node.id.lower_case);
        self.sum = self.sum.saturating_add(size);
        Ok(())
    }

    fn visit_array_subranges(&mut self, node: &ArraySubranges) -> Result<(), Infallible> {
        let count = node.ranges.iter().map(length).fold(1, u64::saturating_mul);
        let outer = std::mem::take(&mut self.sum);
        node.recurse_visit(self)?;
        self.sum = outer.saturating_add(count.saturating_mul(self.sum.max(1)));
        Ok(())
    }
}

fn length(range: &Subrange) -> u64 {
    match (bound(&range.start), bound(&range.end)) {
        (Some(start), Some(end)) => u64::try_from(end.saturating_sub(start).saturating_add(1)).unwrap_or(1),
        _ => 1,
    }
}

fn bound(bound: &SignedIntegerRef) -> Option<i128> {
    let SignedInteger { value, is_neg } = bound.as_signed_integer()?;
    let value = i128::try_from(value.value).unwrap_or(i128::MAX);
    Some(if *is_neg { -value } else { value })
}

impl Problem {
    pub(crate) fn ours(span: &SourceSpan, message: String, help: &str) -> Problem {
        Problem { code: None, file: span.file_id.to_string(), start: span.start, end: span.end, message, help: help.to_string() }
    }
}
