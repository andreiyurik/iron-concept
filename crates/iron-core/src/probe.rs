use crate::edit::{self, Edit, Value};
use crate::ops::Outcome;
use iron_config::model::Connection;
use iron_config::protocol::modbus::{Settings, DEFAULT_ORDER, DEFAULT_PORT, DEFAULT_UNIT};
use iron_config::protocol::Protocol;
use iron_config::schema::TYPES;
use iron_config::yaml::member;
use iron_config::{Files, Project};
use iron_domain::decode::{decode, ByteOrder};
use iron_domain::link::{Link, SerialLine};
use iron_domain::path::TagPath;
use iron_domain::probe::{
    best, candidates, exception_meaning, rank, shown, Answer, Candidate, Cell, Job, Range, Ranked, Request, Scan, Target, DEFAULT_RANGE,
    MATCH_FLOOR, MATCH_SHARE,
};
use iron_domain::scaling::{convert, Scaling};
use iron_domain::source::{with_order, Table};
use iron_domain::time::Millis;
use iron_domain::{Quality, TagType, Value as Reading};
use serde_json::{json, Value as Json};
use std::fmt::Write;
use std::net::ToSocketAddrs;

pub type Device = fn(&Target, Job) -> Scan;

#[derive(Debug, Default)]
pub struct Args {
    pub host: String,
    pub unit_id: Option<String>,
    pub ranges: Vec<(Table, String)>,
    pub at: Option<String>,
    pub expect: Option<String>,
    pub interval: Option<String>,
    pub write: bool,
}

pub struct Done {
    pub outcome: Outcome,
    pub changed: Files,
    pub said: String,
}

struct Configured {
    path: TagPath,
    file: String,
    source: String,
    order: ByteOrder,
    scaling: Option<Scaling>,
}

struct Plan {
    target: Target,
    uri_host: String,
    job: Job,
    ty: Option<TagType>,
    expected: Option<f64>,
    tag: Option<Configured>,
}

struct Pair {
    request: Request,
    words: Vec<u16>,
    ranked: Vec<Ranked>,
    best: Option<Ranked>,
    snippet: Option<String>,
}

pub fn run(project: Result<Files, String>, args: &Args, device: Device) -> Result<Done, String> {
    let checked = project.as_ref().ok().map(iron_config::check);
    let model = checked.as_ref().map(|c| &c.project);
    let plan = plan(model, args)?;
    if let Some(tag) = plan.tag.as_ref().filter(|t| args.write && TYPES.location.holds(&t.file)) {
        return Err(format!(
            "--write: {} comes from a device type; run without --write and put the order into {}, or override `source` under the instance",
            tag.path, tag.file
        ));
    }
    if args.write && plan.tag.is_none() {
        return Err("--write needs --expect TAG=VALUE: it corrects the order of a configured tag; for a new tag, paste the snippet \
                    the probe prints into config/tags/"
            .into());
    }
    let scan = device(&plan.target, plan.job.clone());
    let pair = pair(&plan, &scan);
    let mut done = Done { outcome: answer(&plan, &scan, pair.as_ref()), changed: Files::new(), said: String::new() };
    if args.write && scan.stopped.is_none() {
        let files = project.map_err(|e| format!("--write: {e}"))?;
        write(&plan, pair.as_ref(), &files, &mut done);
    }
    Ok(done)
}

