use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use iron_auth::Token;
use serde_json::{json, Map, Value as JsonValue};
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use iron_domain::path::TagPath;
use iron_transport::Mark;

use super::{json as body, Api, DevState, API_VERSION};
use crate::subscribe::{Delivered, Interest, Subscription, Update};

pub const POLICY_VIOLATION: u16 = 1008;
pub const SESSION_ENDED: u16 = 4001;
pub const GOING_AWAY: u16 = 1001;
pub const SERVICE_RESTART: u16 = 1012;
pub const TOO_BIG: u16 = 1009;
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const MAX_SOCKETS: usize = 32;
pub const LISTED_UNKNOWN: usize = 20;
pub const ALIVE_EVERY: Duration = Duration::from_secs(2);
const CLOSE_WAIT: Duration = Duration::from_secs(1);

pub async fn upgrade(State(api): State<Arc<Api>>, token: Option<Extension<Token>>, upgrade: WebSocketUpgrade) -> Response {
    let Ok(permit) = api.sockets.clone().try_acquire_owned() else {
        let message = format!("the server holds {MAX_SOCKETS} WebSockets already; try again shortly");
        return (StatusCode::SERVICE_UNAVAILABLE, Json(body::error("busy", &message))).into_response();
    };
    upgrade.max_message_size(MAX_MESSAGE_BYTES).max_frame_size(MAX_MESSAGE_BYTES).on_upgrade(move |socket| async move {
        session(socket, api, token.map(|Extension(t)| t)).await;
        drop(permit);
    })
}

async fn send(socket: &mut WebSocket, closing: &mut watch::Receiver<Option<u16>>, message: &JsonValue) -> bool {
    let code = tokio::select! {
        sent = socket.send(Message::text(message.to_string())) => return sent.is_ok(),
        code = closed(closing) => code,
    };
    close(socket, code, reason(code)).await;
    false
}

async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let frame = Message::Close(Some(CloseFrame { code, reason: reason.into() }));
    let _ = tokio::time::timeout(CLOSE_WAIT, socket.send(frame)).await;
}

struct Request {
    tags: BTreeSet<String>,
    alarms: bool,
}

fn subscribe_request(text: &str) -> Option<Request> {
    let message: JsonValue = serde_json::from_str(text).ok()?;
    let object = message.as_object()?;
    if object.get("type")?.as_str()? != "subscribe" {
        return None;
    }
    let tags = match object.get("tags") {
        None => BTreeSet::new(),
        Some(list) => list.as_array()?.iter().map(|t| t.as_str().map(str::to_string)).collect::<Option<BTreeSet<_>>>()?,
    };
    let alarms = match object.get("alarms") {
        None => false,
        Some(flag) => flag.as_bool()?,
    };
    Some(Request { tags, alarms })
}

pub(super) async fn closed(closing: &mut watch::Receiver<Option<u16>>) -> u16 {
    closing.wait_for(Option::is_some).await.ok().and_then(|c| *c).unwrap_or(GOING_AWAY)
}

async fn dev_changed(dev: Option<&mut watch::Receiver<DevState>>) -> JsonValue {
    match dev {
        Some(dev) => match dev.changed().await {
            Ok(()) => dev.borrow_and_update().message(),
            Err(_) => std::future::pending().await,
        },
        None => std::future::pending().await,
    }
}

fn reason(code: u16) -> &'static str {
    if code == SERVICE_RESTART {
        "configuration reloaded; reconnect"
    } else {
        "server shutting down"
    }
}

async fn ended(api: &Api, token: Option<Token>) {
    match token {
        Some(token) => super::session::until_ended(api.access.auth.clone(), api.clock.clone(), token, super::SESSION_CHECK).await,
        None => std::future::pending().await,
    }
}

async fn next(subscription: Option<&Subscription>) -> Delivered {
    match subscription {
        Some(s) => s.next().await,
        None => std::future::pending().await,
    }
}

