use crate::{limits, options, Problem};
use ironplc_dsl::core::FileId;
use ironplc_parser::token::{Token, TokenType};
use ironplc_parser::tokenize_program;
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Type,
    Function,
    FunctionBlock,
    Program,
    Globals,
    Configuration,
}

impl Kind {
    #[must_use]
    pub fn keyword(self) -> &'static str {
        match self {
            Kind::Type => "TYPE",
            Kind::Function => "FUNCTION",
            Kind::FunctionBlock => "FUNCTION_BLOCK",
            Kind::Program => "PROGRAM",
            Kind::Globals => "VAR_GLOBAL",
            Kind::Configuration => "CONFIGURATION",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub name: String,
    pub span: Range<usize>,
    pub shares_its_type_block: bool,
    pub declaration: Range<usize>,
    pub body: Range<usize>,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Type { ty: Type, initial: Option<Initial> },
    Unit { returns: Option<Type>, sections: Vec<Section> },
    Configuration(Configuration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Input,
    Output,
    InOut,
    Local,
    Temp,
    External,
    Global,
}

impl Scope {
    pub const ALL: [Scope; 7] = [Scope::Input, Scope::Output, Scope::InOut, Scope::Local, Scope::Temp, Scope::External, Scope::Global];

    #[must_use]
    pub fn keyword(self) -> &'static str {
        match self {
            Scope::Input => "VAR_INPUT",
            Scope::Output => "VAR_OUTPUT",
            Scope::InOut => "VAR_IN_OUT",
            Scope::Local => "VAR",
            Scope::Temp => "VAR_TEMP",
            Scope::External => "VAR_EXTERNAL",
            Scope::Global => "VAR_GLOBAL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Storage {
    Constant,
    NonRetain,
    Retain,
    Persistent,
}

impl Storage {
    #[must_use]
    pub fn keyword(self) -> &'static str {
        match self {
            Storage::Constant => "CONSTANT",
            Storage::Retain => "RETAIN",
            Storage::NonRetain => "NON_RETAIN",
            Storage::Persistent => "PERSISTENT RETAIN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub scope: Scope,
    pub storage: Option<Storage>,
    pub variables: Vec<Variable>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub address: Option<String>,
    pub ty: Type,
    pub initial: Option<Initial>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Elementary(String),
    Text { wide: bool, length: Option<String> },
    Named(String),
    Array { dimensions: Vec<(String, String)>, of: Box<Type> },
    Subrange { of: Box<Type>, lower: String, upper: String },
    Enumeration { values: Vec<(String, Option<String>)>, base: Option<String> },
    Structure(Vec<Variable>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Initial {
    Simple(String),
    Array(Vec<(Option<String>, Initial)>),
    Structure(Vec<(String, Initial)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuration {
    pub globals: Vec<Section>,
    pub resource: String,
    pub processor: String,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub interval_us: u64,
    pub priority: String,
    pub programs: Vec<Instance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub program: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    pub objects: Vec<Object>,
    pub comments_outside: Vec<Range<usize>>,
}

const ATTRIBUTE: &str = "attribute";
const CUT_BY_THE_COMPILER: &str = "(*@KEY@:";

const ELEMENTARY: [&str; 23] = [
    "BOOL", "BYTE", "WORD", "DWORD", "LWORD", "SINT", "INT", "DINT", "LINT", "USINT", "UINT", "UDINT", "ULINT", "REAL", "LREAL", "TIME",
    "DATE", "TOD", "DT", "LTIME", "LDATE", "LTOD", "LDT",
];

#[must_use]
pub fn elementary(name: &str) -> Option<Type> {
    let name = match name.to_ascii_uppercase().as_str() {
        "TIME_OF_DAY" => "TOD".to_string(),
        "DATE_AND_TIME" => "DT".to_string(),
        other => other.to_string(),
    };
    ELEMENTARY.contains(&name.as_str()).then_some(Type::Elementary(name))
}

#[must_use]
pub fn is_name(text: &str) -> bool {
    let tokens = tokenize_program(text, &FileId::default(), &options(), 0, 0);
    tokens.1.is_empty() && matches!(tokens.0.as_slice(), [one] if one.token_type == TokenType::Identifier)
}

#[must_use]
pub fn microseconds(duration: &str) -> Option<u64> {
    let upper = duration.trim().to_ascii_uppercase().replace('_', "");
    let mut rest = ["TIME#", "T#", "P"].iter().find_map(|prefix| upper.strip_prefix(prefix))?;
    let mut total = 0.0;
    let mut parts = 0;
    while !rest.is_empty() {
        rest = rest.strip_prefix('T').unwrap_or(rest);
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let amount: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let letters = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let letters = if rest[..letters].ends_with('T') { letters - 1 } else { letters };
        let unit = match &rest[..letters] {
            "D" => 86_400e6,
            "H" => 3_600e6,
            "M" => 60e6,
            "S" => 1e6,
            "MS" => 1e3,
            "US" => 1.0,
            _ => return None,
        };
        total += amount * unit;
        parts += 1;
        rest = &rest[letters..];
    }
    (parts > 0 && total < 1e15 && (total - total.round()).abs() < 1e-3).then_some(total.round() as u64)
}

pub fn same_code(one: &str, other: &str) -> bool {
    significant(one) == significant(other)
}

fn significant(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let tokens = tokenize_program(&text, &FileId::default(), &options(), 0, 0).0;
    let of_a_type_block = [TokenType::Type, TokenType::EndType];
    let kept = tokens.iter().filter(|t| !is_blank(t) && !of_a_type_block.contains(&t.token_type));
    kept.map(|t| t.text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n")).collect()
}

#[must_use]
pub fn identifiers(text: &str) -> BTreeSet<String> {
    let tokens = tokenize_program(text, &FileId::default(), &options(), 0, 0).0;
    tokens.iter().filter(|t| t.token_type == TokenType::Identifier).map(|t| t.text.to_ascii_lowercase()).collect()
}

#[must_use]
pub fn without_its_type_block(text: &str) -> String {
    let tokens = tokenize_program(text, &FileId::default(), &options(), 0, 0).0;
    let mut out = text.to_string();
    for token in tokens.iter().rev().filter(|t| matches!(t.token_type, TokenType::Type | TokenType::EndType)) {
        out.replace_range(range(token), "");
    }
    out.trim().to_string()
}

fn is_remark(token: &Token) -> bool {
    matches!(token.token_type, TokenType::Comment | TokenType::Pragma)
}

fn is_blank(token: &Token) -> bool {
    matches!(token.token_type, TokenType::Whitespace | TokenType::Newline)
}

pub(crate) fn attribute(token: &Token) -> Option<&str> {
    let inner = token.text.strip_prefix('{').filter(|_| token.token_type == TokenType::Pragma)?.trim_start();
    let (_, rest) = inner.split_at_checked(ATTRIBUTE.len()).filter(|(word, _)| word.eq_ignore_ascii_case(ATTRIBUTE))?;
    let rest = rest.trim_start();
    match rest.strip_prefix('\'') {
        Some(quoted) => quoted.split('\'').next(),
        None => rest.split(|c: char| c.is_whitespace() || "}:".contains(c)).next(),
    }
}

#[must_use]
pub fn attributes(text: &str) -> BTreeSet<String> {
    let tokens = tokenize_program(text, &FileId::default(), &options(), 0, 0).0;
    tokens.iter().filter_map(attribute).map(str::to_ascii_lowercase).collect()
}

#[must_use]
pub fn words_of_a_comment(text: &str) -> String {
    text.trim_matches(|c: char| c.is_whitespace() || "()*/".contains(c)).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[must_use]
pub fn comments(text: &str) -> BTreeSet<String> {
    let tokens = tokenize_program(text, &FileId::default(), &options(), 0, 0).0;
    let mut found = BTreeSet::new();
    let mut together: Vec<String> = Vec::new();
    for token in tokens.iter().filter(|t| !is_blank(t)) {
        if token.token_type == TokenType::Comment {
            let words = words_of_a_comment(&token.text);
            found.insert(words.clone());
            together.push(words);
        } else {
            found.insert(std::mem::take(&mut together).join(" "));
        }
    }
    found.insert(together.join(" "));
    found
}

#[must_use]
pub fn has_comments(text: &str) -> bool {
    tokenize_program(text, &FileId::default(), &options(), 0, 0).0.iter().any(is_remark)
}

pub fn outline(file: &str, text: &str) -> Result<Outline, Problem> {
    if let Some(problem) = limits::too_large(&[(file, text)]) {
        return Err(problem);
    }
    if let Some(start) = text.find(CUT_BY_THE_COMPILER) {
        return Err(Problem {
            code: None,
            file: file.to_string(),
            start,
            end: start + CUT_BY_THE_COMPILER.len(),
            message: format!("the compiler drops everything after a {CUT_BY_THE_COMPILER} mark, so this file cannot be exchanged whole"),
            help: "Remove the mark and its END_ mark; the text between them may stay as an ordinary comment.".to_string(),
        });
    }
    let (tokens, problems) = tokenize_program(text, &FileId::from_string(file), &options(), 0, 0);
    if let Some(problem) = problems.first() {
        return Err(Problem::of_the_compiler(problem));
    }
    if let Some(problem) = limits::unreadable(&tokens) {
        return Err(problem);
    }
    let comments: Vec<Range<usize>> = tokens.iter().filter(|t| is_remark(t)).map(range).collect();
    let tokens = tokens.into_iter().filter(|t| !is_blank(t) && !is_remark(t)).collect();
    let mut reader = Reader { file, text, tokens, at: 0, comments };
    let mut objects: Vec<Object> = Vec::new();
    while reader.at < reader.tokens.len() {
        let after = objects.last().map_or(0, |o| o.span.end);
        reader.object(after, &mut objects)?;
    }
    let inside = |c: &Range<usize>| {
        let before = objects.partition_point(|o| o.span.start <= c.start);
        before.checked_sub(1).is_some_and(|last| c.end <= objects[last].span.end)
    };
    let comments_outside = reader.comments.iter().filter(|c| !inside(c)).cloned().collect();
    Ok(Outline { objects, comments_outside })
}

#[must_use]
pub fn list_name(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn range(token: &Token) -> Range<usize> {
    token.span.start..token.span.end
}

struct Reader<'a> {
    file: &'a str,
    text: &'a str,
    tokens: Vec<Token>,
    at: usize,
    comments: Vec<Range<usize>>,
}

type Read<T> = Result<T, Problem>;

impl Reader<'_> {
    fn next_is(&self, kind: &TokenType) -> bool {
        self.tokens.get(self.at).is_some_and(|t| t.token_type == *kind)
    }

    fn start(&self) -> usize {
        self.tokens.get(self.at).map_or(self.text.len(), |t| t.span.start)
    }

    fn end(&self) -> usize {
        self.at.checked_sub(1).and_then(|at| self.tokens.get(at)).map_or(0, |t| t.span.end)
    }

    fn slice(&self, from: usize) -> String {
        self.text.get(from..self.end()).unwrap_or_default().to_string()
    }

    fn refuse<T>(&self, what: &str) -> Read<T> {
        let (start, end) = self.tokens.get(self.at).map_or((self.text.len(), self.text.len()), |t| (t.span.start, t.span.end));
        let found = self.text.get(start..end).filter(|found| !found.is_empty()).unwrap_or("the end of the file");
        Err(Problem {
            code: None,
            file: self.file.to_string(),
            start,
            end,
            message: format!("{what} is expected here, not {found}"),
            help: "IRON exchanges FUNCTION, FUNCTION_BLOCK, PROGRAM, TYPE, VAR_GLOBAL, and CONFIGURATION in plain Structured Text."
                .to_string(),
        })
    }

    fn take(&mut self, kind: &TokenType) -> bool {
        let found = self.next_is(kind);
        self.at += usize::from(found);
        found
    }

    fn need(&mut self, kind: &TokenType, what: &str) -> Read<()> {
        if self.take(kind) {
            Ok(())
        } else {
            self.refuse(what)
        }
    }

    fn name(&mut self) -> Read<String> {
        let from = self.start();
        self.need(&TokenType::Identifier, "a name")?;
        Ok(self.slice(from))
    }

    fn until(&mut self, ends: &[TokenType], what: &str) -> Read<String> {
        let from = self.start();
        let mut depth = 0_usize;
        while let Some(token) = self.tokens.get(self.at) {
            if depth == 0 && ends.contains(&token.token_type) {
                break;
            }
            match token.token_type {
                TokenType::LeftParen | TokenType::LeftBracket => depth += 1,
                TokenType::RightParen | TokenType::RightBracket => depth = depth.saturating_sub(1),
                TokenType::Semicolon => return self.refuse(what),
                _ => {}
            }
            self.at += 1;
        }
        if self.start() == from {
            return self.refuse(what);
        }
        Ok(self.slice(from))
    }

    fn leading(&self, after: usize, start: usize) -> usize {
        let first = self.comments.partition_point(|c| c.start < after);
        self.comments.get(first).filter(|c| c.end <= start).map_or(start, |c| c.start)
    }

    fn end_with_its_comments(&self) -> usize {
        let mut end = self.end();
        let first = self.comments.partition_point(|c| c.start < end);
        for comment in self.comments[first..].iter().take_while(|c| c.end <= self.start()) {
            if self.text[end..comment.start].contains('\n') {
                break;
            }
            end = comment.end;
        }
        end
    }

    fn object(&mut self, after: usize, objects: &mut Vec<Object>) -> Read<()> {
        let start = self.leading(after, self.start());
        let kind = match self.tokens[self.at].token_type {
            TokenType::Type => return self.types(start, objects),
            TokenType::VarGlobal => return self.global_list(start, objects),
            TokenType::Configuration => Kind::Configuration,
            TokenType::Function => Kind::Function,
            TokenType::FunctionBlock => Kind::FunctionBlock,
            TokenType::Program => Kind::Program,
            _ => return self.refuse("FUNCTION, FUNCTION_BLOCK, PROGRAM, TYPE, VAR_GLOBAL, or CONFIGURATION"),
        };
        self.at += 1;
        let name = self.name()?;
        if kind == Kind::Configuration {
            let content = Content::Configuration(self.configuration()?);
            let span = start..self.end();
            let object =
                Object { kind, name, shares_its_type_block: false, declaration: span.clone(), body: span.end..span.end, span, content };
            objects.push(object);
            return Ok(());
        }
        let returns = if self.take(&TokenType::Colon) { Some(self.ty()?) } else { None };
        let mut sections = Vec::new();
        while let Some(section) = self.section()? {
            sections.push(section);
        }
        let declared = self.end();
        let rest = &self.text[declared..];
        let line_end = rest.find('\n').filter(|at| rest[..*at].trim().is_empty()).map_or(declared, |at| declared + at + 1);
        let end = match kind {
            Kind::Function => TokenType::EndFunction,
            Kind::FunctionBlock => TokenType::EndFunctionBlock,
            _ => TokenType::EndProgram,
        };
        while !self.next_is(&end) {
            match self.tokens.get(self.at).map(|t| &t.token_type) {
                Some(TokenType::InitialStep | TokenType::Step | TokenType::Transition | TokenType::Action) => {
                    return self.refuse("a statement of Structured Text (a sequential function chart has no textual form in CODESYS)")
                }
                Some(t) if is_unit_keyword(t) => return self.refuse(&format!("END_{}", kind.keyword())),
                Some(_) => self.at += 1,
                None => return self.refuse(&format!("END_{}", kind.keyword())),
            }
        }
        let body = line_end..self.start();
        self.at += 1;
        let content = Content::Unit { returns, sections };
        objects.push(Object {
            kind,
            name,
            span: start..self.end(),
            shares_its_type_block: false,
            declaration: start..line_end,
            body,
            content,
        });
        Ok(())
    }

    fn global_list(&mut self, start: usize, objects: &mut Vec<Object>) -> Read<()> {
        let name = list_name(self.file).to_string();
        if objects.iter().any(|o| o.kind == Kind::Globals) {
            return self.refuse("the only VAR_GLOBAL list of this file, which gives the list its name, with nothing between its blocks,");
        }
        let mut sections = Vec::new();
        self.globals(&mut sections)?;
        let span = start..self.end();
        objects.push(Object {
            kind: Kind::Globals,
            name,
            shares_its_type_block: false,
            declaration: span.clone(),
            body: span.end..span.end,
            span,
            content: Content::Unit { returns: None, sections },
        });
        Ok(())
    }

    fn types(&mut self, start: usize, objects: &mut Vec<Object>) -> Read<()> {
        self.at += 1;
        let mut found: Vec<Object> = Vec::new();
        while !self.next_is(&TokenType::EndType) {
            let from = self.leading(found.last().map_or(self.end(), |o| o.span.end), self.start());
            let name = self.name()?;
            self.need(&TokenType::Colon, "a colon")?;
            let ty = self.ty()?;
            let initial = self.initial(&[TokenType::Semicolon])?;
            if !self.next_is(&TokenType::EndType) {
                self.need(&TokenType::Semicolon, "a semicolon")?;
            }
            let span = from..self.end_with_its_comments();
            let content = Content::Type { ty, initial };
            found.push(Object {
                kind: Kind::Type,
                name,
                shares_its_type_block: true,
                declaration: span.clone(),
                body: span.end..span.end,
                span,
                content,
            });
        }
        self.at += 1;
        if let [only] = found.as_mut_slice() {
            only.shares_its_type_block = false;
            only.span = start..self.end();
            only.declaration = only.span.clone();
            only.body = only.span.end..only.span.end;
        }
        objects.append(&mut found);
        Ok(())
    }

    fn section(&mut self) -> Read<Option<Section>> {
        let scope = match self.tokens.get(self.at).map(|t| &t.token_type) {
            Some(TokenType::VarInput) => Scope::Input,
            Some(TokenType::VarOutput) => Scope::Output,
            Some(TokenType::VarInOut) => Scope::InOut,
            Some(TokenType::Var) => Scope::Local,
            Some(TokenType::VarTemp) => Scope::Temp,
            Some(TokenType::VarExternal) => Scope::External,
            Some(TokenType::VarGlobal) => Scope::Global,
            _ => return Ok(None),
        };
        self.at += 1;
        let persistent = [TokenType::Persistent, TokenType::Retain];
        if (self.next_is(&persistent[0]) || self.next_is(&persistent[1]))
            && self.tokens.get(self.at..self.at + 2).is_some_and(|two| two.iter().any(|t| t.token_type == TokenType::Persistent))
        {
            while persistent.iter().any(|kind| self.next_is(kind)) {
                self.at += 1;
            }
            return Ok(Some(Section { scope, storage: Some(Storage::Persistent), variables: self.variables(&TokenType::EndVar)? }));
        }
        let storage =
            [(TokenType::Constant, Storage::Constant), (TokenType::Retain, Storage::Retain), (TokenType::NonRetain, Storage::NonRetain)];
        let storage = storage.into_iter().find(|(token, _)| self.next_is(token)).map(|(_, storage)| storage);
        self.at += usize::from(storage.is_some());
        let variables = self.variables(&TokenType::EndVar)?;
        Ok(Some(Section { scope, storage, variables }))
    }

    fn variables(&mut self, end: &TokenType) -> Read<Vec<Variable>> {
        let mut variables = Vec::new();
        while !self.take(end) {
            let mut names = vec![self.name()?];
            while self.take(&TokenType::Comma) {
                names.push(self.name()?);
            }
            let address = if self.take(&TokenType::At) { Some(self.address()?) } else { None };
            self.need(&TokenType::Colon, "a colon")?;
            let ty = self.ty()?;
            let initial = self.initial(&[TokenType::Semicolon])?;
            self.need(&TokenType::Semicolon, "a semicolon")?;
            variables.extend(names.into_iter().map(|name| Variable {
                name,
                address: address.clone(),
                ty: ty.clone(),
                initial: initial.clone(),
            }));
        }
        Ok(variables)
    }

    fn address(&mut self) -> Read<String> {
        let from = self.start();
        if !self.take(&TokenType::DirectAddress) {
            self.need(&TokenType::DirectAddressIncomplete, "an address such as %MW0")?;
        }
        Ok(self.slice(from))
    }

    fn ty(&mut self) -> Read<Type> {
        let from = self.start();
        if self.take(&TokenType::Struct) {
            return Ok(Type::Structure(self.variables(&TokenType::EndStruct)?));
        }
        if self.take(&TokenType::Array) {
            self.need(&TokenType::LeftBracket, "a bracket")?;
            let mut dimensions = vec![self.bounds(&TokenType::RightBracket)?];
            while self.take(&TokenType::Comma) {
                dimensions.push(self.bounds(&TokenType::RightBracket)?);
            }
            self.need(&TokenType::RightBracket, "a closing bracket")?;
            self.need(&TokenType::Of, "OF")?;
            return Ok(Type::Array { dimensions, of: Box::new(self.ty()?) });
        }
        if self.take(&TokenType::LeftParen) {
            let mut values = Vec::new();
            loop {
                let name = self.name()?;
                let number = if self.take(&TokenType::Assignment) {
                    Some(self.until(&[TokenType::Comma, TokenType::RightParen], "a value")?)
                } else {
                    None
                };
                values.push((name, number));
                if !self.take(&TokenType::Comma) {
                    break;
                }
            }
            self.need(&TokenType::RightParen, "a closing parenthesis")?;
            let word = self.tokens.get(self.at).map(|t| t.text.clone()).unwrap_or_default();
            let base = elementary(&word).map(|ty| ty.to_string());
            self.at += usize::from(base.is_some());
            return Ok(Type::Enumeration { values, base });
        }
        let wide = self.next_is(&TokenType::WString);
        if self.take(&TokenType::String) || self.take(&TokenType::WString) {
            let length = if self.take(&TokenType::LeftBracket) {
                let length = self.until(&[TokenType::RightBracket], "a length")?;
                self.at += 1;
                Some(length)
            } else if self.take(&TokenType::LeftParen) {
                let length = self.until(&[TokenType::RightParen], "a length")?;
                self.at += 1;
                Some(length)
            } else {
                None
            };
            return Ok(Type::Text { wide, length });
        }
        if self.take(&TokenType::Identifier) {
            return Ok(Type::Named(self.slice(from)));
        }
        let word = self.tokens.get(self.at).map(|t| t.text.clone()).unwrap_or_default();
        let Some(of) = elementary(&word) else { return self.refuse("a type") };
        self.at += 1;
        if !self.take(&TokenType::LeftParen) {
            return Ok(of);
        }
        let (lower, upper) = self.bounds(&TokenType::RightParen)?;
        self.need(&TokenType::RightParen, "a closing parenthesis")?;
        Ok(Type::Subrange { of: Box::new(of), lower, upper })
    }

    fn bounds(&mut self, end: &TokenType) -> Read<(String, String)> {
        let lower = self.until(&[TokenType::Range], "a lower bound")?;
        self.need(&TokenType::Range, "two dots")?;
        Ok((lower, self.until(&[end.clone(), TokenType::Comma], "an upper bound")?))
    }

    fn initial(&mut self, ends: &[TokenType]) -> Read<Option<Initial>> {
        if self.take(&TokenType::Assignment) {
            self.value(ends).map(Some)
        } else {
            Ok(None)
        }
    }

    fn value(&mut self, ends: &[TokenType]) -> Read<Initial> {
        if self.take(&TokenType::LeftBracket) {
            let ends = [TokenType::Comma, TokenType::RightBracket];
            let mut values = Vec::new();
            loop {
                let repeats = matches!(self.tokens.get(self.at + 1).map(|t| &t.token_type), Some(TokenType::LeftParen))
                    && self.next_is(&TokenType::Digits);
                if repeats {
                    let count = self.tokens[self.at].text.clone();
                    self.at += 2;
                    values.push((Some(count), self.value(&[TokenType::RightParen])?));
                    self.need(&TokenType::RightParen, "a closing parenthesis")?;
                } else {
                    values.push((None, self.value(&ends)?));
                }
                if !self.take(&TokenType::Comma) {
                    break;
                }
            }
            self.need(&TokenType::RightBracket, "a closing bracket")?;
            return Ok(Initial::Array(values));
        }
        let names_a_member = matches!(self.tokens.get(self.at + 2).map(|t| &t.token_type), Some(TokenType::Assignment));
        if names_a_member && self.take(&TokenType::LeftParen) {
            let mut members = Vec::new();
            loop {
                let name = self.name()?;
                self.need(&TokenType::Assignment, ":=")?;
                members.push((name, self.value(&[TokenType::Comma, TokenType::RightParen])?));
                if !self.take(&TokenType::Comma) {
                    break;
                }
            }
            self.need(&TokenType::RightParen, "a closing parenthesis")?;
            return Ok(Initial::Structure(members));
        }
        self.until(ends, "a value").map(Initial::Simple)
    }

    fn configuration(&mut self) -> Read<Configuration> {
        let mut globals = Vec::new();
        self.globals(&mut globals)?;
        self.need(&TokenType::Resource, "RESOURCE")?;
        let resource = self.name()?;
        self.need(&TokenType::On, "ON")?;
        let processor = self.name()?;
        self.globals(&mut globals)?;
        let mut tasks: Vec<Task> = Vec::new();
        while self.take(&TokenType::Task) {
            let name = self.name()?;
            self.need(&TokenType::LeftParen, "a parenthesis")?;
            let (mut interval, mut priority) = (None, None);
            loop {
                let at = self.at;
                let setting = self.name()?.to_ascii_uppercase();
                self.need(&TokenType::Assignment, ":=")?;
                let value = self.until(&[TokenType::Comma, TokenType::RightParen], "a value")?;
                match setting.as_str() {
                    "INTERVAL" => interval = microseconds(&value),
                    "PRIORITY" => priority = Some(value),
                    _ => {
                        self.at = at;
                        return self.refuse("INTERVAL or PRIORITY");
                    }
                }
                if !self.take(&TokenType::Comma) {
                    break;
                }
            }
            let Some(interval_us) = interval else { return self.refuse("a task with an INTERVAL such as T#100ms") };
            self.need(&TokenType::RightParen, "a closing parenthesis")?;
            self.need(&TokenType::Semicolon, "a semicolon")?;
            tasks.push(Task { name, interval_us, priority: priority.unwrap_or_else(|| "0".to_string()), programs: Vec::new() });
        }
        while self.take(&TokenType::Program) {
            let name = self.name()?;
            self.need(&TokenType::With, "WITH and the task's name")?;
            let task = self.name()?;
            let Some(task) = tasks.iter().position(|t| t.name.eq_ignore_ascii_case(&task)) else {
                return self.refuse("the name of a task");
            };
            self.need(&TokenType::Colon, "a colon")?;
            let program = self.name()?;
            self.need(&TokenType::Semicolon, "a semicolon")?;
            tasks[task].programs.push(Instance { name, program });
        }
        self.need(&TokenType::EndResource, "END_RESOURCE")?;
        self.need(&TokenType::EndConfiguration, "END_CONFIGURATION")?;
        Ok(Configuration { globals, resource, processor, tasks })
    }

    fn globals(&mut self, globals: &mut Vec<Section>) -> Read<()> {
        while self.next_is(&TokenType::VarGlobal) {
            globals.extend(self.section()?);
        }
        Ok(())
    }
}

fn is_unit_keyword(token: &TokenType) -> bool {
    matches!(
        token,
        TokenType::Function
            | TokenType::FunctionBlock
            | TokenType::Program
            | TokenType::Configuration
            | TokenType::Type
            | TokenType::EndFunction
            | TokenType::EndFunctionBlock
            | TokenType::EndProgram
            | TokenType::EndConfiguration
            | TokenType::EndType
    )
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Type::Elementary(name) | Type::Named(name) => f.write_str(name),
            Type::Text { wide, length } => {
                f.write_str(if *wide { "WSTRING" } else { "STRING" })?;
                length.iter().try_for_each(|length| write!(f, "[{length}]"))
            }
            Type::Array { dimensions, of } => {
                let dimensions: Vec<String> = dimensions.iter().map(|(lower, upper)| format!("{lower}..{upper}")).collect();
                write!(f, "ARRAY[{}] OF {of}", dimensions.join(", "))
            }
            Type::Subrange { of, lower, upper } => write!(f, "{of}({lower}..{upper})"),
            Type::Enumeration { values, base } => {
                let numbered = |(name, number): &(String, Option<String>)| match number {
                    Some(number) => format!("{name} := {number}"),
                    None => name.clone(),
                };
                write!(f, "({})", values.iter().map(numbered).collect::<Vec<_>>().join(", "))?;
                base.iter().try_for_each(|base| write!(f, " {base}"))
            }
            Type::Structure(members) => {
                f.write_str("STRUCT\n")?;
                members.iter().try_for_each(|member| write!(f, "    {member}"))?;
                f.write_str("  END_STRUCT")
            }
        }
    }
}

impl std::fmt::Display for Initial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Initial::Simple(value) => f.write_str(value),
            Initial::Array(values) => {
                let shown: Vec<String> = values
                    .iter()
                    .map(|(count, value)| count.as_ref().map_or_else(|| value.to_string(), |count| format!("{count}({value})")))
                    .collect();
                write!(f, "[{}]", shown.join(", "))
            }
            Initial::Structure(members) => {
                let shown: Vec<String> = members.iter().map(|(name, value)| format!("{name} := {value}")).collect();
                write!(f, "({})", shown.join(", "))
            }
        }
    }
}

impl std::fmt::Display for Variable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)?;
        self.address.iter().try_for_each(|address| write!(f, " AT {address}"))?;
        write!(f, " : {}", self.ty)?;
        self.initial.iter().try_for_each(|value| write!(f, " := {value}"))?;
        f.write_str(";\n")
    }
}

impl std::fmt::Display for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.scope.keyword())?;
        self.storage.iter().try_for_each(|storage| write!(f, " {}", storage.keyword()))?;
        f.write_str("\n")?;
        self.variables.iter().try_for_each(|variable| write!(f, "  {variable}"))?;
        f.write_str("END_VAR\n")
    }
}

