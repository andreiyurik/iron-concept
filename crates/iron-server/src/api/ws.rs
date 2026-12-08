use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use serde_json::{json, Map, Value as JsonValue};

use super::{json as body, Api, API_VERSION};
use crate::subscribe::{Delivered, Interest, Subscription, Update};

pub const POLICY_VIOLATION: u16 = 1008;
pub const GOING_AWAY: u16 = 1001;

pub async fn upgrade(State(api): State<Arc<Api>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| session(socket, api))
}

async fn send(socket: &mut WebSocket, message: &JsonValue) -> bool {
    socket.send(Message::text(message.to_string())).await.is_ok()
}

async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let _ = socket.send(Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await;
}

fn subscribe_request(text: &str) -> Option<Interest> {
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
    Some(Interest { tags, alarms })
}

async fn closed(closing: &mut tokio::sync::watch::Receiver<bool>) {
    let _ = closing.wait_for(|c| *c).await;
}

async fn next(subscription: Option<&Subscription>) -> Delivered {
    match subscription {
        Some(s) => s.next().await,
        None => std::future::pending().await,
    }
}

fn snapshot(api: &Api, interest: &Interest, subscription: &Subscription) -> JsonValue {
    let mut tags: Map<String, JsonValue> = interest.tags.iter().map(|t| (t.clone(), JsonValue::Null)).collect();
    let mut alarms = Map::new();
    let mut flood = BTreeSet::new();
    while let Some(delivered) = subscription.try_next() {
        match delivered.update {
            Update::Tag { tag, state } => drop(tags.insert(tag, body::state(Some(&state)))),
            Update::Unknown { tag } => drop(tags.insert(tag, JsonValue::Null)),
            Update::Alarm(view) => drop(alarms.insert(format!("{}\u{0}{}", view.tag, view.alarm), body::alarm(&view))),
            Update::Flood { area, in_flood } => {
                if in_flood {
                    flood.insert(area);
                } else {
                    flood.remove(&area);
                }
            }
        }
    }
    let mut message = json!({ "type": "snapshot", "now": api.clock.now_ms(), "tags": tags });
    if interest.alarms {
        message["alarms"] = JsonValue::Array(alarms.into_iter().map(|(_, v)| v).collect());
        message["flood"] = json!(flood);
    }
    message
}

async fn session(mut socket: WebSocket, api: Arc<Api>) {
    let _live = api.live.clone();
    let mut closing = api.closing.clone();
    if !send(&mut socket, &json!({ "type": "hello", "protocol": API_VERSION, "now": api.clock.now_ms() })).await {
        return;
    }
    let mut subscription: Option<Subscription> = None;
    loop {
        tokio::select! {
            biased;
            () = closed(&mut closing) => {
                close(&mut socket, GOING_AWAY, "server shutting down").await;
                return;
            }
            incoming = socket.recv() => match incoming {
                None | Some(Err(_) | Ok(Message::Close(_))) => return,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Binary(_))) => {
                    close(&mut socket, POLICY_VIOLATION, "the only client message is a JSON subscribe").await;
                    return;
                }
                Some(Ok(Message::Text(text))) => {
                    let Some(interest) = subscribe_request(text.as_str()) else {
                        close(&mut socket, POLICY_VIOLATION, "the only client message is a JSON subscribe").await;
                        return;
                    };
                    let unknown: Vec<&String> = interest.tags.iter().filter(|t| !api.knows(t)).collect();
                    if !unknown.is_empty() {
                        let error = json!({ "type": "error", "code": "unknown_tag", "message": "not configured", "tags": unknown });
                        if !send(&mut socket, &error).await {
                            return;
                        }
                        continue;
                    }
                    let server = api.server.clone();
                    let wanted = interest.clone();
                    let Ok(fresh) = tokio::task::spawn_blocking(move || server.subscribe(wanted)).await else { return };
                    let first = snapshot(&api, &interest, &fresh);
                    subscription = Some(fresh);
                    if !send(&mut socket, &first).await {
                        return;
                    }
                }
            },
            delivered = next(subscription.as_ref()) => {
                if !send(&mut socket, &body::update(&delivered)).await {
                    return;
                }
            }
        }
    }
}
