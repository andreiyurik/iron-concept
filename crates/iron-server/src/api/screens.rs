use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use iron_config::dashboard::Dashboard;
use iron_config::mimic::Mimic;
use iron_config::Project;
use serde_json::{json, Value as JsonValue};

use super::{refuse, Api};

const SVG: &str = "image/svg+xml";

struct Screens {
    mimics: BTreeMap<String, Mimic>,
    dashboards: BTreeMap<String, Dashboard>,
}

impl Screens {
    fn of(project: &Project) -> Arc<Screens> {
        Arc::new(Screens { mimics: project.mimics.clone(), dashboards: project.dashboards.clone() })
    }
}

#[derive(Clone)]
pub struct ServedScreens(Arc<RwLock<Arc<Screens>>>);

impl ServedScreens {
    #[must_use]
    pub fn new(project: &Project) -> ServedScreens {
        ServedScreens(Arc::new(RwLock::new(Screens::of(project))))
    }

    pub fn replace(&self, project: &Project) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Screens::of(project);
    }

    fn now(&self) -> Arc<Screens> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

pub async fn dashboards(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    let screens = api.screens.now();
    let dashboards: Vec<JsonValue> =
        screens.dashboards.iter().map(|(name, d)| json!({ "name": name, "title": d.title, "widgets": d.widgets })).collect();
    Json(json!({ "dashboards": dashboards }))
}

pub async fn mimics(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    let mimics: Vec<JsonValue> =
        api.screens.now().mimics.iter().map(|(name, m)| json!({ "name": name, "title": m.title.as_deref().unwrap_or(name) })).collect();
    Json(json!({ "mimics": mimics }))
}

pub async fn mimic(State(api): State<Arc<Api>>, Path(name): Path<String>) -> Response {
    match api.screens.now().mimics.get(&name) {
        Some(mimic) => ([(CONTENT_TYPE, SVG)], mimic.svg.clone()).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "unknown_mimic", &format!("no mimic named '{name}'")),
    }
}
