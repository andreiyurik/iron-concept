mod assets;
mod dev;
mod editor;
mod json;
mod replace;
mod screens;
mod serve;
mod session;
mod ws;

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST, ORIGIN, UPGRADE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use iron_config::model::Project;
use iron_domain::alarm_state::Action;
use iron_domain::auth::Actor;
use iron_domain::history::Width;
use iron_domain::path::TagPath;
use iron_domain::time::{Millis, Timestamp};
use iron_historian::Storage;
use iron_transport::Clock;
use serde_json::{json, Value as JsonValue};
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::{mpsc, watch, Semaphore};

use crate::intake::Server;
use crate::journal::ActError;

pub use assets::has_ui;
pub use dev::{Applied, ApplyNow, ApplyRequest, DevLink, DevState, Problem, Served};
pub use editor::{EditFiles, Editor, MAX_EDITS};
pub use screens::ServedScreens;
pub use serve::{Peer, CLOSE_GRACE, HEADER_READ_TIMEOUT, MAX_CONNECTIONS};
pub use session::{Access, MAX_HASHING, SESSION_CHECK};
pub use ws::{GOING_AWAY, MAX_MESSAGE_BYTES, MAX_SOCKETS, SERVICE_RESTART, SESSION_ENDED};

pub const API_VERSION: u32 = 1;
pub const MAX_RAW_RANGE_MS: i64 = 86_400_000;
pub const MAX_BUCKETS: i64 = 10_000;
pub const SEND_BUFFER_BYTES: u32 = 64 * 1024;
pub const BODY_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const LISTEN_BACKLOG: u32 = 1024;

pub type History = Arc<Mutex<Box<dyn Storage + Send>>>;

pub struct Api {
    pub server: Arc<Server>,
    pub project: Arc<Project>,
    pub site: String,
    pub simulation: bool,
    pub history: History,
    pub access: Access,
    pub clock: Arc<dyn Clock>,
    pub port: u16,
    pub dev: Option<watch::Receiver<DevState>>,
    screens: ServedScreens,
    editor: Option<Editor>,
    closing: watch::Receiver<Option<u16>>,
    live: mpsc::Sender<()>,
    sockets: Arc<Semaphore>,
}

pub struct Closer {
    closing: watch::Sender<Option<u16>>,
    live: mpsc::Receiver<()>,
}

impl Closer {
    pub fn close(&self) {
        self.close_with(ws::GOING_AWAY);
    }

    pub fn close_with(&self, code: u16) {
        self.closing.send_if_modified(|closing| {
            let first = closing.is_none();
            if first {
                *closing = Some(code);
            }
            first
        });
    }

    pub async fn closed(mut self) {
        self.close();
        while self.live.recv().await.is_some() {}
    }
}

impl Api {
    #[must_use]
    pub fn new(
        server: Arc<Server>,
        mut project: Project,
        site: &str,
        history: History,
        access: Access,
        clock: Arc<dyn Clock>,
        port: u16,
    ) -> (Api, Closer) {
        let (closing_tx, closing) = watch::channel(None);
        let (live, live_rx) = mpsc::channel(1);
        let sockets = Arc::new(Semaphore::new(MAX_SOCKETS));
        let screens = ServedScreens::new(&project);
        project.mimics.clear();
        project.dashboards.clear();
        let api = Api {
            server,
            project: Arc::new(project),
            site: site.to_string(),
            simulation: false,
            history,
            access,
            clock,
            port,
            dev: None,
            screens,
            editor: None,
            closing,
            live,
            sockets,
        };
        (api, Closer { closing: closing_tx, live: live_rx })
    }

    #[must_use]
    pub fn with_dev(self, dev: Option<watch::Receiver<DevState>>, editor: Option<Editor>) -> Api {
        Api { dev, editor, ..self }
    }

    #[must_use]
    pub fn simulated(self, simulation: bool) -> Api {
        Api { simulation, ..self }
    }

    #[must_use]
    pub fn served_screens(&self) -> ServedScreens {
        self.screens.clone()
    }

