use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value as JsonValue};

use super::{refuse, Api};

const SVG: &str = "image/svg+xml";

pub async fn list(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    let mimics: Vec<JsonValue> =
        api.project.mimics.iter().map(|(name, m)| json!({ "name": name, "title": m.title.as_deref().unwrap_or(name) })).collect();
    Json(json!({ "mimics": mimics }))
}

pub async fn one(State(api): State<Arc<Api>>, Path(name): Path<String>) -> Response {
    match api.project.mimics.get(&name) {
        Some(mimic) => ([(CONTENT_TYPE, SVG)], mimic.svg.clone()).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "unknown_mimic", &format!("no mimic named '{name}'")),
    }
}
