use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use iron_config::model::Connection as Declared;
use iron_config::protocol::opcua::{Fingerprint, Security, Settings};
use iron_domain::command::{DeviceRefusal, Execution};
use iron_domain::poll::Outcome;
use opcua_client::{Client, ClientBuilder, IdentityToken, MonitoredItemMap, OnSubscriptionNotificationCore, Session as Ua};
use opcua_crypto::{
    ApplicationCertificateKind, CertificateStore, CertificateStoreConfig, CertificateValidationContext, SecurityPolicy, X509,
};
use opcua_types::{
    AttributeId, DataChangeNotification, DataValue, DateTime, EndpointDescription, Error, ExtensionObject, MessageSecurityMode,
    MonitoredItemCreateRequest, MonitoringMode, MonitoringParameters, NotificationMessage, ReadValueId, StatusChangeNotification,
    StatusCode, TimestampsToReturn, UserTokenType, WriteValue,
};
use tokio::sync::mpsc;
use tokio::time::{timeout, Instant};

use super::dial::Dial;
use super::identity::{load_or_create, Identity, APPLICATION_NAME, APPLICATION_URI};
use super::subscription::{longest_promised_silence, Absent, Agreement, Sequence};
use super::{
    value, Again, Monitored, WriteRequest, CONNECTION_LOST, CONNECTION_REFUSED, NODE_STATUS, NOTIFICATION_LOST, NO_ENDPOINT,
    SERVER_NOT_TRUSTED, SUBSCRIPTION_DEAD, WRITE_STATUS,
};
use crate::driver::{Event, Site};
use crate::subscribed::Held;
use crate::supervise::{End, Link, Session};
use crate::tcp::Tcp;
use crate::writes::Inbox;

const KEEP_ALIVE: Duration = Duration::from_secs(5);
const FASTEST_PUBLISHING: Duration = Duration::from_millis(100);
const SLOWEST_PUBLISHING: Duration = Duration::from_secs(1);
const KEEP_ALIVES_UNTIL_DEAD: u32 = 2;
const QUIET_UNTIL_ASKED: Duration = Duration::from_secs(10);
const LIFETIME_IN_KEEP_ALIVES: u32 = 10;
const ORPHANED_SESSION_MS: u32 = 60_000;
const REQUESTS_TO_CONNECT: u32 = 5;
const ITEMS_PER_REQUEST: usize = 200;
const CLOSING: Duration = Duration::from_secs(1);
const NOTIFICATIONS_WAITING: usize = 1024;

const REFUSED_WITHOUT_EFFECT: [(StatusCode, DeviceRefusal); 9] = [
    (StatusCode::BadNodeIdUnknown, DeviceRefusal::NodeIdUnknown),
    (StatusCode::BadNodeIdInvalid, DeviceRefusal::NodeIdInvalid),
    (StatusCode::BadAttributeIdInvalid, DeviceRefusal::AttributeIdInvalid),
    (StatusCode::BadNotWritable, DeviceRefusal::NotWritable),
    (StatusCode::BadWriteNotSupported, DeviceRefusal::WriteNotSupported),
    (StatusCode::BadUserAccessDenied, DeviceRefusal::UserAccessDenied),
    (StatusCode::BadTypeMismatch, DeviceRefusal::TypeMismatch),
    (StatusCode::BadOutOfRange, DeviceRefusal::OutOfRange),
    (StatusCode::BadSecurityModeInsufficient, DeviceRefusal::SecurityModeInsufficient),
];

