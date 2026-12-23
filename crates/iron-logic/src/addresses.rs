use crate::outline::{Content, Kind, Outline, Section, Type, Variable};
use crate::Problem;
use std::collections::BTreeMap;
use std::ops::Range;

const DEFAULT_TEXT_LENGTH: u64 = 80;
const NESTED_TYPES: usize = 16;

type File<'a> = (&'a str, &'a str, &'a Outline);

struct Placed<'a> {
    file: &'a str,
    text: &'a str,
    object: Range<usize>,
    name: &'a str,
    address: &'a str,
    region: char,
    unit: char,
    counted_in_units: Range<u64>,
    counted_in_bytes: Range<u64>,
}

pub fn located(outlines: &[File]) -> BTreeMap<String, String> {
    let everywhere = outlines.iter().flat_map(|(_, _, outline)| &outline.objects).flat_map(|o| sections(&o.content));
    let variables = everywhere.flat_map(|section| &section.variables);
    variables.filter_map(|v| Some((v.name.to_ascii_lowercase(), v.address.clone()?.to_ascii_uppercase()))).collect()
}

pub(crate) fn sections(content: &Content) -> &[Section] {
    match content {
        Content::Unit { sections, .. } => sections,
        Content::Configuration(configuration) => &configuration.globals,
        Content::Type { .. } => &[],
    }
}

pub fn assumed(outlines: &[File]) -> Result<Option<Problem>, Vec<Problem>> {
    let types: BTreeMap<String, &Type> = outlines
        .iter()
        .flat_map(|(_, _, outline)| &outline.objects)
        .filter_map(|o| match &o.content {
            Content::Type { ty, .. } => Some((o.name.to_ascii_lowercase(), ty)),
            _ => None,
        })
        .collect();
    let mut found = Vec::new();
    let mut placed: Vec<Placed> = Vec::new();
    for (file, text, outline) in outlines {
        for object in &outline.objects {
            let variables = sections(&object.content).iter().flat_map(|section| &section.variables);
            for (variable, address) in variables.filter_map(|v| Some((v, v.address.as_deref()?))) {
                let problem = |message: String, help: &str| at((file, text, &object.span), address, message, help);
                if matches!(object.kind, Kind::Function | Kind::FunctionBlock) {
                    found.push(problem(
                        format!("{} is placed at {address} inside {} {}", variable.name, object.kind.keyword(), object.name),
                        "Declare it in the PROGRAM or in a VAR_GLOBAL list, and pass it to the block.",
                    ));
                } else if !address.contains('*') {
                    match place(variable, address, &types) {
                        Some((region, unit, counted_in_units, counted_in_bytes)) => placed.push(Placed {
                            file,
                            text,
                            object: object.span.clone(),
                            name: &variable.name,
                            address,
                            region,
                            unit,
                            counted_in_units,
                            counted_in_bytes,
                        }),
                        None => found.push(problem(
                            format!(
                                "how much memory {} takes at {address} cannot be told, so it may share it with another variable",
                                variable.name
                            ),
                            "Use an address such as %MW0 or %IX0.0, and types and array bounds with literal sizes.",
                        )),
                    }
                }
            }
        }
    }
    let (shared, assumption) = shared(&placed);
    found.extend(shared);
    if found.is_empty() {
        Ok(assumption)
    } else {
        Err(found)
    }
}

fn at((file, text, object): (&str, &str, &Range<usize>), address: &str, message: String, help: &str) -> Problem {
    let start = text[object.clone()].find(address).map_or(object.start, |at| object.start + at);
    Problem { code: None, file: file.to_string(), start, end: start + address.len(), message, help: help.to_string() }
}

fn shared(placed: &[Placed]) -> (Vec<Problem>, Option<Problem>) {
    let units = overlaps(placed, |p| &p.counted_in_units);
    let bytes = overlaps(placed, |p| &p.counted_in_bytes);
    let apart = |one: &Range<u64>, other: &Range<u64>| one.end <= other.start || other.end <= one.start;
    let neighbours = bytes.iter().find(|(one, other)| {
        let (one, other) = (&placed[*one], &placed[*other]);
        one.unit == other.unit && apart(&one.counted_in_units, &other.counted_in_units)
    });
    let assumption = neighbours.map(|(one, other)| {
        let (one, other) = (&placed[*one], &placed[*other]);
        at(
            (other.file, other.text, &other.object),
            other.address,
            format!(
                "{} at {} and {} at {} are apart only if the PLC counts addresses in whole elements, which IRON assumes for this program",
                one.name, one.address, other.name, other.address
            ),
            "Check how the PLC counts: %MW1 is bytes 2 and 3 here. Where it is bytes 1 and 2, these variables overwrite each other and a scenario does not show it.",
        )
    });
    let pairs = if assumption.is_some() { units } else { units.into_iter().chain(bytes).collect() };
    let named: BTreeMap<usize, usize> = pairs.into_iter().map(|(one, other)| (other, one)).collect();
    let problem = |(other, one): (usize, usize)| {
        let (one, other) = (&placed[one], &placed[other]);
        at(
            (other.file, other.text, &other.object),
            other.address,
            format!(
                "{} at {} and {} at {} may share memory, and a scenario would not see it",
                one.name, one.address, other.name, other.address
            ),
            "Give each its own address, and take the parts of one word with word.0 or word.1.",
        )
    };
    (named.into_iter().map(problem).collect(), assumption)
}