    fn knows(&self, tag: &str) -> bool {
        self.project.tags.contains_key(tag)
            || (TagPath::parse(tag).is_ok_and(|t| t.is_system()) && self.server.engine().last_received(tag).is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenError {
    pub address: SocketAddr,
    pub message: String,
}

impl fmt::Display for ListenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot listen on {}: {}", self.address, self.message)
    }
}

impl std::error::Error for ListenError {}

pub async fn listen(address: SocketAddr) -> Result<TcpListener, ListenError> {
    let bind = |e: std::io::Error| ListenError { address, message: e.to_string() };
    let socket = if address.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }.map_err(bind)?;
    socket.set_reuseaddr(true).map_err(bind)?;
    socket.set_send_buffer_size(SEND_BUFFER_BYTES).map_err(bind)?;
    socket.bind(address).map_err(bind)?;
    socket.listen(LISTEN_BACKLOG).map_err(bind)
}

pub fn router(api: Arc<Api>) -> Router {
    router_with(api, Router::new())
}

pub fn router_with(api: Arc<Api>, beside: Router) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/login", post(session::login))
        .route("/api/v1/logout", post(session::logout))
        .route("/api/v1/session", get(session::current))
        .route("/api/v1/tags", get(tags))
        .route("/api/v1/current", get(current))
        .route("/api/v1/history", get(history))
        .route("/api/v1/alarms", get(alarms))
        .route("/api/v1/alarms/{tag}/{alarm}/{action}", post(act))
        .route("/api/v1/ws", get(ws::upgrade))
        .route("/api/v1/dev", get(dev::state))
        .route("/api/v1/mimics", get(screens::mimics))
        .route("/api/v1/mimics/{name}", get(screens::mimic))
        .route("/api/v1/dashboards", get(screens::dashboards))
        .route("/api/v1/dev/mimics/{name}", get(editor::mimic))
        .route("/api/v1/dev/edits", post(editor::edits))
        .fallback(assets::serve)
        .with_state(api.clone())
        .merge(beside)
        .layer(middleware::from_fn_with_state(api, guard))
}

pub async fn serve<F>(listener: TcpListener, api: Arc<Api>, stop: F) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let tls = api.access.tls.clone();
    serve::serve(listener, router(api), tls, stop).await
}

pub async fn serve_with<F>(listener: TcpListener, api: Arc<Api>, beside: Router, stop: F) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let tls = api.access.tls.clone();
    serve::serve(listener, router_with(api, beside), tls, stop).await
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json::error(code, message))).into_response()
}

fn loopback_host(host: &str, own_port: u16) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((inside, "")) => (inside, None),
            Some((inside, after)) => match after.strip_prefix(':') {
                Some(port) => (inside, Some(port)),
                None => return false,
            },
            None => return false,
        },
        None => match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        },
    };
    if port.is_some_and(|p| !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().ok() != Some(own_port)) {
        return false;
    }
    if name.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if host.starts_with('[') {
        return name.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    }
    name.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

fn error_code(status: StatusCode) -> &'static str {
    match status {
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "content_type",
        StatusCode::SERVICE_UNAVAILABLE => "busy",
        s if s.is_server_error() => "internal",
        _ => "bad_request",
    }
}

