use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{AUTHORIZATION, COOKIE, RETRY_AFTER, SET_COOKIE, UPGRADE};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use iron_auth::{source_key, Attempt, Auth, ReadToken, Reading, Refused, Token};
use iron_domain::auth::{retry_after_secs, Actor, LIFETIME};
use iron_transport::Clock;
use serde_json::{json, Value as JsonValue};
use tokio::sync::Semaphore;
use tokio_rustls::TlsAcceptor;

use super::{object, refuse, Api};
use crate::api::serve::Peer;

pub const MAX_HASHING: usize = 2;
pub const SESSION_CHECK: Duration = Duration::from_secs(30);
pub const MAX_LOGIN_NAME_BYTES: usize = 128;
const BACKGROUND_HEADER: &str = "iron-background";
const PLAIN_COOKIE: &str = "iron_session";
const TLS_COOKIE: &str = "__Host-iron_session";

pub struct Access {
    pub auth: Arc<Auth>,
    pub local: bool,
    pub tls: Option<TlsAcceptor>,
    pub first_user_hint: String,
    pub(super) hashing: Arc<Semaphore>,
}

impl Access {
    #[must_use]
    pub fn new(auth: Arc<Auth>, local: bool, tls: Option<TlsAcceptor>, first_user_hint: String) -> Access {
        Access { auth, local, tls, first_user_hint, hashing: Arc::new(Semaphore::new(MAX_HASHING)) }
    }

    fn cookie(&self) -> &'static str {
        if self.tls.is_some() {
            TLS_COOKIE
        } else {
            PLAIN_COOKIE
        }
    }

    fn set_cookie(&self, value: &str, max_age_secs: i64) -> HeaderValue {
        let secure = if self.tls.is_some() { "; Secure" } else { "" };
        let text = format!("{}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}{secure}", self.cookie());
        HeaderValue::from_str(&text).unwrap_or_else(|_| HeaderValue::from_static(""))
    }

    fn token(&self, headers: &HeaderMap) -> Option<Token> {
        let name = self.cookie();
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find_map(|(k, v)| (k == name).then(|| Token::parse(v)).flatten())
    }
}

#[derive(Default)]
pub(super) struct Admitted {
    actor: Option<Actor>,
    token: Option<Token>,
}

impl Admitted {
    fn acting_as(actor: Actor) -> Admitted {
        Admitted { actor: Some(actor), token: None }
    }

    pub(super) fn body_is_awaited(&self, request: &Parts) -> bool {
        self.actor.is_some() || is_login(request)
    }

    pub(super) fn sign(self, request: &mut Extensions) {
        self.actor.map(|actor| request.insert(actor));
        self.token.map(|token| request.insert(token));
    }
}

fn is_login(request: &Parts) -> bool {
    request.uri.path() == "/api/v1/login" && request.method == Method::POST
}

fn open_without_session(request: &Parts) -> bool {
    let path = request.uri.path();
    !path.starts_with("/api/") || path == "/api/v1/health" || is_login(request)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Response> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "auth", "the session check did not finish"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    ByUser,
    InBackground,
}

fn asked(headers: &HeaderMap) -> Asked {
    if headers.get(BACKGROUND_HEADER).is_some_and(|v| v == "1") {
        Asked::InBackground
    } else {
        Asked::ByUser
    }
}

async fn session_at(auth: Arc<Auth>, clock: &Arc<dyn Clock>, token: Token, asked: Asked) -> Result<Option<Actor>, Response> {
    let now = clock.now();
    let checked = blocking(move || match asked {
        Asked::ByUser => auth.session(&token, now),
        Asked::InBackground => auth.valid(&token, now),
    });
    checked.await?.map_err(|e| refuse(StatusCode::SERVICE_UNAVAILABLE, "auth", &e.to_string()))
}

pub(super) async fn until_ended(auth: Arc<Auth>, clock: Arc<dyn Clock>, token: Token, every: Duration) {
    let mut checks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        checks.tick().await;
        if let Ok(None) = session_at(auth.clone(), &clock, token.clone(), Asked::InBackground).await {
            return;
        }
    }
}

