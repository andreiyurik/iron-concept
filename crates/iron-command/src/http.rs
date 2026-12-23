use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Extension;
use axum::{Json, Router};
use iron_domain::auth::{Actor, Role};
use iron_domain::path::CommandPath;
use iron_domain::rule::{RulePath, Trigger};
use iron_domain::time::Millis;
use serde_json::{json, Value as JsonValue};

use crate::journal::{value_json, ManualChange};
use crate::request::{parse, parse_manual, ParseError};
use crate::service::{why_late, Commander, Definition, ManualError, SubmitError, Submitted, RECENT};

pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);

pub fn router(commander: Commander) -> Router {
    Router::new()
        .route("/api/v1/commands", get(list).post(submit))
        .route("/api/v1/commands/{id}", get(one))
        .route("/api/v1/requests/{request_id}", get(requested))
        .route("/api/v1/manual", post(manual))
        .with_state(commander)
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
}

fn rules_json(path: &CommandPath, d: &Definition, commander: &Commander) -> Vec<JsonValue> {
    d.rules
        .iter()
        .map(|r| {
            let rule = RulePath::new(path, &r.name);
            let t = TriggerFields::of(&r.def.trigger);
            json!({
                "rule": rule.to_string(),
                "when": t.when,
                "until": t.until,
                "at": t.at,
                "from": t.from,
                "to": t.to,
                "days": t.days,
                "on_delay_ms": r.def.on_delay.as_ms(),
                "off_delay_ms": r.def.off_delay.as_ms(),
                "value": value_json(Some(r.def.value)),
                "release": value_json(r.def.release),
                "manual": commander.held_by(&rule).is_some(),
            })
        })
        .collect()
}

#[derive(Default)]
struct TriggerFields {
    when: Option<String>,
    until: Option<String>,
    at: Option<String>,
    from: Option<String>,
    to: Option<String>,
    days: Option<Vec<&'static str>>,
}

impl TriggerFields {
    fn of(trigger: &Trigger) -> TriggerFields {
        match trigger {
            Trigger::Condition { when, until } => {
                TriggerFields { when: Some(when.text.clone()), until: until.as_ref().map(|u| u.text.clone()), ..TriggerFields::default() }
            }
            Trigger::At(at) => TriggerFields { at: Some(at.at.to_string()), days: Some(at.days.names()), ..TriggerFields::default() },
            Trigger::Window(w) => TriggerFields {
                from: Some(w.from.to_string()),
                to: Some(w.to.to_string()),
                days: Some(w.days.names()),
                ..TriggerFields::default()
            },
        }
    }
}

fn may_change_manual(caller: &Actor) -> bool {
    caller.role.permits(Role::Operator)
}

fn manual_json(changes: &[ManualChange]) -> Vec<JsonValue> {
    changes.iter().map(ManualChange::to_json).collect()
}

fn definition_json(path: &CommandPath, d: &Definition, caller: &Actor, commander: &Commander) -> JsonValue {
    let def = &d.def;
    json!({
        "command": path.as_str(),
        "type": def.ty.name(),
        "unit": d.unit,
        "description": d.description,
        "requires_role": def.requires_role.name(),
        "allowed": caller.role.permits(def.requires_role),
        "requires_confirm": def.requires_confirm,
        "cooldown_ms": def.cooldown.map(Millis::as_ms),
        "limits": def.limits.map(|(l, h)| [l, h]),
        "max_step": def.max_step,
        "feedback_tag": def.feedback_tag.as_ref().map(ToString::to_string),
        "feedback_timeout_ms": def.awaits_feedback().then_some(def.feedback_timeout.as_ms()),
        "feedback_tolerance": def.awaits_feedback().then(|| def.tolerance()),
        "ttl_ms": def.ttl.as_ms(),
        "protection": d.protection,
        "rules": rules_json(path, d, commander),
    })
}

async fn list(State(commander): State<Commander>, Extension(caller): Extension<Actor>) -> Response {
    let definitions: Vec<JsonValue> = commander.definitions().iter().map(|(p, d)| definition_json(p, d, &caller, &commander)).collect();
    match commander.recent(RECENT).await {
        Ok(entries) => {
            let attention: Vec<&str> = entries.iter().filter(|e| !e.corrections().is_empty()).map(|e| e.id.as_str()).collect();
            Json(json!({
                "enabled": true,
                "reason": null,
                "definitions": definitions,
                "commands": entries.iter().map(crate::journal::Entry::to_json).collect::<Vec<_>>(),
                "attention": attention,
                "manual": manual_json(&commander.in_manual()),
                "manual_allowed": may_change_manual(&caller),
            }))
            .into_response()
        }
        Err(message) => error(StatusCode::SERVICE_UNAVAILABLE, "journal", &message),
    }
}