async fn enveloped(response: Response) -> Response {
    let status = response.status();
    let is_json = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    if !(status.is_client_error() || status.is_server_error()) || is_json {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let text = axum::body::to_bytes(body, 4096).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let message = if text.trim().is_empty() { status.canonical_reason().unwrap_or("error").to_string() } else { text.trim().to_string() };
    let body = json::error(error_code(status), &message).to_string();
    parts.headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    parts.headers.remove(CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::Body::from(body))
}

fn json_body(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
}

fn host_and_origin(api: &Api, headers: &HeaderMap, post: bool) -> Result<(), Response> {
    let host = headers.get(HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let tls = api.access.tls.is_some();
    if !tls && !loopback_host(host, api.port) {
        return Err(refuse(
            StatusCode::MISDIRECTED_REQUEST,
            "host",
            "the Host header must name localhost or a loopback address, with this server's port if any; this server answers loopback requests only",
        ));
    }
    if post || headers.contains_key(UPGRADE) {
        let scheme = if tls { "https" } else { "http" };
        if headers.get(ORIGIN).is_some_and(|origin| origin.to_str().ok() != Some(format!("{scheme}://{host}").as_str())) {
            return Err(refuse(StatusCode::FORBIDDEN, "origin", "requests from another origin are refused"));
        }
    }
    if post && !json_body(headers) {
        return Err(refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "a POST must carry Content-Type: application/json"));
    }
    Ok(())
}

async fn admitted_once_it_has_arrived(api: &Api, request: Request) -> Result<Request, Response> {
    let (mut parts, mut body) = request.into_parts();
    let mut admitted = session::admit(api, &parts).await?;
    if !matches!(parts.method, Method::GET | Method::HEAD) && admitted.body_is_awaited(&parts) {
        body = Body::from(whole(body).await?);
        admitted = session::admit(api, &parts).await?;
    }
    admitted.sign(&mut parts.extensions);
    Ok(Request::from_parts(parts, body))
}

async fn guard(State(api): State<Arc<Api>>, request: Request, next: Next) -> Response {
    if request.uri().scheme().is_some() || request.uri().authority().is_some() {
        return refuse(StatusCode::BAD_REQUEST, "absolute_uri", "request a path such as /api/v1/health, not an absolute URI");
    }
    if let Err(refused) = host_and_origin(&api, request.headers(), request.method() == Method::POST) {
        return refused;
    }
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = match admitted_once_it_has_arrived(&api, request).await {
        Ok(request) => enveloped(next.run(request).await).await,
        Err(refused) => refused,
    };
    let headers = response.headers_mut();
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'",
        ),
    );
    if is_api {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn query(raw: Option<&str>) -> Vec<(String, String)> {
    form_urlencoded::parse(raw.unwrap_or_default().as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

fn one<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

async fn health() -> Json<JsonValue> {
    Json(json!({ "status": "ok", "api": API_VERSION }))
}

async fn tags(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    Json(json::tags(&api.site, api.simulation, &api.project))
}

async fn current(State(api): State<Arc<Api>>, RawQuery(raw): RawQuery) -> Response {
    let params = query(raw.as_deref());
    let named: Vec<&str> = params.iter().filter(|(k, _)| k == "tag").map(|(_, v)| v.as_str()).collect();
    let unknown: Vec<&str> = named.iter().copied().filter(|t| !api.knows(t)).collect();
    if !unknown.is_empty() {
        return refuse(StatusCode::NOT_FOUND, "unknown_tag", &format!("not configured: {}", unknown.join(", ")));
    }
    let tags: BTreeSet<&str> =
        if named.is_empty() { api.project.tags.keys().map(TagPath::as_str).collect() } else { named.into_iter().collect() };
    let states: serde_json::Map<String, JsonValue> =
        tags.into_iter().map(|t| (t.to_string(), json::state(api.server.current(t).as_ref()))).collect();
    Json(json!({ "now": api.clock.now().epoch_ms(), "tags": states })).into_response()
}

enum Query {
    Raw,
    Rollup(Width),
}

async fn history(State(api): State<Arc<Api>>, RawQuery(raw): RawQuery) -> Response {
    let params = query(raw.as_deref());
    let bad = |message: &str| refuse(StatusCode::BAD_REQUEST, "bad_query", message);
    let Some(tag) = one(&params, "tag").map(str::to_string) else { return bad("name the tag: ?tag=…") };
    let Some(path) = Some(&tag).filter(|t| api.knows(t)).and_then(|t| TagPath::parse(t).ok()) else {
        return refuse(StatusCode::NOT_FOUND, "unknown_tag", &format!("not configured: {tag}"));
    };
    let time = |key: &str| one(&params, key).and_then(|v| v.parse::<i64>().ok());
    let (Some(from), Some(to)) = (time("from"), time("to")) else { return bad("give from and to as milliseconds since the Unix epoch") };
    if from >= to {
        return bad("from must be before to");
    }
    let width_name = one(&params, "width").unwrap_or("raw").to_string();
    let kind = match width_name.as_str() {
        "raw" => Query::Raw,
        other => match Width::parse(other) {
            Some(w) => Query::Rollup(w),
            None => return bad("width is raw, 1m, 5m, 1h, or 1d"),
        },
    };
    match kind {
        Query::Raw if to.abs_diff(from) > MAX_RAW_RANGE_MS.unsigned_abs() => {
            return refuse(StatusCode::BAD_REQUEST, "range_too_long", "a raw query covers at most one day; use a rollup width")
        }
        Query::Rollup(w) if to.abs_diff(from) / w.span().as_ms().unsigned_abs() > MAX_BUCKETS.unsigned_abs() => {
            return refuse(StatusCode::BAD_REQUEST, "range_too_long", "a rollup query covers at most 10000 buckets; use a wider width")
        }
        _ => {}
    }
    let store = api.history.clone();
    let (start, end) = (Timestamp::from_epoch_ms(from), Timestamp::from_epoch_ms(to));
    let answer = tokio::task::spawn_blocking(move || {
        let store = store.lock().unwrap_or_else(PoisonError::into_inner);
        match kind {
            Query::Raw => store.raw(&path, start, end).map(|items| ("items", items.iter().map(json::item).collect::<Vec<_>>())),
            Query::Rollup(w) => {
                store.rollups(&path, w, start, end).map(|buckets| ("buckets", buckets.iter().map(json::bucket).collect::<Vec<_>>()))
            }
        }
    })
    .await;
    match answer {
        Ok(Ok((key, list))) => {
            let mut body = json!({ "tag": tag, "from": from, "to": to, "width": width_name });
            body[key] = JsonValue::Array(list);
            Json(body).into_response()
        }
        Ok(Err(e)) => refuse(StatusCode::SERVICE_UNAVAILABLE, "historian", &e.to_string()),
        Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "historian", "the historian query did not finish"),
    }
}

async fn alarms(State(api): State<Arc<Api>>) -> Json<JsonValue> {
    let (alarms, flood) = {
        let journal = api.server.journal();
        (journal.alarms(), journal.flooded())
    };
    let alarms: Vec<JsonValue> = alarms.iter().map(json::alarm).collect();
    Json(json!({ "alarms": alarms, "flood": json::areas(&flood) }))
}

fn action(name: &str, body: &JsonValue) -> Result<Action, String> {
    let reason = || body.get("reason").and_then(JsonValue::as_str).map(str::to_string).ok_or_else(|| "give a reason".to_string());
    match name {
        "acknowledge" => Ok(Action::Acknowledge),
        "unshelve" => Ok(Action::Unshelve),
        "return-to-service" => Ok(Action::ReturnToService),
        "remove-from-service" => Ok(Action::RemoveFromService { reason: reason()? }),
        "shelve" => {
            let duration_ms = body.get("duration_ms").and_then(JsonValue::as_i64).ok_or("give duration_ms as an integer")?;
            Ok(Action::Shelve { duration: Millis::from_ms(duration_ms), reason: reason()? })
        }
        other => Err(format!("unknown action '{other}'; actions: acknowledge, shelve, unshelve, remove-from-service, return-to-service")),
    }
}

async fn whole(body: Body) -> Result<Bytes, Response> {
    match tokio::time::timeout(BODY_READ_TIMEOUT, axum::body::to_bytes(body, MAX_BODY_BYTES)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(_)) => Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "a request body is at most 64 KiB")),
        Err(_) => Err(refuse(StatusCode::REQUEST_TIMEOUT, "timeout", "the request body did not arrive within 10 s")),
    }
}