fn plan(project: Option<&Project>, args: &Args) -> Result<Plan, String> {
    let connection = project.and_then(|p| p.connections.get(args.host.as_str()));
    let mut target = match connection {
        Some(c) => {
            let device = modbus(&args.host, c)?;
            Target { link: device.link.clone(), unit: device.unit, interval: Millis::ZERO, timeout: c.timeout }
        }
        None => literal(&args.host)?,
    };
    if let Some(unit) = &args.unit_id {
        target.unit = unit.parse().map_err(|_| format!("--unit-id {unit}: write a unit identifier from 0 to 255, such as 1"))?;
    }
    if target.unit == 0 && !matches!(target.link, Link::Tcp { .. }) {
        return Err("--unit-id 0 is the broadcast address of an RTU line, which no device answers; name one unit from 1 to 255".into());
    }
    if let Some(ms) = &args.interval {
        let ms: i64 = ms.parse().ok().filter(|ms| *ms >= 0).ok_or_else(|| format!("--interval {ms}: write milliseconds, such as 250"))?;
        target.interval = Millis::from_ms(ms);
    }
    let uri_host = match &target.link {
        Link::Tcp { host, .. } if connection.is_none() => host.clone(),
        _ => args.host.clone(),
    };
    let ranges = args.ranges.iter().map(|(table, text)| Range::parse(*table, text)).collect::<Result<Vec<_>, _>>()?;
    let (tag_text, expected) = match args.expect.as_deref().map(|e| e.rsplit_once('=').map_or((None, e), |(t, v)| (Some(t), v))) {
        Some((tag, value)) => (tag, Some(expected(value)?)),
        None => (None, None),
    };
    let (at, ty, tag) = match (tag_text, &args.at) {
        (Some(_), Some(_)) => return Err("give --at or --expect TAG=VALUE, not both: a configured tag has its own address".into()),
        (Some(tag), None) => {
            let project = project.ok_or_else(|| format!("--expect {tag}=…: no project here to read the tag from"))?;
            let (request, ty, configured) = configured(project, tag, &args.host, connection)?;
            (Some(request), Some(ty), Some(configured))
        }
        (None, Some(at)) => (Some(pair_request(at)?), None, None),
        (None, None) => (None, None, None),
    };
    if connection.is_none() && is_plain_word(&args.host) && (args.host.as_str(), DEFAULT_PORT).to_socket_addrs().is_err() {
        return Err(no_such_connection(project, &args.host));
    }
    let ranges = if ranges.is_empty() && at.is_none() { vec![DEFAULT_RANGE] } else { ranges };
    Ok(Plan { target, uri_host, job: Job { ranges, at }, ty, expected, tag })
}

fn is_plain_word(host: &str) -> bool {
    !host.contains(['.', ':', '/'])
}

fn no_such_connection(project: Option<&Project>, name: &str) -> String {
    let Some(project) = project.filter(|p| !p.connections.is_empty()) else {
        return format!(
            "the network knows no host '{name}', and there are no connections here to look for that name in; \
             run this in the project's directory, or give the device's address, such as 192.168.1.50"
        );
    };
    let connections = project.connections.iter();
    let modbus = connections.filter(|(_, c)| c.settings.modbus().is_some()).map(|(known, _)| known.as_str());
    let hint = match closest(modbus, name) {
        Some(known) => format!("did you mean {known}?"),
        None => "add the connection, or give the device's address, such as 192.168.1.50".into(),
    };
    format!("config/connections.yaml has no connection '{name}', and the network knows no host of that name; {hint}")
}

fn closest<'a>(known: impl Iterator<Item = &'a str>, wanted: &str) -> Option<&'a str> {
    let alike = known.map(|name| (letters_apart(name, wanted), name));
    alike.filter(|(apart, name)| *apart <= name.len().max(wanted.len()) / 3).min().map(|(_, name)| name)
}

fn letters_apart(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.chars().enumerate() {
            let replaced = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.chars().count()]
}

fn modbus<'a>(host: &str, connection: &'a Connection) -> Result<&'a Settings, String> {
    connection.settings.modbus().ok_or_else(|| format!("{host} is not a Modbus connection; probe reads Modbus devices"))
}

fn target_json(target: &Target) -> Json {
    let mut shown = match &target.link {
        Link::Tcp { host, port } => json!({ "host": host, "port": port }),
        Link::RtuOverTcp { host, port } => json!({ "host": host, "port": port, "framing": "rtu" }),
        Link::Serial(SerialLine { path, baud, parity, stop_bits }) => {
            json!({ "serial": path, "baud": baud, "parity": parity.name(), "stop_bits": stop_bits })
        }
    };
    shown["unit"] = json!(target.unit);
    shown
}