async fn admit_reader(api: &Api, request: &Parts, claimed: Option<ReadToken>) -> Result<Admitted, Response> {
    let source = request.extensions.get::<Peer>().map(|peer| source_key(peer.0.ip())).unwrap_or_default();
    let (auth, now, from) = (api.access.auth.clone(), api.clock.now(), source.clone());
    let reading = blocking(move || auth.read_with(claimed.as_ref(), &from, now)).await?;
    let actor = match reading.map_err(|e| refuse(StatusCode::SERVICE_UNAVAILABLE, "auth", &e.to_string()))? {
        Reading::Admitted(actor) => actor,
        Reading::Unknown => {
            log::warn!("a request with an unknown or revoked read token was refused source={source}");
            let message = "the token is unknown or revoked; make one on the server's host with `iron token add NAME`";
            return Err(refuse(StatusCode::UNAUTHORIZED, "bad_token", message));
        }
        Reading::Throttled(wait) => {
            let secs = retry_after_secs(wait);
            log::warn!("a request with an unknown or revoked read token was throttled source={source} retry_after_s={secs}");
            let message = format!("too many unknown tokens from this address; try again in {secs} s");
            return Err(with_retry_after(refuse(StatusCode::TOO_MANY_REQUESTS, "token_throttled", &message), secs));
        }
    };
    if request.method != Method::GET || request.headers.contains_key(UPGRADE) {
        log::warn!("a read token tried more than reading and was refused identity={} source={source}", actor.identity);
        let message = "a read token only reads with GET; a person sends commands and acts on alarms, logged in";
        return Err(refuse(StatusCode::FORBIDDEN, "read_only_token", message));
    }
    Ok(Admitted::acting_as(actor))
}

pub(super) async fn admit(api: &Api, request: &Parts) -> Result<Admitted, Response> {
    let claimed: Vec<Option<ReadToken>> = request
        .headers
        .get_all(AUTHORIZATION)
        .iter()
        .filter_map(|value| ReadToken::claimed(value.as_bytes()))
        .map(|token| std::str::from_utf8(token).ok().and_then(ReadToken::parse))
        .collect();
    match claimed.as_slice() {
        [] => {}
        [one] => return admit_reader(api, request, one.clone()).await,
        _ => return admit_reader(api, request, None).await,
    }
    let token = api.access.token(&request.headers);
    let session = match token.clone() {
        Some(token) => session_at(api.access.auth.clone(), &api.clock, token, asked(&request.headers)).await?,
        None => None,
    };
    if let (Some(actor), Some(token)) = (session, token) {
        return Ok(Admitted { actor: Some(actor), token: Some(token) });
    }
    if api.access.local {
        return Ok(Admitted::acting_as(Actor::local()));
    }
    if open_without_session(request) {
        return Ok(Admitted::default());
    }
    Err(refuse(StatusCode::UNAUTHORIZED, "unauthenticated", "log in first: POST /api/v1/login with {\"user\", \"password\"}"))
}

fn actor_json(actor: &Actor) -> JsonValue {
    json!({ "identity": actor.identity, "role": actor.role.name() })
}

fn credentials(body: &JsonValue) -> Option<(String, String)> {
    let text = |key: &str| body.get(key).and_then(JsonValue::as_str).map(str::to_string);
    let (user, password) = (text("user")?, text("password")?);
    (user.len() <= MAX_LOGIN_NAME_BYTES).then_some((user, password))
}

fn with_retry_after(mut response: Response, secs: i64) -> Response {
    response.headers_mut().insert(RETRY_AFTER, HeaderValue::from(secs));
    response
}

