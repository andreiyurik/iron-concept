use iron_domain::Value;
use serde_json::{Map, Value as JsonValue};

use crate::journal::MAX_COMMAND_NAME;

pub const MAX_REQUEST_ID: usize = 64;
pub const FIELDS: [&str; 4] = ["command", "value", "request_id", "confirmed"];

#[derive(Debug, Clone, PartialEq)]
pub struct SubmitRequest {
    pub command: String,
    pub value: Value,
    pub request_id: String,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
}

fn bad(message: impl Into<String>) -> ParseError {
    ParseError { code: "bad_body", message: message.into() }
}

fn request_id_valid(id: &str) -> bool {
    (1..=MAX_REQUEST_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn field<'a>(body: &'a Map<String, JsonValue>, key: &str) -> Option<&'a JsonValue> {
    body.get(key)
}

pub fn parse(bytes: &[u8]) -> Result<SubmitRequest, ParseError> {
    let body: Map<String, JsonValue> = match serde_json::from_slice(bytes) {
        Ok(JsonValue::Object(map)) => map,
        _ => return Err(bad("the body must be a JSON object: {\"command\", \"value\", \"request_id\", \"confirmed\"}")),
    };
    if let Some(unknown) = body.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(bad(format!("unknown field '{}'; the fields are {}", unknown.chars().take(64).collect::<String>(), FIELDS.join(", "))));
    }
    let command = match field(&body, "command") {
        Some(JsonValue::String(c)) if (1..=MAX_COMMAND_NAME).contains(&c.len()) => c.clone(),
        _ => return Err(bad(format!("give `command` as the command's path, a string of 1 to {MAX_COMMAND_NAME} bytes"))),
    };
    let value = match field(&body, "value") {
        Some(JsonValue::Bool(b)) => Value::Bool(*b),
        Some(JsonValue::Number(n)) => match n.as_f64().filter(|f| f.is_finite()) {
            Some(f) => Value::Number(f),
            None => return Err(bad("`value` must be a finite number or a boolean")),
        },
        _ => return Err(bad("give `value` as a number or a boolean")),
    };
    let request_id = match field(&body, "request_id") {
        Some(JsonValue::String(id)) if request_id_valid(id) => id.clone(),
        _ => {
            return Err(ParseError {
                code: "request_id",
                message: format!(
                    "give `request_id`: a key of 1 to {MAX_REQUEST_ID} letters, digits, '-' or '_' that is new for every command you mean to send; sending the same key again returns the first command instead of writing twice"
                ),
            })
        }
    };
    let confirmed = match field(&body, "confirmed") {
        None => false,
        Some(JsonValue::Bool(b)) => *b,
        Some(_) => return Err(bad("`confirmed` must be true or false")),
    };
    Ok(SubmitRequest { command, value, request_id, confirmed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_api_016_a_well_formed_request_parses() {
        let parsed = parse(br#"{"command":"site.vent_setpoint","value":40,"request_id":"r-1","confirmed":true}"#).unwrap();
        assert_eq!(
            parsed,
            SubmitRequest { command: "site.vent_setpoint".into(), value: Value::Number(40.0), request_id: "r-1".into(), confirmed: true }
        );
        let bool_value = parse(br#"{"command":"a.b","value":true,"request_id":"x"}"#).unwrap();
        assert_eq!((bool_value.value, bool_value.confirmed), (Value::Bool(true), false));
    }

    #[test]
    fn req_api_016_a_number_is_the_nearest_double_to_what_was_sent() {
        let sent = "4055555575555555555555555555555555001";
        let parsed = parse(format!(r#"{{"command":"a.b","value":{sent},"request_id":"x"}}"#).as_bytes()).unwrap();
        assert_eq!(parsed.value, Value::Number(sent.parse::<f64>().unwrap()));
    }

    #[test]
    fn req_api_016_anything_else_is_refused_with_a_reason() {
        let refused = |body: &str| parse(body.as_bytes()).unwrap_err().code;
        assert_eq!(refused("[]"), "bad_body");
        assert_eq!(refused("not json"), "bad_body");
        assert_eq!(refused(r#"{"command":"a.b","value":1,"request_id":"x","extra":1}"#), "bad_body");
        assert_eq!(refused(r#"{"command":"","value":1,"request_id":"x"}"#), "bad_body");
        assert_eq!(refused(r#"{"command":"a.b","value":"40","request_id":"x"}"#), "bad_body");
        assert_eq!(refused(r#"{"command":"a.b","value":null,"request_id":"x"}"#), "bad_body");
        assert_eq!(refused(r#"{"command":"a.b","value":1,"request_id":"x","confirmed":"yes"}"#), "bad_body");
        assert_eq!(refused(r#"{"command":"a.b","value":1}"#), "request_id");
        assert_eq!(refused(r#"{"command":"a.b","value":1,"request_id":"has space"}"#), "request_id");
        assert_eq!(refused(&format!(r#"{{"command":"a.b","value":1,"request_id":"{}"}}"#, "x".repeat(65))), "request_id");
        assert_eq!(refused(r#"{"command":"a.b","value":1e400,"request_id":"x"}"#), "bad_body");
    }
}