async fn one(State(commander): State<Commander>, Path(id): Path<String>) -> Response {
    match commander.entry(&id).await {
        Ok(Some(entry)) => Json(json!({ "command": entry.to_json() })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "unknown_command_id", "no such command"),
        Err(message) => error(StatusCode::SERVICE_UNAVAILABLE, "journal", &message),
    }
}

async fn requested(State(commander): State<Commander>, Path(request_id): Path<String>) -> Response {
    match commander.requested(&request_id).await {
        Ok(Some(entry)) => Json(json!({ "command": entry.to_json() })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "unknown_request_id", "no command is journaled under this request_id"),
        Err(message) => error(StatusCode::SERVICE_UNAVAILABLE, "journal", &message),
    }
}

fn unsent(commander: &Commander, code: &str, message: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": { "code": code, "message": message }, "mark": commander.mark() }))).into_response()
}

fn json_body(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
}

async fn parsed<T>(headers: &HeaderMap, body: axum::body::Body, parse: fn(&[u8]) -> Result<T, ParseError>) -> Result<T, Response> {
    if !json_body(headers) {
        return Err(error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "a POST must carry Content-Type: application/json"));
    }
    let bytes = match tokio::time::timeout(BODY_READ_TIMEOUT, axum::body::to_bytes(body, MAX_BODY_BYTES)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "a request body is at most 64 KiB")),
        Err(_) => return Err(error(StatusCode::REQUEST_TIMEOUT, "timeout", "the request body did not arrive within 10 s")),
    };
    parse(&bytes).map_err(|e| error(StatusCode::BAD_REQUEST, e.code, &e.message))
}

async fn manual(
    State(commander): State<Commander>,
    Extension(caller): Extension<Actor>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    if !may_change_manual(&caller) {
        return error(StatusCode::CONFLICT, "role", "putting automation in manual or back needs the operator role");
    }
    let request = match parsed(&headers, body, parse_manual).await {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    match commander.change_manual(request, &caller).await {
        Ok(now) => Json(json!({ "manual": manual_json(&now) })).into_response(),
        Err(ManualError::UnknownScope) => error(
            StatusCode::NOT_FOUND,
            "unknown_scope",
            "no rule is declared under this scope; give a rule's path, or its command's or its area's",
        ),
        Err(ManualError::Late) => {
            error(StatusCode::CONFLICT, "late", &format!("nothing changed, because this request arrived late: {}", why_late()))
        }
        Err(ManualError::Journal(message)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "journal",
            &format!("nothing changed, because it could not be journaled first: {message}"),
        ),
    }
}

async fn submit(
    State(commander): State<Commander>,
    Extension(caller): Extension<Actor>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let request = match parsed(&headers, body, parse).await {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    match commander.submit(request, caller).await {
        Ok(Submitted::Issued(entry)) => (StatusCode::ACCEPTED, Json(json!({ "command": entry.to_json(), "duplicate": false, "mark": commander.mark() }))).into_response(),
        Ok(Submitted::Duplicate(entry)) => (StatusCode::OK, Json(json!({ "command": entry.to_json(), "duplicate": true }))).into_response(),
        Ok(Submitted::Refused { code, message, entry }) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": { "code": code, "message": message }, "command": entry.to_json() })),
        )
            .into_response(),
        Ok(Submitted::Unknown(entry)) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "code": "unknown_command", "message": format!("the command {} does not exist in the running configuration", entry.request.command) }, "command": entry.to_json() })),
        )
            .into_response(),
        Err(SubmitError::RequestReused(entry)) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": { "code": "request_id_reused", "message": "this request_id was already used for a different command or value; use a new request_id for a new command" }, "command": entry.to_json() })),
        )
            .into_response(),
        Err(SubmitError::Late) => unsent(&commander, "late", &format!("nothing was sent, because this request arrived late: {}", why_late())),
        Err(SubmitError::Superseded { restarted }) => {
            let what = if restarted { "the server restarted" } else { "this command was changed" };
            let message = format!("Nothing was sent: {what} since your screen last heard from the server. Look at the value and confirm again. If something must stop now, use the stop at the equipment.");
            unsent(&commander, "superseded", &message)
        }
        Err(SubmitError::OutcomeUnknown { request_id, id }) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": { "code": "outcome_unknown", "message": "the outcome is unknown: the command may have been sent, and its record cannot be read; check the equipment, and send this same request_id again to learn more, which never writes twice" }, "request_id": request_id, "id": id })),
        )
            .into_response(),
        Err(SubmitError::Journal(message)) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "journal",
            &format!("the command was not sent, because it could not be journaled first: {message}"),
        ),
        Err(SubmitError::Stopped) => error(StatusCode::SERVICE_UNAVAILABLE, "stopped", "the Command Service has stopped; this request sent nothing"),
    }
}
