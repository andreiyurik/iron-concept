use crate::outline::{attribute, Kind, Outline};
use crate::{options, Problem, Site};
use ironplc_container::{opcode, Container};
use ironplc_dsl::common::{
    ArraySubranges, DataTypeDeclarationKind, FunctionDeclaration, Library, LibraryElementKind, SignedInteger, SignedIntegerRef, Subrange,
    TypeName, VarDecl, VariableType,
};
use ironplc_dsl::core::{FileId, Id, Located, SourceSpan};
use ironplc_dsl::diagnostic::Diagnostic;
use ironplc_dsl::textual::StmtKind;
use ironplc_dsl::visitor::Visitor;
use ironplc_parser::token::{Token, TokenType};
use ironplc_parser::tokenize_program;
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
const READ_AGAIN: u64 = 10_000;
const MEMBERS: u64 = 250_000;
const MEMORY_BASE: usize = 128 << 20;
const MEMORY_PER_BYTE_READ: usize = 200;
const MEMORY_PER_WORD: usize = 2 << 10;
const MEMORY_PER_MEMBER: usize = 2 << 10;
const JUMPS: [opcode::Opcode; 4] = [opcode::JMP, opcode::JMP_IF_NOT, opcode::CMP_BR_I32, opcode::CMP_BR_I64];
const VERIFIER_SAYS: &str = "not stack-balanced";
const JUMP_LEFT_THE_BLOCK: &str = "(verifier rule R0400)";
const STATEMENT_NUMBER_WRAPPED: &str = "line map entry at bytecode offset";
const WORDS_OF_A_LONG_BLOCK: usize = 1_000;
const PROGRAM_BODY: &str = ": function 1 offset ";
const NUMBERS: [TokenType; 6] = [
    TokenType::Digits,
    TokenType::HexDigits,
    TokenType::OctDigits,
    TokenType::BinDigits,
    TokenType::SingleByteString,
    TokenType::DoubleByteString,
];
const TRIVIA: [TokenType; 4] = [TokenType::Whitespace, TokenType::Newline, TokenType::Comment, TokenType::Pragma];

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

pub fn memory_to_read(sources: &[(&str, &str)]) -> bool {
    memory_is_free(sources.iter().map(|(_, text)| text.len()).sum::<usize>() * MEMORY_PER_BYTE_READ)
}

pub fn memory_to_compile(tokens: &[Vec<Token>]) -> bool {
    memory_is_free(tokens.iter().map(Vec::len).sum::<usize>() * MEMORY_PER_WORD)
}

pub fn memory_to_expand(members: u64) -> bool {
    memory_is_free(usize::try_from(members).unwrap_or(usize::MAX).saturating_mul(MEMORY_PER_MEMBER))
}

fn memory_is_free(bytes: usize) -> bool {
    Vec::<u8>::new().try_reserve_exact(MEMORY_BASE.saturating_add(bytes)).is_ok()
}

pub fn broken_by_its_length(diagnostics: &[Diagnostic], outlines: &[Outlined]) -> Option<Problem> {
    let said = diagnostics
        .iter()
        .map(|d| d.primary.message.as_str())
        .find(|said| said.contains(VERIFIER_SAYS) || said.contains(STATEMENT_NUMBER_WRAPPED))?;
    let certain = said.contains(JUMP_LEFT_THE_BLOCK) || said.contains(STATEMENT_NUMBER_WRAPPED);
    let of_the_program = said.contains(PROGRAM_BODY).then_some(Kind::Program);
    let (_, words) = largest(outlines, of_the_program, |t| !TRIVIA.contains(&t.token_type))?;
    (certain || words >= WORDS_OF_A_LONG_BLOCK).then(|| too_much_code(outlines, of_the_program))
}

pub fn jumps_may_be_wrong(container: &Container) -> bool {
    let code = &container.code;
    let long = code.functions.iter().filter(|f| f.code_length > u32::from(u16::MAX));
    long.filter_map(|f| code.get_function_bytecode(f.function_id)).any(has_a_jump)
}

fn has_a_jump(bytecode: &[u8]) -> bool {
    let mut at = 0;
    while let Some(op) = bytecode.get(at) {
        if JUMPS.contains(op) {
            return true;
        }
        at += opcode::instruction_size(*op);
    }
    false
}

pub fn constants_may_be_wrong(container: &Container) -> bool {
    container.constant_pool.len() > usize::from(u16::MAX) + 1
}

pub type Outlined<'a> = (&'a str, &'a str, &'a Outline);

fn largest(outlines: &[Outlined], kind: Option<Kind>, counts: fn(&Token) -> bool) -> Option<((SourceSpan, String), usize)> {
    let options = options();
    let blocks = outlines.iter().flat_map(|(file, text, outline)| outline.objects.iter().map(move |object| (*file, *text, object)));
    let with_code = blocks.filter(|(_, _, object)| match kind {
        Some(kind) => object.kind == kind,
        None => matches!(object.kind, Kind::Program | Kind::FunctionBlock | Kind::Function),
    });
    let counted = with_code.map(|(file, text, object)| {
        let file_id = FileId::from_string(file);
        let tokens = tokenize_program(&text[object.span.clone()], &file_id, &options, 0, 0).0;
        let span = SourceSpan { start: object.span.start, end: object.declaration.end, file_id };
        ((span, object.name.clone()), tokens.iter().filter(|t| counts(t)).count())
    });
    counted.max_by_key(|(_, count)| *count)
}

