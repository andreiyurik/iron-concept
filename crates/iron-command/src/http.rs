use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use iron_domain::alarm_state::Role;
use iron_domain::path::CommandPath;
use iron_domain::time::Millis;
use iron_domain::TagType;
use serde_json::{json, Value as JsonValue};

use crate::request::parse;
use crate::service::{Commander, Definition, SubmitError, Submitted, RECENT};

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub const DISABLED: &str = "commands are refused: there is no authentication yet, so this server writes to no device. Commands run under `iron server --sim` and `iron dev`, where the simulator stands in for the devices";

#[derive(Clone)]
pub struct Endpoint {
    commander: Option<Commander>,
    definitions: Arc<BTreeMap<CommandPath, Definition>>,
}

impl Endpoint {
    #[must_use]
    pub fn enabled(commander: Commander) -> Endpoint {
        let definitions = Arc::new(commander.definitions().clone());
        Endpoint { commander: Some(commander), definitions }
    }

    #[must_use]
    pub fn disabled(definitions: BTreeMap<CommandPath, Definition>) -> Endpoint {
        Endpoint { commander: None, definitions: Arc::new(definitions) }
    }
}

pub fn router(endpoint: Endpoint) -> Router {
    Router::new().route("/api/v1/commands", get(list).post(submit)).route("/api/v1/commands/{id}", get(one)).with_state(endpoint)
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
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

fn definition_json(path: &CommandPath, d: &Definition) -> JsonValue {
    let def = &d.def;
    json!({
        "command": path.as_str(),
        "type": type_name(def.ty),
        "unit": d.unit,
        "description": d.description,
        "requires_role": def.requires_role.name(),
        "allowed": Role::Operator >= def.requires_role,
        "requires_confirm": def.requires_confirm,
        "cooldown_ms": def.cooldown.map(Millis::as_ms),
        "limits": def.limits.map(|(l, h)| [l, h]),
        "max_step": def.max_step,
        "feedback_tag": def.feedback_tag.as_ref().map(ToString::to_string),
        "feedback_timeout_ms": def.awaits_feedback().then_some(def.feedback_timeout.as_ms()),
        "feedback_tolerance": def.awaits_feedback().then(|| def.tolerance()),
        "ttl_ms": def.ttl.as_ms(),
    })
}

async fn list(State(endpoint): State<Endpoint>) -> Response {
    let definitions: Vec<JsonValue> = endpoint.definitions.iter().map(|(p, d)| definition_json(p, d)).collect();
    let Some(commander) = &endpoint.commander else {
        return Json(json!({ "enabled": false, "reason": DISABLED, "definitions": definitions, "commands": [], "attention": [] }))
            .into_response();
    };
    match commander.recent(RECENT).await {
        Ok(entries) => {
            let attention: Vec<&str> = entries.iter().filter(|e| !e.corrections().is_empty()).map(|e| e.id.as_str()).collect();
            Json(json!({
                "enabled": true,
                "reason": null,
                "definitions": definitions,
                "commands": entries.iter().map(crate::journal::Entry::to_json).collect::<Vec<_>>(),
                "attention": attention,
            }))
            .into_response()
        }
        Err(message) => error(StatusCode::SERVICE_UNAVAILABLE, "journal", &message),
    }
}

async fn one(State(endpoint): State<Endpoint>, Path(id): Path<String>) -> Response {
    let Some(commander) = &endpoint.commander else { return error(StatusCode::NOT_FOUND, "unknown_command_id", "no such command") };
    match commander.entry(&id).await {
        Ok(Some(entry)) => Json(json!({ "command": entry.to_json() })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "unknown_command_id", "no such command"),
        Err(message) => error(StatusCode::SERVICE_UNAVAILABLE, "journal", &message),
    }
}

fn json_body(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
}

async fn submit(State(endpoint): State<Endpoint>, headers: HeaderMap, body: axum::body::Body) -> Response {
    let Some(commander) = &endpoint.commander else { return error(StatusCode::FORBIDDEN, "commands_disabled", DISABLED) };
    if !json_body(&headers) {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "a POST must carry Content-Type: application/json");
    }
    let bytes = match tokio::time::timeout(BODY_READ_TIMEOUT, axum::body::to_bytes(body, MAX_BODY_BYTES)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return error(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "a command request is at most 64 KiB"),
        Err(_) => return error(StatusCode::REQUEST_TIMEOUT, "timeout", "the request body did not arrive within 10 s"),
    };
    let request = match parse(&bytes) {
        Ok(request) => request,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.code, &e.message),
    };
    match commander.submit(request).await {
        Ok(Submitted::Issued(entry)) => (StatusCode::ACCEPTED, Json(json!({ "command": entry.to_json(), "duplicate": false }))).into_response(),
        Ok(Submitted::Duplicate(entry)) => (StatusCode::OK, Json(json!({ "command": entry.to_json(), "duplicate": true }))).into_response(),
        Ok(Submitted::Refused { code, message, entry }) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": { "code": code, "message": message }, "command": entry.to_json() })),
        )
            .into_response(),
        Ok(Submitted::Unknown(entry)) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "code": "unknown_command", "message": format!("no command '{}' is declared in config/commands/", entry.request.command) }, "command": entry.to_json() })),
        )
            .into_response(),
        Err(SubmitError::RequestReused(entry)) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": { "code": "request_id_reused", "message": "this request_id was already used for a different command or value; use a new request_id for a new command" }, "command": entry.to_json() })),
        )
            .into_response(),
        Err(SubmitError::Journal(message)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "journal",
            &format!("the command was not sent, because it could not be journaled first: {message}"),
        ),
        Err(SubmitError::Stopped) => error(StatusCode::SERVICE_UNAVAILABLE, "stopped", "the Command Service has stopped; nothing was sent"),
    }
}
