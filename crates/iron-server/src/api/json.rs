use iron_config::model::{Project, Tag};
use iron_domain::history::{Bucket, Item, Stored};
use iron_domain::path::{AreaName, TagPath};
use iron_domain::{Quality, TagType, Value};
use serde_json::{json, Value as Json};

use crate::engine::TagState;
use crate::journal::AlarmView;
use crate::subscribe::{Delivered, Update};

pub fn quality(q: Quality) -> &'static str {
    match q {
        Quality::Good => "GOOD",
        Quality::Uncertain => "UNCERTAIN",
        Quality::Bad => "BAD",
    }
}

fn type_name(ty: TagType) -> &'static str {
    match ty {
        TagType::Bool => "bool",
        TagType::Int16 => "int16",
        TagType::Int32 => "int32",
        TagType::Uint16 => "uint16",
        TagType::Uint32 => "uint32",
        TagType::Float32 => "float32",
        TagType::Float64 => "float64",
    }
}

fn value(v: Option<Value>) -> Json {
    match v {
        Some(Value::Number(n)) => json!(n),
        Some(Value::Bool(b)) => json!(b),
        None => Json::Null,
    }
}

pub fn state(s: Option<&TagState>) -> Json {
    s.map_or(
        Json::Null,
        |s| json!({ "value": value(s.value), "quality": quality(s.quality), "ts": s.ts.epoch_ms(), "clock_suspect": s.clock_suspect }),
    )
}

fn tag(path: &TagPath, tag: &Tag) -> Json {
    let alarms: Vec<Json> =
        tag.alarm_info.iter().map(|(name, info)| json!({ "name": name, "priority": info.priority, "message": info.message })).collect();
    json!({
        "path": path.as_str(),
        "area": path.area().as_str(),
        "type": type_name(tag.ty),
        "unit": tag.unit,
        "description": tag.description,
        "range": tag.range.map(|(lo, hi)| json!([lo, hi])),
        "origin": if tag.derived.is_some() { "derived" } else { "source" },
        "alarms": alarms,
    })
}

pub fn tags(site: &str, project: &Project) -> Json {
    let tags: Vec<Json> = project.tags.iter().map(|(path, t)| tag(path, t)).collect();
    json!({ "site": site, "tags": tags })
}

pub fn alarm(view: &AlarmView) -> Json {
    let s = &view.state;
    json!({
        "tag": view.tag.as_str(),
        "alarm": view.alarm,
        "priority": view.info.priority,
        "message": view.info.message,
        "cause": view.info.cause,
        "consequence": view.info.consequence,
        "operator_action": view.info.operator_action,
        "state": view.lifecycle().name(),
        "active": s.active,
        "unacknowledged": s.unacknowledged,
        "shelved_until": s.shelved_until.map(|t| t.epoch_ms()),
        "out_of_service": s.out_of_service,
        "suppressed": s.suppressed,
        "annunciated": s.annunciated(),
    })
}

fn stored(sample: &Stored, carried: bool) -> Json {
    json!({
        "kind": "value",
        "ts": sample.ts.epoch_ms(),
        "value": sample.value,
        "quality": quality(sample.quality),
        "clock_suspect": sample.clock_suspect,
        "carried": carried,
    })
}

pub fn item(item: &Item) -> Json {
    match item {
        Item::Value { sample, carried } => stored(sample, *carried),
        Item::Gap(lost) => json!({ "kind": "gap", "from": lost.from.epoch_ms(), "to": lost.to.epoch_ms() }),
        Item::Lapsed(ts) => json!({ "kind": "lapse", "ts": ts.epoch_ms() }),
    }
}

pub fn bucket(b: &Bucket) -> Json {
    json!({
        "start": b.start.epoch_ms(),
        "covered": b.covered.as_ms(),
        "avg": b.avg,
        "min": b.min,
        "max": b.max,
        "last": b.last,
        "count": b.count,
        "quality": quality(b.quality),
    })
}

pub fn update(delivered: &Delivered) -> Json {
    let coalesced = delivered.coalesced;
    match &delivered.update {
        Update::Tag { tag, state: s } => json!({ "type": "tag", "tag": tag.as_str(), "state": state(Some(s)), "coalesced": coalesced }),
        Update::Unknown { tag } => json!({ "type": "unknown", "tag": tag.as_str(), "coalesced": coalesced }),
        Update::Alarm(view) => json!({ "type": "alarm", "alarm": alarm(view), "coalesced": coalesced }),
        Update::Flood { area, in_flood } => {
            json!({ "type": "flood", "area": area.as_str(), "in_flood": in_flood, "coalesced": coalesced })
        }
    }
}

pub fn areas(areas: &[AreaName]) -> Json {
    json!(areas.iter().map(AreaName::as_str).collect::<Vec<_>>())
}

pub fn error(code: &str, message: &str) -> Json {
    json!({ "error": { "code": code, "message": message } })
}