fn overlaps(placed: &[Placed], range: for<'a> fn(&'a Placed) -> &'a Range<u64>) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..placed.len()).collect();
    order.sort_by_key(|at| (placed[*at].region, range(&placed[*at]).start, *at));
    let mut furthest: Option<usize> = None;
    let mut found = Vec::new();
    for at in order {
        let same_region = furthest.filter(|before| placed[*before].region == placed[at].region);
        if let Some(before) = same_region.filter(|before| range(&placed[at]).start < range(&placed[*before]).end) {
            found.push((before, at));
        }
        if same_region.is_none_or(|before| range(&placed[before]).end <= range(&placed[at]).end) {
            furthest = Some(at);
        }
    }
    found
}

fn place(variable: &Variable, address: &str, types: &BTreeMap<String, &Type>) -> Option<(char, char, Range<u64>, Range<u64>)> {
    let upper = address.to_ascii_uppercase();
    let mut rest = upper.strip_prefix('%')?;
    let region = rest.chars().next()?;
    rest = &rest[1..];
    let unit = rest.chars().next().filter(char::is_ascii_alphabetic);
    rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let numbers: Vec<u64> = rest.split('.').map(|n| n.parse().ok().filter(|n| *n < 1 << 32)).collect::<Option<_>>()?;
    let (bytes, _) = size(&variable.ty, types, 0)?;
    let is_bit = matches!(&variable.ty, Type::Elementary(name) if name == "BOOL");
    let unit = unit.unwrap_or('X');
    let of_bytes = |start: u64| start * 8..start * 8 + bytes * 8;
    match (unit, numbers.as_slice()) {
        ('X', [byte, bit]) if is_bit && *bit < 8 => {
            let at = byte * 8 + bit;
            Some((region, unit, at..at + 1, at..at + 1))
        }
        ('B' | 'W' | 'D' | 'L', [index]) => {
            let width = match unit {
                'B' => 1,
                'W' => 2,
                'D' => 4,
                _ => 8,
            };
            Some((region, unit, of_bytes(index * width), of_bytes(*index)))
        }
        _ => None,
    }
}

fn size(ty: &Type, types: &BTreeMap<String, &Type>, depth: usize) -> Option<(u64, u64)> {
    if depth > NESTED_TYPES {
        return None;
    }
    let own = |bytes: u64| Some((bytes, bytes));
    match ty {
        Type::Elementary(name) => match name.as_str() {
            "BOOL" | "BYTE" | "SINT" | "USINT" => own(1),
            "WORD" | "INT" | "UINT" => own(2),
            "DWORD" | "DINT" | "UDINT" | "REAL" | "TIME" | "DATE" | "TOD" | "DT" => own(4),
            _ => own(8),
        },
        Type::Text { wide, length } => {
            let length = length.as_ref().map_or(Some(DEFAULT_TEXT_LENGTH), |length| length.trim().parse().ok())?;
            let unit = 1 + u64::from(*wide);
            Some((length.checked_add(1)?.checked_mul(unit)?, unit))
        }
        Type::Named(name) => size(types.get(&name.to_ascii_lowercase())?, types, depth + 1),
        Type::Subrange { of, .. } => size(of, types, depth + 1),
        Type::Enumeration { base, .. } => size(&Type::Elementary(base.clone().unwrap_or_else(|| "INT".to_string())), types, depth + 1),
        Type::Array { dimensions, of } => {
            let (bytes, align) = size(of, types, depth + 1)?;
            let count = dimensions.iter().try_fold(1_u64, |count, (lower, upper)| {
                let (lower, upper): (i64, i64) = (lower.trim().parse().ok()?, upper.trim().parse().ok()?);
                count.checked_mul(u64::try_from(upper.checked_sub(lower)?.checked_add(1)?).ok()?)
            })?;
            Some((bytes.checked_mul(count).filter(|bytes| *bytes < 1 << 32)?, align))
        }
        Type::Structure(members) => {
            let (mut end, mut widest) = (0_u64, 1);
            for member in members {
                let (bytes, align) = size(&member.ty, types, depth + 1)?;
                end = end.next_multiple_of(align) + bytes;
                widest = widest.max(align);
            }
            Some((end.next_multiple_of(widest), widest))
        }
    }
}