pub fn too_many_constants(outlines: &[Outlined]) -> Problem {
    let most = largest(outlines, None, |t| NUMBERS.contains(&t.token_type)).map(|(place, _)| place);
    let named = most.as_ref().map(|(_, name)| format!("; the most are in {name}")).unwrap_or_default();
    Problem::ours(
        &most.map(|(span, _)| span).unwrap_or_default(),
        format!("the program uses more than 65536 different constants{named}"),
        LEAVE_OUT_THE_UNUSED,
    )
}

pub fn too_much_code(outlines: &[Outlined], kind: Option<Kind>) -> Problem {
    let longest = largest(outlines, kind, |t| !TRIVIA.contains(&t.token_type)).map(|(place, _)| place);
    let named = longest.as_ref().map(|(_, name)| format!("; the longest is {name}")).unwrap_or_default();
    Problem::ours(
        &longest.map(|(span, _)| span).unwrap_or_default(),
        format!("a program or function block holds too much code to simulate{named}"),
        "Move parts of it into function blocks: one IF, CASE, or loop may compile to 32 KB, about 3000 short assignments, and one block to 64 KB.",
    )
}

pub fn unreadable(tokens: &[Token]) -> Option<Problem> {
    too_deep(tokens).or_else(|| read_again_and_again(tokens)).or_else(|| conditional(tokens)).or_else(|| nameless_address(tokens))
}