fn literal(host: &str) -> Result<Target, String> {
    if host.starts_with('/') {
        return Err(format!(
            "{host} is a serial port: name the device in config/connections.yaml, such as `meter_1: {{ serial: {host}, baud: 9600, unit: 1 }}`, and probe meter_1"
        ));
    }
    let fallback = Protocol::Modbus.literal(host);
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => {
            let port = port.parse().map_err(|_| format!("{host}: write HOST or HOST:PORT, such as 192.168.1.50:502"))?;
            (name, port)
        }
        None => (host, DEFAULT_PORT),
    };
    if name.is_empty() {
        return Err("give the device's host, such as 192.168.1.50, or a connection name from config/connections.yaml".into());
    }
    Ok(Target { link: Link::Tcp { host: name.to_string(), port }, unit: DEFAULT_UNIT, interval: Millis::ZERO, timeout: fallback.timeout })
}

fn expected(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("--expect {text}: write the value you read on the device's display, such as 23.5"))
}

fn pair_request(at: &str) -> Result<Request, String> {
    let wrong = || format!("--at {at}: write TABLE/ADDRESS with a register table, such as holding/4 or input/0x10");
    let (table, address) = at.split_once('/').ok_or_else(wrong)?;
    let table = Table::parse(table).filter(|t| t.is_register()).ok_or_else(wrong)?;
    let start = iron_domain::probe::address(table, address)?;
    let start = start.checked_add(1).map(|_| start).ok_or_else(|| format!("--at {at}: a register pair needs the next address too"))?;
    Ok(Request { table, start, count: 2 })
}

fn configured(
    project: &Project,
    text: &str,
    host: &str,
    connection: Option<&Connection>,
) -> Result<(Request, TagType, Configured), String> {
    let path = TagPath::parse(text).map_err(|e| format!("--expect {text}=…: {e}"))?;
    let tag = project.tags.get(&path).ok_or_else(|| format!("{path}: no such tag; `iron explain {path}` lists what is close"))?;
    let Some(source) = tag.source.as_ref().and_then(|s| s.device()?.modbus()) else {
        return Err(format!("{path}: reads no Modbus source, so there is nothing to probe"));
    };
    if tag.ty == TagType::Bool {
        return Err(format!("{path}: a bool has no byte order to find; read it with --{} {}", source.table.name(), source.address));
    }
    if source.host != host {
        return Err(format!("{path} reads from {}; probe that: iron probe {} --expect {path}=VALUE", source.host, source.host));
    }
    let declaration = project.declared.tags.get(&path).ok_or_else(|| format!("{path}: not declared in config/tags/"))?;
    let raw = match member(declaration.written(), "source") {
        Some(Value::Text(uri) | Value::Raw(uri)) => uri.clone(),
        _ => return Err(format!("{path}: its source is not written as text")),
    };
    let count = u16::try_from(tag.ty.register_count()).map_err(|_| format!("{path}: too many registers"))?;
    let order = source.order.or(connection.and_then(|c| c.settings.modbus()).map(|m| m.order)).unwrap_or(DEFAULT_ORDER);
    let configured = Configured { path, file: declaration.at().file.clone(), source: raw, order, scaling: tag.scaling };
    Ok((Request { table: source.table, start: source.address, count }, tag.ty, configured))
}

fn pair(plan: &Plan, scan: &Scan) -> Option<Pair> {
    let Some((request, Answer::Registers(words))) = &scan.at else { return None };
    let scaling = plan.tag.as_ref().and_then(|t| t.scaling);
    let found: Vec<Candidate> =
        candidates(words, plan.ty).into_iter().map(|c| Candidate { value: engineering(c.value, scaling), ..c }).collect();
    let ranked = match plan.expected {
        Some(expected) => rank(&found, expected),
        None => found.iter().map(|c| Ranked { candidate: *c, distance: f64::NAN, matches: false }).collect(),
    };
    let best = best(&ranked);
    let snippet = best.map(|b| snippet(plan, request, b.candidate));
    Some(Pair { request: *request, words: words.clone(), ranked, best, snippet })
}

fn engineering(raw: f64, scaling: Option<Scaling>) -> f64 {
    match convert(raw, scaling, None) {
        (value, Quality::Good) => value,
        _ => f64::NAN,
    }
}

