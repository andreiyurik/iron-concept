use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use iron_config::mimic::Mimic;
use serde_json::{json, Value as JsonValue};

use super::{refuse, Api};

const SVG: &str = "image/svg+xml";

pub type Mimics = BTreeMap<String, Mimic>;

#[derive(Clone)]
pub struct ServedMimics(Arc<RwLock<Arc<Mimics>>>);

impl ServedMimics {
    #[must_use]
    pub fn new(mimics: Mimics) -> ServedMimics {
        ServedMimics(Arc::new(RwLock::new(Arc::new(mimics))))
    }

    pub fn replace(&self, mimics: Mimics) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(mimics);
    }

    fn now(&self) -> Arc<Mimics> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

pub async fn list(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    let mimics: Vec<JsonValue> =
        api.mimics.now().iter().map(|(name, m)| json!({ "name": name, "title": m.title.as_deref().unwrap_or(name) })).collect();
    Json(json!({ "mimics": mimics }))
}

pub async fn one(State(api): State<Arc<Api>>, Path(name): Path<String>) -> Response {
    match api.mimics.now().get(&name) {
        Some(mimic) => ([(CONTENT_TYPE, SVG)], mimic.svg.clone()).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "unknown_mimic", &format!("no mimic named '{name}'")),
    }
}