fn nameless_address(tokens: &[Token]) -> Option<Problem> {
    let mut before = None;
    for token in tokens.iter().filter(|t| !TRIVIA.contains(&t.token_type)) {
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
            ref opening if opens_a_block(opening) => branches.push(0),
            ref closing if closes_a_block(closing) => drop(branches.pop()),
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
        let said = if operators > NESTING / 2 && depth > NESTING {
            format!("an expression has too many operators here: at most {NESTING}, less the blocks and parentheses around it")
        } else if depth > NESTING {
            format!("the code nests more than {NESTING} levels here, counting blocks, parentheses, and the operators of one expression")
        } else if steps > PATH_STEPS {
            format!("a variable is reached through more than {PATH_STEPS} members and subscripts here")
        } else if token.token_type == TokenType::Elsif && branches.iter().sum::<usize>() > BRANCHES {
            format!("an IF has more than {BRANCHES} ELSIF branches here, counting those of the blocks around it")
        } else {
            continue;
        };
        return Some(Problem::ours(&token.span, said, "Split it: compute parts into variables, or move them into a function block."));
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Block,
    Parenthesis,
    Subscript,
    ArrayInitializer,
}

struct Level {
    opened: Opened,
    readings: u64,
    tokens: u64,
}

struct Rereading {
    open: Vec<Level>,
    tokens: u64,
}

impl Rereading {
    fn read(&mut self, tokens: u64) {
        if let Some(level) = self.open.last_mut() {
            level.tokens = level.tokens.saturating_add(tokens);
            self.tokens = self.tokens.saturating_add(tokens.saturating_mul(level.readings - 1));
        }
    }

    fn open(&mut self, opened: Opened, read_twice: bool) {
        let outside = self.open.last().map_or(1, |level| level.readings);
        let readings = if read_twice { outside.saturating_mul(2) } else { outside };
        self.open.push(Level { opened, readings, tokens: 0 });
    }

    fn close(&mut self) {
        let Some(level) = self.open.pop() else { return };
        self.tokens = self.tokens.saturating_sub(level.tokens.saturating_mul(level.readings - 1));
        self.read(if level.opened == Opened::Subscript { level.tokens.saturating_mul(2) } else { level.tokens });
    }

    fn end_the_statement(&mut self) {
        while self.open.last().is_some_and(|level| level.opened != Opened::Block) {
            self.close();
        }
    }
}

fn read_again_and_again(tokens: &[Token]) -> Option<Problem> {
    let mut rereading = Rereading { open: Vec::new(), tokens: 0 };
    let (mut touching, mut before) = (None, None);
    for token in tokens {
        match &token.token_type {
            TokenType::LeftParen => {
                let a_structure = rereading.open.last().is_some_and(|level| level.opened == Opened::ArrayInitializer);
                rereading.open(Opened::Parenthesis, !a_structure);
            }
            TokenType::LeftBracket => {
                let after = [TokenType::Assignment, TokenType::Comma, TokenType::LeftParen, TokenType::LeftBracket];
                let a_value = before.is_some_and(|before| after.contains(before));
                rereading.open(if a_value { Opened::ArrayInitializer } else { Opened::Subscript }, !a_value);
            }
            TokenType::RightParen | TokenType::RightBracket if rereading.open.last().is_some_and(|l| l.opened != Opened::Block) => {
                rereading.close();
            }
            TokenType::Semicolon => rereading.end_the_statement(),
            opening if opens_a_block(opening) => {
                rereading.end_the_statement();
                rereading.open(Opened::Block, touching == Some(&TokenType::Semicolon));
            }
            closing if closes_a_block(closing) => {
                rereading.end_the_statement();
                rereading.close();
            }
            _ => {}
        }
        rereading.read(1);
        if rereading.tokens > READ_AGAIN {
            return Some(Problem::ours(
                &token.span,
                "too much is nested in parentheses, brackets, or blocks here to check".to_string(),
                "Look for a parenthesis or bracket that is never closed. If there is none, compute the inner parts into variables first, and begin each IF, CASE, and loop on its own line.",
            ));
        }
        touching = Some(&token.token_type);
        if !TRIVIA.contains(&token.token_type) {
            before = touching;
        }
    }
    None
}

fn opens_a_block(token: &TokenType) -> bool {
    matches!(token, TokenType::If | TokenType::Case | TokenType::For | TokenType::While | TokenType::Repeat)
}

fn closes_a_block(token: &TokenType) -> bool {
    matches!(token, TokenType::EndIf | TokenType::EndCase | TokenType::EndFor | TokenType::EndWhile | TokenType::EndRepeat)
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

pub struct Declared {
    pub refused: Vec<Problem>,
    pub members: u64,
}

pub fn declared(libraries: &[Library]) -> Declared {
    let mut unsupported = Unsupported::default();
    for library in libraries {
        let Ok(()) = unsupported.walk(library);
    }
    let elements: Vec<&LibraryElementKind> = libraries.iter().flat_map(|l| &l.elements).collect();
    let mut sizes = Sizes::new(&elements, Arrays::Whole);
    let mut members = Sizes::new(&elements, Arrays::OneElement);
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
    let mut expanded = 0_u64;
    let first_over = elements.iter().find(|element| {
        expanded = expanded.saturating_add(members.of_element(element));
        expanded > MEMBERS
    });
    let too_many_copies = first_over.map(|element| {
        Problem::ours(
            &declared_name(element).map(Located::span).unwrap_or_default(),
            format!("the types up to here hold more than {MEMBERS} variables, counting those of the types inside them each time"),
            "Nest fewer structures and function blocks in one another, and leave out the types the program does not use.",
        )
    });
    let refused = unsupported.found.into_iter().chain(crowded).chain(oversized).chain(of_the_lists).chain(too_many_copies).collect();
    Declared { refused, members: expanded }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrays {
    Whole,
    OneElement,
}

struct Sizes<'a> {
    arrays: Arrays,
    declared: BTreeMap<String, &'a LibraryElementKind>,
    known: BTreeMap<String, u64>,
    sum: u64,
}

impl<'a> Sizes<'a> {
    fn new(elements: &[&'a LibraryElementKind], arrays: Arrays) -> Sizes<'a> {
        let declared = elements.iter().filter_map(|e| Some((declared_name(e)?.lower_case.clone(), *e))).collect();
        Sizes { arrays, declared, known: BTreeMap::new(), sum: 0 }
    }

    fn within(&mut self, element: &LibraryElementKind) -> u64 {
        let outer = std::mem::take(&mut self.sum);
        let Ok(()) = self.visit_library_element_kind(element);
        std::mem::replace(&mut self.sum, outer)
    }

    fn of_element(&mut self, element: &LibraryElementKind) -> u64 {
        match declared_name(element) {
            Some(name) => self.of(&name.lower_case),
            None => self.within(element),
        }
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
        let whole = || node.ranges.iter().map(length).fold(1, u64::saturating_mul);
        let count = if self.arrays == Arrays::Whole { whole() } else { 1 };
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

#[cfg(test)]
mod tests {
    use super::{constants_may_be_wrong, jumps_may_be_wrong, memory_is_free};
    use ironplc_container::{opcode, ConstEntry, ContainerBuilder, FunctionId};

    #[test]
    fn req_plc_027_memory_that_cannot_be_had_is_known_before_the_compiler_starts() {
        assert!(memory_is_free(0));
        assert!(!memory_is_free(usize::MAX >> 2));
    }

    #[test]
    fn req_plc_028_constants_and_jumps_that_16_bits_cannot_count_are_noticed() {
        let with = |last: opcode::Opcode, length: usize| {
            let mut code = vec![opcode::RET_VOID; length];
            code.extend([last, 0, 0]);
            ContainerBuilder::new().add_function(FunctionId::INIT, &code, 0, 0, 0).build()
        };
        assert!(jumps_may_be_wrong(&with(opcode::JMP, 65_536)));
        assert!(!jumps_may_be_wrong(&with(opcode::RET_VOID, 65_536)));
        assert!(!jumps_may_be_wrong(&with(opcode::JMP, 60_000)));
        let mut container = with(opcode::RET_VOID, 1);
        (0..65_536).for_each(|n| container.constant_pool.push(ConstEntry::i32(n)));
        assert!(!constants_may_be_wrong(&container));
        container.constant_pool.push(ConstEntry::i32(-1));
        assert!(constants_may_be_wrong(&container));
    }
}
