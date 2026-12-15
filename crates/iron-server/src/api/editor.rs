use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use iron_config::diag::Report;
use iron_config::mimic::MimicName;
use iron_config::{file_hash, validate, Files};
use iron_domain::auth::{Actor, Role};
use serde_json::{json, Value as JsonValue};
use tokio::sync::{oneshot, Mutex};

use super::{json as answer, read_object, refuse, replace, ws, Api, Applied, ApplyNow, ApplyRequest};

pub type EditFiles = fn(&Files, &[JsonValue]) -> Result<Files, Report>;

pub struct Editor {
    project: PathBuf,
    edit: EditFiles,
    apply: ApplyNow,
    writing: Mutex<()>,
}

impl Editor {
    #[must_use]
    pub fn new(project: &FsPath, edit: EditFiles, apply: ApplyNow) -> Editor {
        Editor { project: project.to_path_buf(), edit, apply, writing: Mutex::new(()) }
    }
}

type Answer = Result<JsonValue, Response>;

fn admitted<'a>(api: &'a Api, actor: &Actor) -> Result<&'a Editor, Response> {
    let editor =
        api.editor.as_ref().ok_or_else(|| refuse(StatusCode::NOT_FOUND, "not_found", "this server is not running under iron dev"))?;
    if actor.role.permits(Role::Engineer) {
        Ok(editor)
    } else {
        Err(refuse(StatusCode::FORBIDDEN, "role", "editing a mimic needs the engineer role"))
    }
}

fn with_diagnostics(status: StatusCode, code: &str, message: &str, report: &Report) -> Response {
    let mut body = answer::error(code, message);
    body["diagnostics"] = report.to_json()["diagnostics"].clone();
    (status, Json(body)).into_response()
}

fn unreadable(e: &std::io::Error) -> Response {
    refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", &format!("cannot read the project: {e}"))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, Response> + Send + 'static) -> Result<T, Response> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the request did not finish")))
}

fn respond(answered: Answer) -> Response {
    answered.map_or_else(|refused| refused, |body| Json(body).into_response())
}

pub async fn mimic(State(api): State<Arc<Api>>, Extension(actor): Extension<Actor>, Path(name): Path<String>) -> Response {
    let project = match admitted(&api, &actor) {
        Ok(editor) => editor.project.clone(),
        Err(refused) => return refused,
    };
    respond(blocking(move || read_mimic(&project, &name)).await)
}

fn read_mimic(project: &FsPath, name: &str) -> Answer {
    let unknown = || refuse(StatusCode::NOT_FOUND, "unknown_mimic", &format!("no mimic named '{name}'"));
    let mimic = MimicName::parse(name).ok_or_else(unknown)?;
    let files = iron_config::load(project).map_err(|e| unreadable(&e))?;
    let text = files.get(mimic.file()).ok_or_else(unknown)?;
    let mut report = validate(&files);
    report.diagnostics.retain(|d| d.location.file == mimic.file());
    if !report.is_valid() {
        let message = format!("{} does not validate; fix it in text, then open it again", mimic.file());
        return Err(with_diagnostics(StatusCode::UNPROCESSABLE_ENTITY, "invalid_mimic", &message, &report));
    }
    Ok(json!({ "name": mimic.as_str(), "text": text, "hash": file_hash(text) }))
}

pub const MAX_EDITS: usize = 256;

struct Request {
    mimic: MimicName,
    base: Option<String>,
    dry_run: bool,
    edits: Vec<JsonValue>,
}

fn request(body: &JsonValue) -> Result<Request, Response> {
    let bad = |message: &str| refuse(StatusCode::BAD_REQUEST, "bad_body", message);
    let file = body.get("file").and_then(JsonValue::as_str).ok_or_else(|| bad("give file: the one mimic the edits change"))?;
    let mimic = MimicName::of_file(file).ok_or_else(|| {
        refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_edit",
            &format!("'{file}' is not config/mimics/<name>.svg; only mimics are edited here"),
        )
    })?;
    let base = match body.get("base") {
        Some(JsonValue::Null) => None,
        Some(JsonValue::String(hash)) => Some(hash.clone()),
        _ => return Err(bad("give base: the file hash it was read with, or null for a file to create")),
    };
    let dry_run = match body.get("dry_run") {
        None => false,
        Some(flag) => flag.as_bool().ok_or_else(|| bad("dry_run is true or false"))?,
    };
    let edits = body.get("edits").and_then(JsonValue::as_array).ok_or_else(|| bad("give edits: a list of edit operations"))?;
    if edits.is_empty() || edits.len() > MAX_EDITS {
        return Err(bad(&format!("a request carries 1 to {MAX_EDITS} edits, not {}", edits.len())));
    }
    if edits.iter().any(|e| e.get("file").and_then(JsonValue::as_str) != Some(file)) {
        return Err(bad(&format!("every edit of a request changes its one file, {file}")));
    }
    Ok(Request { mimic, base, dry_run, edits: edits.clone() })
}

