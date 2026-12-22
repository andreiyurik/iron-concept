use iron_config::protocol::mqtt::{Address, Words};
use iron_domain::command::hold_value;
use iron_domain::{TagType, Value};
use serde_json::Value as Json;

const LOOKS_LIKE_JSON: [char; 2] = ['{', '['];
const ONLINE: [&str; 3] = ["online", "Online", "true"];
const OFFLINE: [&str; 3] = ["offline", "Offline", "false"];
const STATE: &str = "state";

fn field<'a>(mut json: &'a Json, path: &[String]) -> Result<&'a Json, String> {
    for key in path {
        let inner = match json {
            Json::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)),
            other => other.get(key),
        };
        json = inner.ok_or_else(|| format!("no `{key}` in the JSON"))?;
    }
    Ok(json)
}

fn text_of(address: &Address, payload: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(payload).map_err(|_| "not text")?.trim();
    if address.field.is_empty() {
        if text.starts_with(LOOKS_LIKE_JSON) {
            return Err("the payload is JSON; name the value with field=".to_string());
        }
        return Ok(text.to_string());
    }
    let json: Json = serde_json::from_str(text).map_err(|_| "not valid JSON")?;
    match field(&json, &address.field)? {
        Json::String(text) => Ok(text.trim().to_string()),
        scalar @ (Json::Bool(_) | Json::Number(_)) => Ok(scalar.to_string()),
        Json::Null => Err("the field is null".to_string()),
        Json::Array(_) | Json::Object(_) => Err("the field holds more than one value; name one inside it".to_string()),
    }
}

fn number(text: &str) -> Option<f64> {
    let written = text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'));
    text.parse().ok().filter(|n: &f64| written && n.is_finite())
}

fn words(address: &Address) -> (&str, &str) {
    address.words.as_ref().map_or(("true", "false"), |Words { yes, no }| (yes, no))
}

pub fn read(address: &Address, ty: TagType, payload: &[u8]) -> Result<Value, String> {
    let text = text_of(address, payload)?;
    let value = if ty == TagType::Bool {
        let (yes, no) = words(address);
        if text != yes && text != no {
            return Err(format!("neither `{yes}` nor `{no}`; name the two payloads with true= and false="));
        }
        Value::Bool(text == yes)
    } else {
        Value::Number(number(&text).ok_or("not a number")?)
    };
    hold_value(ty, value).map_err(|_| format!("does not fit in {}", ty.name()))
}

pub fn write(address: &Address, ty: TagType, value: Value) -> Option<String> {
    let (text, quoted) = match hold_value(ty, value).ok()? {
        Value::Bool(on) => {
            let (yes, no) = words(address);
            ((if on { yes } else { no }).to_string(), address.words.is_some())
        }
        Value::Number(n) if ty == TagType::Float32 => ((n as f32).to_string(), false),
        Value::Number(n) => (n.to_string(), false),
    };
    if address.field.is_empty() {
        return Some(text);
    }
    let scalar = if quoted { Json::from(text).to_string() } else { text };
    Some(address.field.iter().rev().fold(scalar, |inner, key| format!("{{{}:{inner}}}", Json::from(key.as_str()))))
}

pub fn online(payload: &[u8]) -> Option<bool> {
    let text = std::str::from_utf8(payload).ok()?.trim();
    let state = serde_json::from_str::<Json>(text).ok().and_then(|json| json.get(STATE)?.as_str().map(str::to_string));
    let word = state.as_deref().unwrap_or(text);
    if ONLINE.contains(&word) {
        return Some(true);
    }
    OFFLINE.contains(&word).then_some(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_testkit::repo::vector;

    fn value(json: &Json) -> Value {
        json.as_bool().map_or_else(|| Value::Number(json.as_f64().unwrap()), Value::Bool)
    }

    fn address(case: &Json) -> (Address, TagType) {
        let address = iron_config::protocol::mqtt::parse(case["address"].as_str().unwrap()).unwrap();
        (address, TagType::parse(case["type"].as_str().unwrap()).unwrap())
    }

    #[test]
    fn req_drv_068_payloads_are_read_as_the_vectors_say_and_never_guessed() {
        for case in vector("mqtt.yaml")["payloads"].as_array().unwrap() {
            let (address, ty) = address(case);
            let read = read(&address, ty, case["payload"].as_str().unwrap().as_bytes());
            let expected = Some(&case["value"]).filter(|v| !v.is_null()).map(value);
            assert_eq!(read.as_ref().ok().copied(), expected, "{case}: {read:?}");
        }
        let (plain, _) = address(&serde_json::json!({"address": "mqtt://b/t", "type": "bool"}));
        assert!(read(&plain, TagType::Int16, &[0xff, 0xfe]).is_err());
    }

    #[test]
    fn req_drv_071_a_command_publishes_the_payload_the_vectors_say() {
        for case in vector("mqtt.yaml")["commands"].as_array().unwrap() {
            let (address, ty) = address(case);
            assert_eq!(write(&address, ty, value(&case["value"])).as_deref(), case["payload"].as_str(), "{case}");
        }
    }

    #[test]
    fn req_drv_069_availability_is_a_closed_list_of_words() {
        for case in vector("mqtt.yaml")["availability"].as_array().unwrap() {
            assert_eq!(online(case["payload"].as_str().unwrap().as_bytes()), case["online"].as_bool(), "{case}");
        }
    }
}