#[must_use]
pub fn declaration(kind: Kind, name: &str, content: &Content) -> String {
    match content {
        Content::Type { ty, initial } => {
            let initial = initial.as_ref().map(|value| format!(" := {value}")).unwrap_or_default();
            format!("TYPE\n  {name} : {ty}{initial};\nEND_TYPE")
        }
        Content::Unit { returns, sections } => {
            if kind == Kind::Globals {
                return sections.iter().map(Section::to_string).collect();
            }
            let returns = returns.as_ref().map(|ty| format!(" : {ty}")).unwrap_or_default();
            let sections: String = sections.iter().map(Section::to_string).collect();
            format!("{} {name}{returns}\n{sections}", kind.keyword())
        }
        Content::Configuration(c) => {
            let (of_the_configuration, of_the_resource) = c.globals.split_at(c.globals.len().min(1));
            let shown = |globals: &[Section]| globals.iter().map(Section::to_string).collect::<String>();
            let mut out = format!("CONFIGURATION {name}\n{}  RESOURCE {} ON {}\n", shown(of_the_configuration), c.resource, c.processor);
            out.push_str(&shown(of_the_resource));
            for task in &c.tasks {
                let interval = if task.interval_us.is_multiple_of(1000) {
                    format!("{}ms", task.interval_us / 1000)
                } else {
                    format!("{}us", task.interval_us)
                };
                out.push_str(&format!("    TASK {}(INTERVAL := T#{interval}, PRIORITY := {});\n", task.name, task.priority));
            }
            for (task, instance) in c.tasks.iter().flat_map(|task| task.programs.iter().map(move |instance| (task, instance))) {
                out.push_str(&format!("    PROGRAM {} WITH {} : {};\n", instance.name, task.name, instance.program));
            }
            out + "  END_RESOURCE\nEND_CONFIGURATION"
        }
    }
}
