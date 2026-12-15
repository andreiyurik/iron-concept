use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use iron_config::diag::Report;
use serde_json::{json, Value as JsonValue};
use tokio::sync::{mpsc, oneshot, watch};

use super::{refuse, Api};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Invalid(Report),
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub generation: u64,
    pub config: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    InPlace(Served),
    Unchanged(Served),
    Superseded,
    NotApplied,
    Restarting,
}

impl Applied {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Applied::InPlace(_) => "in_place",
            Applied::Unchanged(_) => "unchanged",
            Applied::Superseded => "superseded",
            Applied::NotApplied => "not_applied",
            Applied::Restarting => "restarting",
        }
    }

    #[must_use]
    pub fn served(&self) -> JsonValue {
        match self {
            Applied::InPlace(served) | Applied::Unchanged(served) => json!({ "generation": served.generation, "config": served.config }),
            Applied::Superseded | Applied::NotApplied | Applied::Restarting => JsonValue::Null,
        }
    }
}

#[derive(Debug)]
pub struct ApplyRequest {
    pub file: String,
    pub text: String,
    pub answer: oneshot::Sender<Applied>,
}

pub type ApplyNow = mpsc::Sender<ApplyRequest>;

#[derive(Debug, Clone)]
pub struct DevLink {
    pub status: watch::Receiver<DevState>,
    pub apply: ApplyNow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevState {
    pub generation: u64,
    pub config: String,
    pub problem: Option<Problem>,
}

impl DevState {
    #[must_use]
    pub fn applied(generation: u64, config: &str) -> DevState {
        DevState { generation, config: config.to_string(), problem: None }
    }

    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let (status, diagnostics, message) = match &self.problem {
            None => ("ok", JsonValue::Array(Vec::new()), JsonValue::Null),
            Some(Problem::Invalid(report)) => ("invalid", report.to_json()["diagnostics"].clone(), JsonValue::Null),
            Some(Problem::Refused(message)) => ("refused", JsonValue::Array(Vec::new()), json!(message)),
        };
        json!({
            "generation": self.generation,
            "config": self.config,
            "status": status,
            "diagnostics": diagnostics,
            "message": message,
        })
    }

    #[must_use]
    pub fn message(&self) -> JsonValue {
        let mut message = self.to_json();
        message["type"] = json!("dev");
        message
    }
}

pub async fn state(State(api): State<Arc<Api>>) -> Response {
    match &api.dev {
        Some(dev) => Json(dev.borrow().to_json()).into_response(),
        None => refuse(StatusCode::NOT_FOUND, "not_found", "this server is not running under iron dev"),
    }
}