type Refusal = (&'static str, String);

type Seen = Vec<(usize, DataValue, Instant)>;

pub(super) struct Subscription {
    id: u32,
    promised: Duration,
    notifications: mpsc::Receiver<NotificationMessage>,
    items: Vec<Option<u32>>,
    first: Seen,
}

struct Live {
    held: Held,
    absent: Absent,
    agreement: Agreement,
    sequence: Sequence,
    items: Vec<Option<u32>>,
}

pub(super) struct Connected {
    session: Arc<Ua>,
    running: Pin<Box<dyn Future<Output = StatusCode> + Send>>,
    subscription: Option<Subscription>,
}

impl Connected {
    async fn close(self) {
        let _ = timeout(CLOSING, async { tokio::join!(self.running, self.session.disconnect()) }).await;
    }
}

pub(super) struct OpcuaSession {
    again: Again,
    ask_again: Duration,
    link: Link,
    host: String,
    port: u16,
    path: String,
    timeout: Duration,
    security: Security,
    trusted: Option<Fingerprint>,
    login: Option<(String, String)>,
    identity: Option<Identity>,
    points: Vec<Monitored>,
}

struct Forward(Option<mpsc::Sender<NotificationMessage>>);

impl OnSubscriptionNotificationCore for Forward {
    fn on_subscription_notification(&mut self, notification: NotificationMessage, _: MonitoredItemMap<'_>) {
        if self.0.as_ref().is_some_and(|waiting| waiting.try_send(notification).is_err()) {
            self.0 = None;
        }
    }
}

fn policy(security: Security) -> SecurityPolicy {
    match security {
        Security::None => SecurityPolicy::None,
        Security::Aes128Sha256RsaOaep => SecurityPolicy::Aes128Sha256RsaOaep,
        Security::Basic256Sha256 => SecurityPolicy::Basic256Sha256,
        Security::Aes256Sha256RsaPss => SecurityPolicy::Aes256Sha256RsaPss,
    }
}

fn offered(endpoint: &EndpointDescription) -> String {
    let policy = endpoint.security_policy_uri.as_ref().rsplit('#').next().unwrap_or_default().to_string();
    let logins: Vec<&str> = endpoint
        .user_identity_tokens
        .iter()
        .flatten()
        .map(|t| match t.token_type {
            UserTokenType::Anonymous => "anonymous",
            UserTokenType::UserName => "user",
            UserTokenType::Certificate => "certificate",
            UserTokenType::IssuedToken => "token",
        })
        .collect();
    format!("{policy}/{:?}/{}", endpoint.security_mode, logins.join("+"))
}

fn age(value: &DataValue, sent: DateTime) -> Duration {
    let sampled = value.source_timestamp.filter(|t| !t.is_null());
    let ticks = sampled.filter(|_| !sent.is_null()).map_or(0, |t| sent.ticks().saturating_sub(t.ticks()));
    Duration::from_nanos(u64::try_from(ticks).unwrap_or(0).saturating_mul(100))
}

fn value_of(node: &opcua_types::NodeId) -> ReadValueId {
    ReadValueId { node_id: node.clone(), attribute_id: AttributeId::Value as u32, ..Default::default() }
}

impl OpcuaSession {
    pub fn new(
        link: Link,
        connection: &Declared,
        settings: &Settings,
        points: Vec<Monitored>,
        login: Option<(String, String)>,
        site: &Site,
    ) -> Result<OpcuaSession, String> {
        let identity = if settings.security == Security::None { None } else { Some(load_or_create(&site.data_dir)?) };
        Ok(OpcuaSession {
            again: Again::default(),
            ask_again: Duration::MAX,
            link,
            host: settings.host.clone(),
            port: settings.port,
            path: settings.path.clone(),
            timeout: connection.timeout.to_duration(),
            security: settings.security,
            trusted: settings.server_certificate,
            login,
            identity,
            points,
        })
    }

    pub fn asking_again_every(self, ask_again: Duration) -> OpcuaSession {
        OpcuaSession { ask_again, ..self }
    }

    pub fn reading_again_when(self, again: Again) -> OpcuaSession {
        OpcuaSession { again, ..self }
    }

    fn url(&self, path: &str) -> String {
        format!("opc.tcp://{}:{}/{}", self.host, self.port, path.trim_start_matches('/'))
    }

    fn client(&self) -> Result<Client, Refusal> {
        let invalid = |e: String| (CONNECTION_REFUSED, format!("error={e:?}"));
        let config = ClientBuilder::new()
            .application_name(APPLICATION_NAME)
            .application_uri(APPLICATION_URI)
            .session_name(APPLICATION_NAME)
            .session_retry_limit(0)
            .recreate_subscriptions(false)
            .session_timeout(ORPHANED_SESSION_MS)
            .request_timeout(self.timeout)
            .ignore_clock_skew(true)
            .into_config();
        let trusted = self.trusted;
        let store = CertificateStoreConfig::default().certificate_validator(Arc::new(
            move |certificate: &X509, _: &CertificateValidationContext<'_>| {
                if trusted == Some(Fingerprint(certificate.sha256_fingerprint())) {
                    return Ok(());
                }
                Err(Error::new(StatusCode::BadCertificateUntrusted, "not the certificate named in config/connections.yaml"))
            },
        ));
        let store = CertificateStore::new_in_memory(store);
        if let Some(identity) = &self.identity {
            store.set_own_key_pair(ApplicationCertificateKind::RSA, identity.certificate.clone(), identity.key.clone()).map_err(invalid)?;
        }
        Ok(Client::new_with_certificate_store(config, store))
    }

    fn refused(&self, status: StatusCode) -> Refusal {
        let own = self.identity.as_ref().map(|i| format!(" client_certificate={:?}", i.path.display().to_string())).unwrap_or_default();
        (CONNECTION_REFUSED, format!("status={}{own}", status.sub_code().name()))
    }

    async fn endpoint(&self, client: &Client) -> Result<EndpointDescription, Refusal> {
        let url = self.url(&self.path);
        let asked = timeout(self.timeout * REQUESTS_TO_CONNECT, client.get_server_endpoints_from_url(url.as_str())).await;
        let endpoints = asked.map_or(Err(StatusCode::BadTimeout), |r| r.map_err(|e| e.status())).map_err(|status| self.refused(status))?;
        let mode = if self.security == Security::None { MessageSecurityMode::None } else { MessageSecurityMode::SignAndEncrypt };
        let token = if self.login.is_some() { UserTokenType::UserName } else { UserTokenType::Anonymous };
        let matching = endpoints.iter().find(|e| {
            e.security_mode == mode
                && e.security_policy_uri.as_ref() == policy(self.security).to_uri()
                && e.user_identity_tokens.iter().flatten().any(|t| t.token_type == token)
        });
        let Some(endpoint) = matching else {
            let login = if self.login.is_some() { "user" } else { "anonymous" };
            let offers: Vec<String> = endpoints.iter().map(offered).collect();
            return Err((NO_ENDPOINT, format!("wanted={}/{mode:?}/{login} offered={}", self.security.name(), offers.join(","))));
        };
        if self.security != Security::None {
            let certificate = X509::from_byte_string(&endpoint.server_certificate).map_err(|e| self.refused(e.status()))?;
            let seen = Fingerprint(certificate.sha256_fingerprint());
            if self.trusted != Some(seen) {
                return Err((SERVER_NOT_TRUSTED, format!("sha256={seen}")));
            }
        }
        let advertised = endpoint.endpoint_url.as_ref().split_once("://").and_then(|(_, rest)| rest.split_once('/'));
        let path = advertised.map_or("", |(_, path)| path);
        Ok(EndpointDescription { endpoint_url: self.url(path).into(), ..endpoint.clone() })
    }

    async fn subscribe(&self, session: &Ua, waiting: mpsc::Sender<NotificationMessage>) -> Result<(u32, Duration), Error> {
        let fastest = self.points.iter().map(|p| p.scan_rate).min().unwrap_or(KEEP_ALIVE);
        let interval = fastest.clamp(FASTEST_PUBLISHING, SLOWEST_PUBLISHING);
        let keep_alives = u32::try_from(KEEP_ALIVE.as_millis().div_ceil(interval.as_millis())).unwrap_or(1).max(1);
        let id = session
            .create_subscription(interval, keep_alives * LIFETIME_IN_KEEP_ALIVES, keep_alives, 0, 0, true, Forward(Some(waiting)))
            .await?;
        let revised = session.subscription_state().lock().get(id).map(|s| (s.publishing_interval(), s.max_keep_alive_count()));
        let (granted, keep_alives) = revised.unwrap_or((interval, keep_alives));
        Ok((id, longest_promised_silence(interval, granted, keep_alives)))
    }

    async fn read(&self, session: &Ua, points: &[usize]) -> Result<Seen, Error> {
        let mut seen = Seen::new();
        for chunk in points.chunks(ITEMS_PER_REQUEST) {
            let nodes: Vec<ReadValueId> = chunk.iter().map(|&i| value_of(&self.points[i].node)).collect();
            let sent = Instant::now();
            let values = session.read(&nodes, TimestampsToReturn::Both, 0.0).await?;
            seen.extend(chunk.iter().zip(values).map(|(&point, value)| (point, value, sent)));
        }
        Ok(seen)
    }

    async fn observe(&self, session: &Ua, subscription: u32, items: &mut [Option<u32>], points: &[usize]) -> Result<Seen, Error> {
        let mut seen = Seen::new();
        for chunk in points.chunks(ITEMS_PER_REQUEST) {
            let replaced: Vec<u32> = chunk.iter().filter_map(|&i| items[i].take()).collect();
            if !replaced.is_empty() {
                session.delete_monitored_items(subscription, &replaced).await?;
            }
            let wanted = chunk
                .iter()
                .map(|&i| {
                    let parameters = MonitoringParameters {
                        client_handle: i as u32 + 1,
                        sampling_interval: self.points[i].scan_rate.as_secs_f64() * 1000.0,
                        queue_size: 1,
                        discard_oldest: true,
                        ..Default::default()
                    };
                    MonitoredItemCreateRequest::new(value_of(&self.points[i].node), MonitoringMode::Reporting, parameters)
                })
                .collect();
            let statuses: Vec<(StatusCode, u32)> =
                match session.create_monitored_items(subscription, TimestampsToReturn::Source, wanted).await {
                    Ok(created) => created.iter().map(|c| (c.result.status_code, c.result.monitored_item_id)).collect(),
                    Err(e) if e.status() == StatusCode::BadTooManyMonitoredItems => vec![(e.status(), 0); chunk.len()],
                    Err(e) => return Err(e),
                };
            for (&i, &(status, item)) in chunk.iter().zip(&statuses) {
                items[i] = (!status.is_bad()).then_some(item);
            }
            let read = self.read(session, chunk).await?;
            for ((point, value, _), (refused, _)) in read.iter().zip(&statuses).filter(|(_, (status, _))| status.is_bad()) {
                if !value.status.is_some_and(|s| s.is_bad()) {
                    let node = self.points[*point].node.to_string();
                    self.link.notice(NODE_STATUS, format!("node={node:?} status={} read_every_scan=true", refused.sub_code().name())).await;
                }
            }
            seen.extend(read);
        }
        Ok(seen)
    }

    async fn pushed(&self, live: &mut Live, point: usize, value: &DataValue, (age, sampled): (Duration, Option<Instant>)) -> bool {
        let now = Instant::now();
        let monitored = &self.points[point];
        live.absent.noted(point, live.items[point].is_some(), value.status, now);
        if let Some(status) = value.status.filter(|s| !s.is_good()) {
            let detail = format!("node={:?} status={}", monitored.node.to_string(), status.sub_code().name());
            if !self.link.notice(NODE_STATUS, detail).await {
                return false;
            }
        }
        let outcome = value::outcome(monitored.ty, value);
        if outcome == Outcome::Undecodable && !self.link.emit(Event::Undecodable { connection: Arc::clone(&self.link.alias), point }).await
        {
            return false;
        }
        let monitored = live.items[point].is_some();
        match sampled {
            _ if !monitored => live.agreement.unmonitored(point, value.status != Some(StatusCode::BadNodeIdUnknown), now),
            Some(_) => live.agreement.read(point, outcome, now),
            None => live.agreement.notified(point, outcome),
        }
        let at = live.held.pushed(point, outcome, age, now);
        self.link.sampled(at, sampled, vec![(point, outcome)]).await
    }

    async fn answered(&self, live: &mut Live, seen: Seen) -> bool {
        for (point, value, sent) in seen {
            let age = age(&value, value.server_timestamp.unwrap_or_default());
            if !self.pushed(live, point, &value, (age, Some(sent))).await {
                return false;
            }
        }
        true
    }

    async fn notified(&self, live: &mut Live, mut notification: NotificationMessage) -> Result<bool, StatusCode> {
        live.held.heard(Instant::now());
        let data: Vec<ExtensionObject> = notification.notification_data.take().unwrap_or_default();
        for object in data {
            if let Some(change) = object.inner_as::<StatusChangeNotification>() {
                return Err(change.status);
            }
            let Some(changes) = object.into_inner_as::<DataChangeNotification>() else { continue };
            for item in changes.monitored_items.into_iter().flatten() {
                let Some(point) = (item.client_handle as usize).checked_sub(1).filter(|&i| i < self.points.len()) else { continue };
                let age = age(&item.value, notification.publish_time);
                if !self.pushed(live, point, &item.value, (age, None)).await {
                    return Ok(false);
                }
                self.again.changed(point);
            }
        }
        Ok(true)
    }

    async fn receive(&self, session: &Ua, subscription: Option<Subscription>) -> Result<End, Refusal> {
        let Some(Subscription { id, promised, mut notifications, items, first }) = subscription else {
            return std::future::pending().await;
        };
        let failed = |e: Error| (CONNECTION_LOST, format!("status={}", e.status().sub_code().name()));
        let now = Instant::now();
        let silence = promised * KEEP_ALIVES_UNTIL_DEAD + self.timeout;
        let mut proven = now;
        let held = Held::new(self.points.iter().map(|p| p.scan_rate), silence, now);
        let agreement = Agreement::new(self.points.iter().map(|p| p.scan_rate));
        let mut live = Live { held, absent: Absent::new(self.ask_again, now), agreement, sequence: Sequence::START, items };
        if !self.answered(&mut live, first).await {
            return Ok(End::Closed);
        }
        loop {
            let ask_at = live.absent.ask_at();
            let settle_at = live.agreement.ask_at();
            tokio::select! {
                biased;
                notification = notifications.recv() => {
                    let Some(notification) = notification else {
                        return Err((SUBSCRIPTION_DEAD, "cause=overrun".to_string()));
                    };
                    proven = Instant::now();
                    let skipped = live.sequence.skipped(&notification);
                    let sequence = notification.sequence_number;
                    match self.notified(&mut live, notification).await {
                        Ok(true) => {}
                        Ok(false) => return Ok(End::Closed),
                        Err(status) => return Err((SUBSCRIPTION_DEAD, format!("status={}", status.sub_code().name()))),
                    }
                    if skipped {
                        let monitored: Vec<usize> = (0..self.points.len()).filter(|&i| live.items[i].is_some()).collect();
                        let seen = self.read(session, &monitored).await.map_err(failed)?;
                        if !self.link.notice(NOTIFICATION_LOST, format!("before={sequence}")).await || !self.answered(&mut live, seen).await {
                            return Ok(End::Closed);
                        }
                    }
                }
                () = tokio::time::sleep_until(ask_at.unwrap_or_else(Instant::now)), if ask_at.is_some() => {
                    let absent = live.absent.ask(Instant::now());
                    let seen = self.observe(session, id, &mut live.items, &absent).await.map_err(failed)?;
                    if !self.answered(&mut live, seen).await {
                        return Ok(End::Closed);
                    }
                }
                () = tokio::time::sleep_until(live.held.wake_at()) => {
                    let now = Instant::now();
                    if live.held.dead(now) {
                        return Err((SUBSCRIPTION_DEAD, format!("silent_for={}s", silence.as_secs())));
                    }
                    if !self.link.unchanged(now, live.held.due(now)).await {
                        return Ok(End::Closed);
                    }
                }
                () = tokio::time::sleep_until(settle_at.unwrap_or_else(Instant::now)), if settle_at.is_some() => {
                    self.again.ask(&live.agreement.ask(Instant::now()));
                }
                () = tokio::time::sleep_until(proven + QUIET_UNTIL_ASKED), if promised > QUIET_UNTIL_ASKED => {
                    proven = Instant::now();
                    self.again.ask(&(0..self.points.len()).collect::<Vec<usize>>());
                }
                points = self.again.next() => {
                    for (point, value, sent) in self.read(session, &points).await.map_err(failed)? {
                        if !self.pushed(&mut live, point, &value, (Duration::ZERO, Some(sent))).await {
                            return Ok(End::Closed);
                        }
                    }
                }
            }
        }
    }

    async fn write(&self, session: &Ua, request: &WriteRequest) -> (Execution, bool) {
        let value = DataValue { value: Some(request.value.clone()), ..Default::default() };
        let write = WriteValue { node_id: request.node.clone(), attribute_id: AttributeId::Value as u32, value, ..Default::default() };
        let written =
            session.write(&[write]).await.map_err(|e| e.status()).and_then(|r| r.first().copied().ok_or(StatusCode::BadUnexpectedError));
        let status = written.unwrap_or_else(|status| status);
        if !status.is_good() {
            let detail = format!("node={:?} status={}", request.node.to_string(), status.sub_code().name());
            self.link.notice(WRITE_STATUS, detail).await;
        }
        if status.is_bad() {
            let refusal = REFUSED_WITHOUT_EFFECT.iter().find(|(refused, _)| written.is_ok() && *refused == status);
            return (refusal.map_or(Execution::Unknown, |(_, refusal)| Execution::Refused(*refusal)), written.is_ok());
        }
        let read = session.read(&[value_of(&request.node)], TimestampsToReturn::Neither, 0.0).await;
        let usable = read.is_ok();
        let seen = read.ok().and_then(|values| values.into_iter().next()).filter(|v| v.status.is_none_or(|s| s.is_good()));
        let execution = match seen.and_then(|v| v.value).and_then(|v| Some((value::decode(request.ty, &v)?, v))) {
            Some((observed, v)) => Execution::ReadBack { observed, matches: v == request.value },
            None => Execution::ReadBackFailed,
        };
        (execution, usable)
    }

    async fn serve_writes(&self, session: &Ua, inbox: &mut Inbox<WriteRequest>) -> Refusal {
        while let Some(request) = inbox.next().await {
            let (execution, usable) = self.write(session, &request).await;
            let _ = request.answer.send(execution);
            if !usable {
                return (CONNECTION_LOST, "cause=\"a write was not answered\"".to_string());
            }
        }
        std::future::pending().await
    }

    async fn work(&self, session: &Ua, subscription: Option<Subscription>, inbox: &mut Inbox<WriteRequest>) -> Result<End, Refusal> {
        tokio::select! {
            end = self.receive(session, subscription) => end,
            why = self.serve_writes(session, inbox) => Err(why),
            () = self.link.events.closed() => Ok(End::Closed),
        }
    }

    async fn subscribed(&self, session: &Ua) -> Result<Option<Subscription>, Refusal> {
        let connected = timeout(self.timeout * REQUESTS_TO_CONNECT, session.wait_for_connection()).await;
        if connected != Ok(true) {
            return Err(self.refused(StatusCode::BadTimeout));
        }
        if self.points.is_empty() {
            return Ok(None);
        }
        let failed = |e: Error| self.refused(e.status());
        let (waiting, notifications) = mpsc::channel(NOTIFICATIONS_WAITING);
        let (id, promised) = self.subscribe(session, waiting).await.map_err(failed)?;
        let mut items = vec![None; self.points.len()];
        let every: Vec<usize> = (0..self.points.len()).collect();
        let first = self.observe(session, id, &mut items, &every).await.map_err(failed)?;
        Ok(Some(Subscription { id, promised, notifications, items, first }))
    }

    async fn open(&self) -> Result<Connected, Refusal> {
        let client = self.client()?;
        let endpoint = self.endpoint(&client).await?;
        let token = match &self.login {
            Some((user, password)) => IdentityToken::new_user_name(user.clone(), password.clone()),
            None => IdentityToken::Anonymous,
        };
        let (session, event_loop) = client
            .session_builder()
            .with_connector(Dial(Tcp { host: self.host.clone(), port: self.port }))
            .user_identity_token(token)
            .connect_to_endpoint_directly(endpoint)
            .and_then(|b| b.build(Arc::clone(client.certificate_store())))
            .map_err(|e| self.refused(e.status()))?;
        session.disable_reconnects();
        let mut open = Connected { session, running: Box::pin(event_loop.run()), subscription: None };
        let subscribed = tokio::select! {
            biased;
            status = &mut open.running => return Err(self.refused(status)),
            subscribed = self.subscribed(&open.session) => subscribed,
        };
        match subscribed {
            Ok(subscription) => Ok(Connected { subscription, ..open }),
            Err(why) => {
                open.close().await;
                Err(why)
            }
        }
    }
}

impl Session for OpcuaSession {
    type Write = WriteRequest;
    type Open = Connected;
    const HOLDS_VALUES: bool = true;

    fn link(&self) -> &Link {
        &self.link
    }

    async fn connect(&self) -> Option<Connected> {
        match self.open().await {
            Ok(connected) => Some(connected),
            Err((what, detail)) => {
                self.link.notice(what, detail).await;
                None
            }
        }
    }

    async fn serve(&self, mut open: Connected, writes: &mut Inbox<WriteRequest>) -> End {
        self.link.health.answered();
        let subscription = open.subscription.take();
        let end = tokio::select! {
            biased;
            status = &mut open.running => Err((CONNECTION_LOST, format!("status={}", status.sub_code().name()))),
            end = self.work(&open.session, subscription, writes) => {
                open.close().await;
                end
            }
        };
        match end {
            Ok(end) => end,
            Err((what, detail)) => {
                if self.link.notice(what, detail).await {
                    End::Failed
                } else {
                    End::Closed
                }
            }
        }
    }
}