fn source_uri(plan: &Plan, request: &Request, order: ByteOrder) -> String {
    match &plan.tag {
        Some(tag) => with_order(&tag.source, order),
        None => format!("modbus://{}/{}/{}?order={}", plan.uri_host, request.table.name(), request.start, order.name()),
    }
}

fn snippet(plan: &Plan, request: &Request, best: Candidate) -> String {
    format!("source: {}\ntype: {}\n", source_uri(plan, request, best.order), best.ty.name())
}

fn write(plan: &Plan, pair: Option<&Pair>, files: &Files, done: &mut Done) {
    let (Some(tag), Some(pair)) = (&plan.tag, pair) else {
        refuse(done, "no_match", "the device did not answer the tag's registers; nothing written\n");
        return;
    };
    let Some(best) = pair.best else {
        refuse(done, "no_match", "no candidate matches the expected value; nothing written\n");
        return;
    };
    let configured = match decode(best.candidate.ty, tag.order, &pair.words, None) {
        Ok(Reading::Number(raw)) => Some(engineering(raw, tag.scaling)),
        _ => None,
    };
    if configured == Some(best.candidate.value) {
        let _ = writeln!(
            done.outcome.text,
            "= {} already reads {} with order {}; nothing written",
            tag.path,
            best.candidate.value,
            tag.order.name()
        );
        done.outcome.json["already"] = json!(true);
        return;
    }
    let uri = source_uri(plan, &pair.request, best.candidate.order);
    let change = Edit::Set { file: tag.file.clone(), path: edit::path(&format!("{}.source", tag.path)), value: Value::Text(uri.clone()) };
    match edit::apply(files, &[change]) {
        Ok(changed) => {
            done.outcome.json["written"] = json!(changed.keys().collect::<Vec<_>>());
            done.said = format!("✅ {}: source is now {uri} ({})\n", tag.path, tag.file);
            done.changed = changed;
        }
        Err(report) => {
            done.outcome.json["status"] = json!("invalid");
            done.outcome.json["diagnostics"] = report.to_json()["diagnostics"].clone();
            done.outcome.text.push_str(&report.text());
            done.outcome.text.push_str("nothing written\n");
            done.outcome.ok = false;
        }
    }
}

fn refuse(done: &mut Done, status: &str, text: &str) {
    done.outcome.json["status"] = json!(status);
    done.outcome.text.push_str(text);
    done.outcome.ok = false;
}

fn answer(plan: &Plan, scan: &Scan, pair: Option<&Pair>) -> Outcome {
    let target = &plan.target;
    let mut text = String::new();
    let ranges: Vec<Json> = scan.ranges.iter().map(|r| range_json(&r.range, &r.cells, &mut text)).collect();
    if let Some((request, answer)) = &scan.at {
        let _ = write!(text, "{}/{}: ", request.table.name(), request.start);
        match (answer, pair) {
            (_, Some(pair)) => pair_text(plan, pair, &mut text),
            (Answer::Exception(code), None) => _ = writeln!(text, "exception {code}: {}", exception_meaning(*code)),
            (_, None) => text.push_str("no answer\n"),
        }
    }
    if scan.capped {
        let _ = writeln!(text, "⚠️  stopped at the cap of {} requests; addresses left are not scanned", scan.requests.len());
    }
    if let Some(why) = &scan.stopped {
        let _ = writeln!(
            text,
            "❌ stopped: {why}\n   hint: check {}, that the device answers unit {}, and that nothing else holds its only connection",
            match target.link {
                Link::Tcp { .. } => "the host and port",
                Link::RtuOverTcp { .. } => "the gateway's host and port and the baud and parity set in it",
                Link::Serial(_) => "baud, parity, and stop_bits, the A and B wires",
            },
            target.unit
        );
    }
    let json = json!({
        "status": if scan.stopped.is_some() { "stopped" } else { "ok" },
        "notice": target.notice(),
        "target": target_json(target),
        "requests": scan.requests.len(),
        "capped": scan.capped,
        "stopped": scan.stopped,
        "ranges": ranges,
        "pair": pair.map(|p| pair_json(plan, p)),
        "written": [],
    });
    Outcome { json, text, ok: scan.stopped.is_none() }
}