fn object(body: &[u8]) -> Result<JsonValue, Response> {
    match serde_json::from_slice(body) {
        Ok(object @ JsonValue::Object(_)) => Ok(object),
        _ => Err(refuse(StatusCode::BAD_REQUEST, "bad_body", "the body must be a JSON object")),
    }
}

async fn act(
    State(api): State<Arc<Api>>,
    Extension(actor): Extension<Actor>,
    Path((tag, alarm, name)): Path<(String, String, String)>,
    body: Bytes,
) -> Response {
    let body = match object(&body) {
        Ok(body) => body,
        Err(refused) => return refused,
    };
    let action = match action(&name, &body) {
        Ok(a) => a,
        Err(message) => return refuse(StatusCode::BAD_REQUEST, "bad_action", &message),
    };
    let Ok(tag) = TagPath::parse(&tag) else {
        return refuse(StatusCode::NOT_FOUND, "unknown_alarm", "no such alarm in the configuration");
    };
    let server = api.server.clone();
    let (t, a) = (tag.clone(), alarm.clone());
    let acted = tokio::task::spawn_blocking(move || server.act(&t, &a, &action, &actor)).await;
    match acted {
        Ok(Ok(())) => match api.server.journal().alarm(&tag, &alarm) {
            Some(view) => Json(json!({ "alarm": json::alarm(&view) })).into_response(),
            None => refuse(StatusCode::NOT_FOUND, "unknown_alarm", "no such alarm in the configuration"),
        },
        Ok(Err(ActError::UnknownAlarm)) => refuse(StatusCode::NOT_FOUND, "unknown_alarm", "no such alarm in the configuration"),
        Ok(Err(ActError::Refused(r))) => refuse(StatusCode::CONFLICT, r.code(), &r.to_string()),
        Ok(Err(e @ ActError::Journal(_))) => refuse(StatusCode::SERVICE_UNAVAILABLE, "journal", &e.to_string()),
        Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "journal", "the action did not finish"),
    }
}
