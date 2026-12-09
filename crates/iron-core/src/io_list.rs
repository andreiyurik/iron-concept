use crate::edit::{self, Edit, Member, Value};
use calamine::{Data, Reader};
use iron_config::diag::Report;
use iron_config::model::{EVIDENCE, EVIDENCE_AT, EVIDENCE_DOCUMENT};
use iron_config::yaml;
use iron_config::{check, Files};
use iron_domain::source::{from_datasheet, parse_modbus, Table};
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Component, Path};

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Text(String),
    Number(f64),
}

impl Cell {
    fn text(&self) -> Option<String> {
        match self {
            Cell::Empty => None,
            Cell::Text(t) => Some(t.trim().to_string()).filter(|t| !t.is_empty()),
            Cell::Number(n) => Some(n.to_string()),
        }
    }

    fn number(&self) -> Option<Result<String, String>> {
        match self {
            Cell::Number(n) => Some(Ok(n.to_string())),
            other => other.text().map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.to_string()).ok_or(t)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<(usize, Vec<Cell>)>,
}

#[must_use]
pub fn sheet(name: &str, start_row: usize, rows: Vec<Vec<Cell>>) -> Sheet {
    let mut rows = rows.into_iter().enumerate().map(|(i, r)| (start_row + i, r)).filter(|(_, r)| r.iter().any(|c| c.text().is_some()));
    let headers = rows.next().map(|(_, r)| r.iter().map(|c| c.text().unwrap_or_default()).collect()).unwrap_or_default();
    Sheet { name: name.into(), headers, rows: rows.collect() }
}

pub fn read(path: &Path, name: Option<&str>) -> Result<Sheet, String> {
    let mut book = calamine::open_workbook_auto(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let names = book.sheet_names();
    let name = match name {
        Some(n) if names.iter().any(|s| s == n) => n.to_string(),
        Some(n) => return Err(format!("no sheet '{n}' in {}; sheets: {}", path.display(), names.join(", "))),
        None => names.first().cloned().ok_or_else(|| format!("{} has no sheets", path.display()))?,
    };
    let range = book.worksheet_range(&name).map_err(|e| format!("{}: {e}", path.display()))?;
    let (top, left) = range.start().unwrap_or_default();
    let cell = |d: &Data| match d {
        Data::Empty | Data::Error(_) => Cell::Empty,
        Data::Int(i) => Cell::Number(*i as f64),
        Data::Float(f) => Cell::Number(*f),
        other => Cell::Text(other.to_string()),
    };
    let pad = vec![Cell::Empty; left as usize];
    let rows = range.rows().map(|r| pad.iter().cloned().chain(r.iter().map(cell)).collect()).collect();
    Ok(sheet(&name, top as usize + 1, rows))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Name,
    Area,
    Connection,
    Source,
    Type,
    Description,
    Unit,
    Signal,
    ScanRate,
    Deadband,
    RangeMin,
    RangeMax,
}

const FIELDS: [(Field, &str, &[&str]); 12] = [
    (Field::Name, "name", &["tag", "tagno", "tagname", "tagnumber", "name"]),
    (Field::Area, "area", &["area"]),
    (Field::Connection, "connection", &["plc", "controller", "connection"]),
    (Field::Source, "source", &["address", "modbusaddress", "register"]),
    (Field::Type, "type", &["type", "datatype"]),
    (Field::Description, "description", &["description", "service"]),
    (Field::Unit, "unit", &["unit", "units", "engunit"]),
    (Field::Signal, "signal", &["signal", "signaltype"]),
    (Field::ScanRate, "scan_rate", &[]),
    (Field::Deadband, "deadband", &[]),
    (Field::RangeMin, "range.0", &["rangemin", "min", "lrv"]),
    (Field::RangeMax, "range.1", &["rangemax", "max", "urv"]),
];

impl Field {
    #[must_use]
    pub fn parse(target: &str) -> Option<Field> {
        FIELDS.iter().find(|(_, name, _)| *name == target.trim()).map(|(f, ..)| *f)
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        FIELDS.iter().find(|(f, ..)| *f == self).map_or("", |(_, n, _)| n)
    }

    #[must_use]
    pub fn targets() -> String {
        Self::targets_list().collect::<Vec<_>>().join(", ")
    }

    pub fn targets_list() -> impl Iterator<Item = &'static str> {
        FIELDS.iter().map(|(_, n, _)| *n)
    }
}

pub type Mapping = BTreeMap<usize, Field>;

fn squash(header: &str) -> String {
    header.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[must_use]
pub fn guess(header: &str) -> Option<Field> {
    let h = squash(header);
    FIELDS.iter().find(|(_, name, known)| known.contains(&h.as_str()) || squash(name) == h).map(|(f, ..)| *f)
}

#[must_use]
pub fn guess_all(headers: &[String]) -> Mapping {
    let mut taken = BTreeSet::new();
    headers.iter().enumerate().filter_map(|(i, h)| guess(h).filter(|f| taken.insert(*f)).map(|f| (i, f))).collect()
}

pub fn parse_map(spec: &str, headers: &[String]) -> Result<Mapping, String> {
    let mut mapping = Mapping::new();
    for pair in split_pairs(spec)? {
        let (column, target) = pair.rsplit_once('=').ok_or_else(|| format!("'{pair}' is not COLUMN=TARGET"))?;
        let column = column.trim();
        let column = column.strip_prefix('"').and_then(|c| c.strip_suffix('"')).unwrap_or(column);
        let field = Field::parse(target).ok_or_else(|| format!("unknown target '{}'; targets: {}", target.trim(), Field::targets()))?;
        let i = headers.iter().position(|h| squash(h) == squash(column));
        let i = i.ok_or_else(|| format!("no column '{column}'; columns: {}", headers.join(", ")))?;
        if mapping.values().any(|f| *f == field) {
            return Err(format!("'{}' is mapped twice", field.name()));
        }
        if let Some(earlier) = mapping.insert(i, field) {
            return Err(format!("column '{column}' is mapped to both {} and {}", earlier.name(), field.name()));
        }
    }
    Ok(mapping)
}

fn split_pairs(spec: &str) -> Result<Vec<String>, String> {
    let (mut pairs, mut current, mut quoted) = (Vec::new(), String::new(), false);
    for c in spec.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            ',' if !quoted => pairs.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    if quoted {
        return Err("unclosed quote in --map".into());
    }
    pairs.push(current);
    Ok(pairs.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
}

#[must_use]
pub fn map_arg(mapping: &Mapping, headers: &[String]) -> String {
    let column = |h: &str| if h.contains([',', '=']) { format!("\"{h}\"") } else { h.to_string() };
    mapping.iter().map(|(i, f)| format!("{}={}", column(&headers[*i]), f.name())).collect::<Vec<_>>().join(", ")
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub area: Option<String>,
    pub connection: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Import {
    pub changed: Files,
    pub tags: Vec<String>,
    pub conversions: Vec<(usize, String, String)>,
    pub assumptions: Vec<(usize, String, String)>,
    pub skipped: Vec<(usize, String)>,
}

struct Candidate {
    row: usize,
    area: String,
    key: String,
    value: Value,
}

impl Candidate {
    fn name(&self) -> String {
        format!("{}.{}", self.area, self.key)
    }

    fn cited(mut self, document: &str, sheet: &str) -> Candidate {
        if let Value::Map(fields) = &mut self.value {
            let at = format!("sheet '{sheet}', row {}", self.row);
            let evidence = vec![Member::new(EVIDENCE_DOCUMENT, Value::Text(document.into())), Member::new(EVIDENCE_AT, Value::Text(at))];
            fields.push(Member::new(EVIDENCE, Value::Map(evidence)));
        }
        self
    }
}

#[must_use]
pub fn key(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_');
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("t_{out}")
    } else {
        out.to_string()
    }
}

#[must_use]
pub fn document_name(root: &Path, file: &str) -> String {
    let given = Path::new(file);
    let inside = if given.is_absolute() {
        let root = std::fs::canonicalize(root).ok();
        let at = std::fs::canonicalize(given).ok();
        root.zip(at).and_then(|(root, at)| at.strip_prefix(&root).ok().map(Path::to_path_buf))
    } else {
        Some(given.to_path_buf())
    };
    let parts: Option<Vec<String>> = inside.and_then(|p| {
        p.components()
            .filter(|c| !matches!(c, Component::CurDir))
            .map(|c| match c {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    });
    match parts.filter(|p| !p.is_empty()) {
        Some(parts) => parts.join("/"),
        None => given.file_name().map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned()),
    }
}

pub fn import(files: &Files, document: &str, sheet: &Sheet, mapping: &Mapping, options: &Options) -> Result<Import, Report> {
    let before = check(files);
    if !before.report.is_valid() {
        return Err(before.report);
    }
    let homes = areas(files);
    let mut out = Import::default();
    let mut waiting: BTreeMap<String, VecDeque<Candidate>> = BTreeMap::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    for (row, cells) in &sheet.rows {
        let get = |field: Field| mapping.iter().find(|(_, f)| **f == field).and_then(|(i, _)| cells.get(*i)).unwrap_or(&Cell::Empty);
        match candidate(*row, &get, options, &mut out).map(|c| c.cited(document, &sheet.name)) {
            Err(reason) => out.skipped.push((*row, reason)),
            Ok(c) if before.project.tags.contains_key(c.name().as_str()) => {
                out.skipped.push((*row, format!("{} already exists; existing tags are never changed", c.name())));
            }
            Ok(c) if candidates.iter().any(|k| k.name() == c.name()) => waiting.entry(c.name()).or_default().push_back(c),
            Ok(c) => candidates.push(c),
        }
    }
    loop {
        match edit::apply(files, &edits(&candidates, &homes)) {
            Ok(changed) => {
                out.changed = changed;
                break;
            }
            Err(report) => {
                let mut rejected = BTreeMap::new();
                for d in report.diagnostics.iter().filter(|d| d.severity == iron_config::Severity::Error) {
                    let owner = candidates
                        .iter()
                        .position(|c| d.location.path == c.name() || d.location.path.starts_with(&format!("{}.", c.name())));
                    if let Some(i) = owner {
                        rejected.entry(i).or_insert_with(|| format!("{}: {} [{}]", d.location.path, d.message, d.code));
                    }
                }
                if rejected.is_empty() {
                    return Err(report);
                }
                for (i, reason) in rejected.into_iter().rev() {
                    let dropped = candidates.remove(i);
                    if let Some(next) = waiting.get_mut(&dropped.name()).and_then(VecDeque::pop_front) {
                        candidates.push(next);
                    }
                    out.skipped.push((dropped.row, reason));
                }
            }
        }
    }
    for (name, rest) in waiting {
        let first = candidates.iter().find(|c| c.name() == name).map_or(0, |c| c.row);
        out.skipped.extend(rest.into_iter().map(|c| (c.row, format!("{name} repeats row {first}"))));
    }
    out.skipped.sort_by_key(|(row, _)| *row);
    let kept: BTreeSet<usize> = candidates.iter().map(|c| c.row).collect();
    out.assumptions.retain(|(row, ..)| kept.contains(row));
    out.conversions.retain(|(row, ..)| kept.contains(row));
    out.tags = candidates.iter().map(Candidate::name).collect();
    Ok(out)
}

fn candidate<'c>(row: usize, get: &dyn Fn(Field) -> &'c Cell, options: &Options, out: &mut Import) -> Result<Candidate, String> {
    let name = get(Field::Name).text().ok_or("no tag name")?;
    let tag = key(&name);
    if tag.is_empty() {
        return Err(format!("tag name '{name}' has no letters or digits"));
    }
    let area = get(Field::Area).text().or_else(|| options.area.clone()).map(|a| key(&a));
    let area = area.filter(|a| !a.is_empty()).ok_or("no area: map a column to area or pass --area")?;
    let address = get(Field::Source).text().ok_or("no address")?;
    let source = if address.contains("://") {
        address
    } else {
        let (table, at) =
            from_datasheet(&address).ok_or_else(|| format!("address '{address}' is neither a source URI nor Modicon notation"))?;
        let host = get(Field::Connection).text().or_else(|| options.connection.clone());
        let host = host.ok_or("no connection: map a column to connection or pass --connection")?;
        let table = match table {
            Table::Coil => "coil",
            Table::Discrete => "discrete",
            Table::Holding => "holding",
            Table::Input => "input",
        };
        let uri = format!("modbus://{host}/{table}/{at}");
        out.conversions.push((row, address, uri.clone()));
        uri
    };
    let full = format!("{area}.{tag}");
    let ty = match get(Field::Type).text() {
        Some(t) => {
            let ty = t.to_lowercase();
            TagType::parse(&ty).ok_or_else(|| format!("type '{t}' is not one of {}", TagType::NAMES))?;
            ty
        }
        None => {
            let digital = parse_modbus(&source).map_err(|_| "no type: map a column to type")?.table;
            let ty = if matches!(digital, Table::Coil | Table::Discrete) { "bool" } else { "float32" };
            out.assumptions.push((row, full.clone(), format!("type {ty} (no type column)")));
            ty.to_string()
        }
    };
    let mut fields = vec![Member::new("source", Value::Text(source)), Member::new("type", Value::Raw(ty.clone()))];
    for (field, name) in
        [(Field::Description, "description"), (Field::Unit, "unit"), (Field::Signal, "signal"), (Field::ScanRate, "scan_rate")]
    {
        if let Some(text) = get(field).text() {
            fields.push(Member::new(name, Value::Text(text)));
        }
    }
    if let Some(n) = get(Field::Deadband).number() {
        fields.push(Member::new("deadband", Value::Raw(n.map_err(|t| format!("deadband '{t}' is not a number"))?)));
    }
    if ty != "bool" {
        match (get(Field::RangeMin).number(), get(Field::RangeMax).number()) {
            (None, None) => {}
            (Some(lo), Some(hi)) => {
                let lo = lo.map_err(|t| format!("range min '{t}' is not a number"))?;
                let hi = hi.map_err(|t| format!("range max '{t}' is not a number"))?;
                fields.push(Member::new("range", Value::Seq(vec![Value::Raw(lo), Value::Raw(hi)])));
            }
            _ => return Err("a range needs both min and max".into()),
        }
    }
    Ok(Candidate { row, area, key: tag, value: Value::Map(fields) })
}

fn areas(files: &Files) -> BTreeMap<String, String> {
    let mut homes = BTreeMap::new();
    for (file, src) in files.iter().filter(|(f, _)| f.starts_with("config/tags/")) {
        if let (Some(root), _) = yaml::parse(src) {
            for e in root.entries().unwrap_or_default() {
                homes.entry(e.key.clone()).or_insert_with(|| file.clone());
            }
        }
    }
    homes
}

fn edits(candidates: &[Candidate], homes: &BTreeMap<String, String>) -> Vec<Edit> {
    let mut started = BTreeSet::new();
    candidates
        .iter()
        .map(|c| {
            let entry = Value::Map(vec![Member::new(c.key.clone(), c.value.clone())]);
            match homes.get(&c.area) {
                Some(file) => Edit::Add { file: file.clone(), path: vec![c.area.clone()], key: c.key.clone(), value: c.value.clone() },
                None if started.insert(c.area.clone()) => {
                    Edit::Add { file: format!("config/tags/{}.yaml", c.area), path: vec![], key: c.area.clone(), value: entry }
                }
                None => Edit::Add {
                    file: format!("config/tags/{}.yaml", c.area),
                    path: vec![c.area.clone()],
                    key: c.key.clone(),
                    value: c.value.clone(),
                },
            }
        })
        .collect()
}

impl Import {
    #[must_use]
    pub fn report(&self, source: &str, sheet: &str) -> String {
        let mut md = format!(
            "# IO-list import\n\nSource: `{source}`, sheet `{sheet}`. Tags generated: {}. Rows skipped: {}.\n",
            self.tags.len(),
            self.skipped.len()
        );
        let cell = |s: &str| s.replace('|', "\\|").replace("\r\n", " ").replace(['\n', '\r'], " ").replace('`', "'");
        if !self.skipped.is_empty() {
            md.push_str("\n## Skipped rows\n\n| Row | Reason |\n|---|---|\n");
            self.skipped.iter().for_each(|(r, why)| _ = writeln!(md, "| {r} | {} |", cell(why)));
        }
        if !self.conversions.is_empty() {
            md.push_str("\n## Address conversions\n\n| Row | Datasheet address | Source |\n|---|---|---|\n");
            self.conversions.iter().for_each(|(r, a, s)| _ = writeln!(md, "| {r} | `{}` | `{}` |", cell(a), cell(s)));
        }
        if !self.assumptions.is_empty() {
            md.push_str("\n## Assumptions\n\n| Row | Tag | Assumed |\n|---|---|---|\n");
            self.assumptions.iter().for_each(|(r, t, a)| _ = writeln!(md, "| {r} | `{}` | {} |", cell(t), cell(a)));
        }
        md
    }
}