pub(super) async fn login(State(api): State<Arc<Api>>, Extension(peer): Extension<Peer>, body: Bytes) -> Response {
    let body = match object(&body) {
        Ok(body) => body,
        Err(refused) => return refused,
    };
    let Some((user, password)) = credentials(&body) else {
        return refuse(StatusCode::BAD_REQUEST, "bad_body", "the body is {\"user\": \"…\", \"password\": \"…\"}");
    };
    let Ok(slot) = api.access.hashing.clone().try_acquire_owned() else {
        let refused = refuse(StatusCode::SERVICE_UNAVAILABLE, "login_busy", "other logins are being checked; try again in a second");
        return with_retry_after(refused, 1);
    };
    let attempt = Attempt { user, password, source: source_key(peer.0.ip()) };
    let (auth, now) = (api.access.auth.clone(), api.clock.now());
    let outcome = match blocking(move || {
        let _slot = slot;
        auth.login(&attempt, now)
    })
    .await
    {
        Ok(outcome) => outcome,
        Err(failed) => return failed,
    };
    match outcome {
        Ok(login) => {
            let mut response = Json(actor_json(&login.actor)).into_response();
            response.headers_mut().insert(SET_COOKIE, api.access.set_cookie(login.token.as_str(), LIFETIME.as_ms() / 1_000));
            response
        }
        Err(Refused::NoUsers) => {
            refuse(StatusCode::UNAUTHORIZED, "no_users", &format!("this server has no user yet; {}", api.access.first_user_hint))
        }
        Err(Refused::Failed) => refuse(StatusCode::UNAUTHORIZED, "login_failed", "the user name or the password is wrong"),
        Err(Refused::Throttled(wait)) => {
            let secs = retry_after_secs(wait);
            let message = format!("too many failed logins for this name from this address; try again in {secs} s");
            with_retry_after(refuse(StatusCode::TOO_MANY_REQUESTS, "login_throttled", &message), secs)
        }
        Err(Refused::Store(e)) => refuse(StatusCode::SERVICE_UNAVAILABLE, "auth", &e),
    }
}

pub(super) async fn logout(State(api): State<Arc<Api>>, token: Option<Extension<Token>>) -> Response {
    if let Some(Extension(token)) = token {
        let auth = api.access.auth.clone();
        match blocking(move || auth.logout(&token)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return refuse(StatusCode::SERVICE_UNAVAILABLE, "auth", &e.to_string()),
            Err(failed) => return failed,
        }
    }
    let mut response = Json(json!({})).into_response();
    response.headers_mut().insert(SET_COOKIE, api.access.set_cookie("", 0));
    response
}

pub(super) async fn current(Extension(actor): Extension<Actor>) -> Json<JsonValue> {
    Json(actor_json(&actor))
}

#[cfg(test)]
mod tests {
    use iron_auth::Store;
    use iron_domain::auth::{Role, IDLE_LIMIT};
    use iron_domain::time::{Millis, Timestamp};
    use iron_transport::{ManualClock, SystemClock};

    use super::*;

    const PASSWORD: &str = "tractor-silo-47";

    #[tokio::test]
    async fn req_sec_013_a_live_feed_learns_within_one_check_that_its_session_ended() {
        let mut store = Store::open_in_memory().unwrap();
        store.add("anna", Role::Viewer, PASSWORD).unwrap();
        let auth = Arc::new(Auth::new(store));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let attempt = Attempt { user: "anna".into(), password: PASSWORD.into(), source: "192.0.2.7".into() };
        let token = auth.login(&attempt, clock.now()).unwrap().token;
        let every = Duration::from_millis(50);
        let watching = tokio::spawn(until_ended(auth.clone(), clock.clone(), token.clone(), every));
        tokio::time::sleep(every * 4).await;
        assert!(!watching.is_finished(), "a valid session keeps the feed open");
        auth.logout(&token).unwrap();
        tokio::time::timeout(every * 10, watching).await.expect("ended within a few checks").unwrap();
    }

    #[tokio::test]
    async fn req_sec_012_013_a_live_feed_never_keeps_an_idle_operator_logged_in() {
        let mut store = Store::open_in_memory().unwrap();
        store.add("anna", Role::Operator, PASSWORD).unwrap();
        let auth = Arc::new(Auth::new(store));
        let clock = Arc::new(ManualClock::new(Timestamp::from_epoch_ms(1_700_000_000_000)));
        let attempt = Attempt { user: "anna".into(), password: PASSWORD.into(), source: "192.0.2.7".into() };
        let token = auth.login(&attempt, clock.now()).unwrap().token;
        let every = Duration::from_millis(10);
        let watching = tokio::spawn(until_ended(auth.clone(), clock.clone(), token, every));
        let hour = Millis::from_hours(1);
        let mut idle = Millis::ZERO;
        while idle.saturating_add(hour).as_ms() < IDLE_LIMIT.as_ms() {
            clock.advance(hour);
            idle = idle.saturating_add(hour);
            tokio::time::sleep(every * 5).await;
            assert!(!watching.is_finished(), "still within the idle limit after {} h", idle.as_ms() / hour.as_ms());
        }
        clock.advance(hour);
        tokio::time::timeout(every * 50, watching).await.expect("the feed's own checks are no activity").unwrap();
    }
}