fn snapshot(api: &Api, interest: &Interest, subscription: &Subscription) -> JsonValue {
    let mut tags: Map<String, JsonValue> = interest.tags.iter().map(|t| (t.to_string(), JsonValue::Null)).collect();
    let mut alarms = Map::new();
    let mut flood = BTreeSet::new();
    while let Some(delivered) = subscription.try_next() {
        match delivered.update {
            Update::Tag { tag, state } => drop(tags.insert(tag.into_string(), body::state(Some(&state)))),
            Update::Unknown { tag } => drop(tags.insert(tag.into_string(), JsonValue::Null)),
            Update::Alarm(view) => drop(alarms.insert(format!("{}\u{0}{}", view.tag, view.alarm), body::alarm(&view))),
            Update::Flood { area, in_flood } => {
                if in_flood {
                    flood.insert(area.into_string());
                } else {
                    flood.remove(area.as_str());
                }
            }
        }
    }
    let mut message = json!({ "type": "snapshot", "now": api.clock.now().epoch_ms(), "tags": tags });
    if interest.alarms {
        message["alarms"] = JsonValue::Array(alarms.into_iter().map(|(_, v)| v).collect());
        message["flood"] = json!(flood);
    }
    message
}

async fn session(mut socket: WebSocket, api: Arc<Api>, token: Option<Token>) {
    let _live = api.live.clone();
    let mut closing = api.closing.clone();
    if !send(
        &mut socket,
        &mut closing,
        &json!({ "type": "hello", "protocol": API_VERSION, "now": api.clock.now().epoch_ms(), "mark": Mark::now(&*api.clock).to_string() }),
    )
    .await
    {
        return;
    }
    let mut dev = api.dev.clone();
    if let Some(dev) = dev.as_mut() {
        let first = dev.borrow_and_update().message();
        if !send(&mut socket, &mut closing, &first).await {
            return;
        }
    }
    let mut subscription: Option<Subscription> = None;
    let ended = ended(&api, token);
    tokio::pin!(ended);
    let mut alive = tokio::time::interval(ALIVE_EVERY);
    alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    alive.reset();
    loop {
        tokio::select! {
            biased;
            code = closed(&mut closing) => {
                close(&mut socket, code, reason(code)).await;
                return;
            }
            () = &mut ended => {
                close(&mut socket, SESSION_ENDED, "the session ended; log in again").await;
                return;
            }
            message = dev_changed(dev.as_mut()) => {
                if !send(&mut socket, &mut closing, &message).await {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                None | Some(Ok(Message::Close(_))) => return,
                Some(Err(_)) => {
                    close(&mut socket, TOO_BIG, "a malformed frame or a message over 1 MiB").await;
                    return;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Binary(_))) => {
                    close(&mut socket, POLICY_VIOLATION, "the only client message is a JSON subscribe").await;
                    return;
                }
                Some(Ok(Message::Text(text))) => {
                    let Some(request) = subscribe_request(text.as_str()) else {
                        close(&mut socket, POLICY_VIOLATION, "the only client message is a JSON subscribe").await;
                        return;
                    };
                    let unknown: Vec<&String> = request.tags.iter().filter(|t| !api.knows(t)).collect();
                    if !unknown.is_empty() {
                        let listed: Vec<&&String> = unknown.iter().take(LISTED_UNKNOWN).collect();
                        let message = format!("{} named tags are neither configured nor system tags the server has received", unknown.len());
                        let error = json!({ "type": "error", "code": "unknown_tag", "message": message, "tags": listed });
                        if !send(&mut socket, &mut closing, &error).await {
                            return;
                        }
                        continue;
                    }
                    let interest = Interest { tags: request.tags.iter().filter_map(|t| TagPath::parse(t).ok()).collect(), alarms: request.alarms };
                    let server = api.server.clone();
                    let wanted = interest.clone();
                    let Ok(fresh) = tokio::task::spawn_blocking(move || server.subscribe(wanted)).await else { return };
                    let first = snapshot(&api, &interest, &fresh);
                    subscription = Some(fresh);
                    if !send(&mut socket, &mut closing, &first).await {
                        return;
                    }
                }
            },
            _ = alive.tick() => {
                if !send(&mut socket, &mut closing, &json!({ "type": "alive", "now": api.clock.now().epoch_ms(), "mark": Mark::now(&*api.clock).to_string() })).await {
                    return;
                }
            }
            delivered = next(subscription.as_ref()) => {
                if !send(&mut socket, &mut closing, &body::update(&delivered)).await {
                    return;
                }
            }
        }
    }
}
