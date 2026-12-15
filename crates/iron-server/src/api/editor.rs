use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use iron_config::diag::Report;
use iron_config::mimic::{self, MimicName};
use iron_config::{file_hash, validate, Files};
use iron_domain::auth::{Actor, Role};
use serde_json::{json, Value as JsonValue};
use tokio::sync::Mutex;

use super::{json as answer, read_object, refuse, Api};

pub type EditFiles = fn(&Files, &[JsonValue]) -> Result<Files, Report>;

pub struct Editor {
    project: PathBuf,
    edit: EditFiles,
    writing: Mutex<()>,
}

impl Editor {
    #[must_use]
    pub fn new(project: &FsPath, edit: EditFiles) -> Editor {
        Editor { project: project.to_path_buf(), edit, writing: Mutex::new(()) }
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

async fn blocking(work: impl FnOnce() -> Answer + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(body)) => Json(body).into_response(),
        Ok(Err(refused)) => refused,
        Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the request did not finish"),
    }
}

pub async fn mimic(State(api): State<Arc<Api>>, Extension(actor): Extension<Actor>, Path(name): Path<String>) -> Response {
    let project = match admitted(&api, &actor) {
        Ok(editor) => editor.project.clone(),
        Err(refused) => return refused,
    };
    blocking(move || read_mimic(&project, &name)).await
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

struct Request {
    bases: BTreeMap<MimicName, Option<String>>,
    dry_run: bool,
    edits: Vec<JsonValue>,
}

fn request(body: &JsonValue) -> Result<Request, Response> {
    let invalid = |message: &str| refuse(StatusCode::UNPROCESSABLE_ENTITY, "invalid_edit", message);
    let bad = |message: &str| refuse(StatusCode::BAD_REQUEST, "bad_body", message);
    let edits = body.get("edits").and_then(JsonValue::as_array).ok_or_else(|| bad("give edits: a list of edit operations"))?;
    let dry_run = match body.get("dry_run") {
        None => false,
        Some(flag) => flag.as_bool().ok_or_else(|| bad("dry_run is true or false"))?,
    };
    let given =
        body.get("bases").and_then(JsonValue::as_object).ok_or_else(|| bad("give bases: {file: hash, or null for a file to create}"))?;
    let mut bases = BTreeMap::new();
    for (file, base) in given {
        let mimic = MimicName::of_file(file)
            .ok_or_else(|| invalid(&format!("'{file}' is not config/mimics/<name>.svg; only mimics are edited here")))?;
        let base = match base {
            JsonValue::Null => None,
            JsonValue::String(hash) => Some(hash.clone()),
            _ => return Err(bad("a base is the file hash, or null for a file to create")),
        };
        bases.insert(mimic, base);
    }
    let touched: BTreeSet<MimicName> =
        edits.iter().filter_map(|e| e.get("file").and_then(JsonValue::as_str)).filter_map(MimicName::of_file).collect();
    if let Some(missing) = touched.iter().find(|m| !bases.contains_key(*m)) {
        return Err(invalid(&format!("give a base for {}: the hash it was read with, or null to create it", missing.file())));
    }
    Ok(Request { bases, dry_run, edits: edits.clone() })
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
    let _one_at_a_time = editor.writing.lock().await;
    let (project, edit) = (editor.project.clone(), editor.edit);
    blocking(move || change(&project, edit, &request)).await
}

fn change(project: &FsPath, edit: EditFiles, request: &Request) -> Answer {
    let files = iron_config::load(project).map_err(|e| unreadable(&e))?;
    for (mimic, base) in &request.bases {
        let now = files.get(mimic.file()).map(|text| file_hash(text));
        if now != *base {
            let message = match (base, now) {
                (None, Some(_)) => format!("{} exists already; open it instead of creating it", mimic.file()),
                (Some(_), None) => format!("{} no longer exists; nothing was written", mimic.file()),
                _ => format!("{} changed since it was read; read it again, nothing was written", mimic.file()),
            };
            return Err(refuse(StatusCode::CONFLICT, "stale_file", &message));
        }
    }
    let changed = edit(&files, &request.edits).map_err(|report| {
        with_diagnostics(StatusCode::UNPROCESSABLE_ENTITY, "invalid_edit", "the edits were refused; nothing was written", &report)
    })?;
    let mut written = Vec::new();
    for (file, text) in &changed {
        let mimic = MimicName::of_file(file).filter(|m| request.bases.contains_key(m));
        let mimic = mimic.ok_or_else(|| {
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", &format!("an edit changed {file}, which it did not name"))
        })?;
        written.push((mimic, text));
    }
    if !request.dry_run {
        let differ: Vec<(MimicName, &String)> = written.iter().filter(|(m, text)| files.get(m.file()) != Some(*text)).cloned().collect();
        replace(project, &differ)
            .map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, "internal", &format!("cannot write the edited files: {e}")))?;
    }
    let hashes: serde_json::Map<String, JsonValue> =
        written.iter().map(|(m, text)| (m.file().to_string(), json!(file_hash(text)))).collect();
    Ok(json!({ "written": !request.dry_run, "hashes": hashes }))
}

fn replace(project: &FsPath, written: &[(MimicName, &String)]) -> std::io::Result<()> {
    let dir = project.join(mimic::DIR);
    std::fs::create_dir_all(&dir)?;
    let staged: Vec<(PathBuf, PathBuf)> = written
        .iter()
        .map(|(mimic, _)| {
            (dir.join(format!(".{}.svg.{}.tmp", mimic.as_str(), std::process::id())), dir.join(format!("{}.svg", mimic.as_str())))
        })
        .collect();
    let stage = || -> std::io::Result<()> {
        for ((temporary, _), (_, text)) in staged.iter().zip(written) {
            let mut file = std::fs::File::create(temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        staged.iter().try_for_each(|(temporary, target)| std::fs::rename(temporary, target))
    };
    let done = stage();
    if done.is_err() {
        for (temporary, _) in &staged {
            let _ = std::fs::remove_file(temporary);
        }
    }
    done
}