pub async fn edits(State(api): State<Arc<Api>>, Extension(actor): Extension<Actor>, body: axum::body::Body) -> Response {
    let editor = match admitted(&api, &actor) {
        Ok(editor) => editor,
        Err(refused) => return refused,
    };
    let body = match read_object(body).await {
        Ok(body) => body,
        Err(refused) => return refused,
    };
    let request = match request(&body) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    let _one_write_and_apply_at_a_time = if request.dry_run { None } else { Some(editor.writing.lock().await) };
    let file = request.mimic.file().to_string();
    let (project, edit) = (editor.project.clone(), editor.edit);
    let changed = match blocking(move || change(&project, edit, &request)).await {
        Ok(changed) => changed,
        Err(refused) => return refused,
    };
    let body = match changed {
        Changed::DryRun { hash } => json!({ "written": false, "hash": hash }),
        Changed::Written { text, hash } => {
            let applied = applied(&api, &editor.apply, file, text.clone()).await;
            json!({ "written": true, "hash": hash, "text": text, "applied": applied.name(), "served": applied.served() })
        }
    };
    Json(body).into_response()
}

async fn applied(api: &Api, apply: &ApplyNow, file: String, text: String) -> Applied {
    let (answer, applied) = oneshot::channel();
    let mut closing = api.closing.clone();
    tokio::select! {
        answered = async {
            apply.send(ApplyRequest { file, text, answer }).await.ok()?;
            applied.await.ok()
        } => answered.unwrap_or(Applied::NotApplied),
        _ = ws::closed(&mut closing) => Applied::Restarting,
    }
}

enum Changed {
    DryRun { hash: String },
    Written { text: String, hash: String },
}

fn stale(mimic: &MimicName, base: Option<&String>, now: Option<&String>) -> Response {
    let message = match (base, now) {
        (None, Some(_)) => format!("{} exists already; open it instead of creating it", mimic.file()),
        (Some(_), None) => format!("{} no longer exists; nothing was written", mimic.file()),
        _ => format!("{} changed since it was read; read it again, nothing was written", mimic.file()),
    };
    refuse(StatusCode::CONFLICT, "stale_file", &message)
}

fn change(project: &FsPath, edit: EditFiles, request: &Request) -> Result<Changed, Response> {
    let mimic = &request.mimic;
    let files = iron_config::load(project).map_err(|e| unreadable(&e))?;
    let before = files.get(mimic.file());
    let now = before.map(|text| file_hash(text));
    if now != request.base {
        return Err(stale(mimic, request.base.as_ref(), now.as_ref()));
    }
    let changed = edit(&files, &request.edits).map_err(|report| {
        with_diagnostics(StatusCode::UNPROCESSABLE_ENTITY, "invalid_edit", "the edits were refused; nothing was written", &report)
    })?;
    let text = match (changed.len(), changed.get(mimic.file())) {
        (1, Some(text)) => text,
        _ => {
            return Err(refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                &format!("the edits changed other files than {}", mimic.file()),
            ))
        }
    };
    let hash = file_hash(text);
    if request.dry_run {
        return Ok(Changed::DryRun { hash });
    }
    if before == Some(text) {
        return Ok(Changed::Written { text: text.clone(), hash });
    }
    replace::replace(project, mimic, text, request.base.as_deref()).map_err(|failure| match failure {
        replace::Failure::Stale(on_disk) => stale(mimic, request.base.as_ref(), on_disk.as_ref()),
        replace::Failure::Io(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", &format!("cannot write {}: {e}", mimic.file())),
    })?;
    Ok(Changed::Written { text: text.clone(), hash })
}