fn range_json(range: &Range, cells: &[(u16, Cell)], text: &mut String) -> Json {
    let _ = writeln!(text, "{} {}–{}", range.table.name(), range.first, range.last);
    let mut skipped: Option<(u16, u16)> = None;
    let mut out = Vec::with_capacity(cells.len());
    for (address, cell) in cells {
        if *cell != Cell::NotScanned {
            flush_skipped(&mut skipped, text);
        }
        let entry = match cell {
            Cell::Register(word) => {
                let _ = writeln!(text, "  {address:<6} {word:<6} 0x{word:04X}");
                json!({ "address": address, "value": word })
            }
            Cell::Bit(bit) => {
                let _ = writeln!(text, "  {address:<6} {bit}");
                json!({ "address": address, "value": bit })
            }
            Cell::Exception(code) => {
                let _ = writeln!(text, "  {address:<6} exception {code}: {}", exception_meaning(*code));
                json!({ "address": address, "exception": code, "meaning": exception_meaning(*code) })
            }
            Cell::NotScanned => {
                skipped = Some(skipped.map_or((*address, *address), |(first, _)| (first, *address)));
                json!({ "address": address, "not_scanned": true })
            }
        };
        out.push(entry);
    }
    flush_skipped(&mut skipped, text);
    json!({ "table": range.table.name(), "first": range.first, "last": range.last, "cells": out })
}

fn flush_skipped(skipped: &mut Option<(u16, u16)>, text: &mut String) {
    if let Some((first, last)) = skipped.take() {
        let _ = writeln!(text, "  {first}–{last} not scanned");
    }
}

fn pair_text(plan: &Plan, pair: &Pair, text: &mut String) {
    let words: Vec<String> = pair.words.iter().map(|w| format!("0x{w:04X}")).collect();
    let _ = writeln!(text, "{}", words.join(" "));
    if plan.tag.as_ref().is_some_and(|t| t.scaling.is_some()) {
        text.push_str("  values below are in engineering units, through the tag's scaling\n");
    }
    for r in &pair.ranked {
        let c = r.candidate;
        let mark = if r.matches { "  ✅ match" } else { "" };
        let _ = writeln!(text, "  {:<8} {}  {}{mark}", c.ty.name(), c.order.name(), shown(c.ty, c.value));
    }
    match (plan.expected, pair.best) {
        (Some(_), Some(best)) => {
            let _ = writeln!(text, "best: {} with order {} — as a tag:", best.candidate.ty.name(), best.candidate.order.name());
            pair.snippet.iter().flat_map(|s| s.lines()).for_each(|l| _ = writeln!(text, "  {l}"));
            match plan.target.link {
                Link::Tcp { port, .. } if plan.tag.is_none() && port != DEFAULT_PORT => {
                    let _ = writeln!(text, "  port {port} is not the default: name the device in config/connections.yaml");
                }
                _ => {}
            }
        }
        (Some(expected), None) => {
            let _ = writeln!(
                text,
                "no candidate lies within {}% or {MATCH_FLOOR} of {expected}\n   hint: check the value on the display, the address, and the \
                 table (holding or input)",
                MATCH_SHARE * 100.0
            );
        }
        (None, _) => text.push_str("   hint: add --expect VALUE (what the device's display shows) to rank these\n"),
    }
}

fn pair_json(plan: &Plan, pair: &Pair) -> Json {
    let candidate = |r: &Ranked| {
        let mut c = json!({ "type": r.candidate.ty.name(), "order": r.candidate.order.name(), "value": r.candidate.value });
        if plan.expected.is_some() {
            c["distance"] = json!(r.distance);
            c["match"] = json!(r.matches);
        }
        c
    };
    json!({
        "table": pair.request.table.name(),
        "address": pair.request.start,
        "registers": pair.words,
        "tag": plan.tag.as_ref().map(|t| t.path.to_string()),
        "expected": plan.expected,
        "candidates": pair.ranked.iter().map(candidate).collect::<Vec<_>>(),
        "best": pair.best.as_ref().map(candidate),
        "snippet": pair.snippet,
    })
}
