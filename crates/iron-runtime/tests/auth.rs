mod common;

use common::{
    add_user, credentials, eventually, fixture, get, get_as, login, options, plant_alarms, post, post_as, request, Fixture, NOTIFY_TAGS,
    PASSWORD,
};
use iron_domain::auth::Role;
use iron_runtime::Error;
use iron_server::Record;
use serde_json::json;

fn plant(what: &str) -> Fixture {
    fixture(what, &[("config/tags/plant.yaml", NOTIFY_TAGS)])
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_010_011_013_015_nothing_but_health_login_and_the_ui_is_served_without_a_session() {
    let f = plant("auth-session");
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let first = post(a, "/api/v1/login", &credentials("admin", "admin")).await;
    assert_eq!((first.status, first.json()["error"]["code"].clone()), (401, json!("no_users")), "no default account");
    let hint = format!("iron user add NAME --role admin --data-dir {}", f.data.display());
    assert!(first.json()["error"]["message"].as_str().unwrap().contains(&hint), "{}", first.body);
    for path in ["/api/v1/tags", "/api/v1/current", "/api/v1/alarms", "/api/v1/commands", "/api/v1/session", "/api/v1/ws"] {
        let refused = get(a, path).await;
        assert_eq!((refused.status, refused.json()["error"]["code"].clone()), (401, json!("unauthenticated")), "{path}");
    }
    let upgrade = [
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    assert_eq!(request(a, "GET", "/api/v1/ws", &upgrade, None).await.status, 401, "a WebSocket upgrade is refused");
    assert_eq!(get(a, "/api/v1/health").await.status, 200);
    assert_eq!(get(a, "/").await.status, 200, "the UI's static files load before a login");

    add_user(&f, "anna", Role::Operator);
    let wrong = post(a, "/api/v1/login", &credentials("anna", "not-the-password")).await;
    let unknown = post(a, "/api/v1/login", &credentials("nobody", PASSWORD)).await;
    assert_eq!(
        (wrong.status, wrong.json()),
        (401, json!({ "error": { "code": "login_failed", "message": "the user name or the password is wrong" } }))
    );
    assert_eq!((unknown.status, unknown.body.clone()), (wrong.status, wrong.body.clone()), "an unknown user gets the same answer");
    let ok = post(a, "/api/v1/login", &credentials("anna", PASSWORD)).await;
    assert_eq!((ok.status, ok.json()), (200, json!({ "identity": "anna", "role": "operator" })));
    let set = ok.header("set-cookie").unwrap();
    assert!(
        set.starts_with("iron_session=") && set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains("Path=/"),
        "{set}"
    );
    assert!(!set.contains("Secure"), "plain HTTP on loopback: {set}");
    let cookie = common::cookie_of(&ok);
    assert_eq!(get_as(a, &cookie, "/api/v1/session").await.json(), json!({ "identity": "anna", "role": "operator" }));
    assert_eq!(get_as(a, &cookie, "/api/v1/tags").await.status, 200);
    assert_eq!(post_as(a, &cookie, "/api/v1/logout", "{}").await.status, 200);
    assert_eq!(get_as(a, &cookie, "/api/v1/tags").await.status, 401, "an ended session is refused as no session is");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_012_a_background_poll_is_served_but_never_counts_as_activity() {
    let f = plant("auth-background");
    add_user(&f, "anna", Role::Operator);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let cookie = login(a, "anna").await;
    let db = f.data.join(iron_auth::AUTH_FILE);
    let activity = || iron_testkit::store::single_i64(&db, "SELECT activity_at FROM sessions");
    let long_ago = activity() - 3_600_000;
    iron_testkit::store::execute(&db, &format!("UPDATE sessions SET activity_at = {long_ago}"));
    let background = request(a, "GET", "/api/v1/tags", &[("Cookie", &cookie), ("Iron-Background", "1")], None).await;
    assert_eq!(background.status, 200, "{}", background.body);
    assert_eq!(activity(), long_ago, "a background poll leaves the idle clock running");
    assert_eq!(get_as(a, &cookie, "/api/v1/tags").await.status, 200);
    assert!(activity() > long_ago, "a request the user made is activity");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_014_after_five_failures_a_pair_is_answered_429_with_retry_after() {
    let f = plant("auth-throttle");
    add_user(&f, "anna", Role::Viewer);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    for _ in 0..5 {
        assert_eq!(post(site.address, "/api/v1/login", &credentials("anna", "wrong-password")).await.status, 401);
    }
    let throttled = post(site.address, "/api/v1/login", &credentials("anna", PASSWORD)).await;
    assert_eq!((throttled.status, throttled.json()["error"]["code"].clone()), (429, json!("login_throttled")), "{}", throttled.body);
    assert_eq!(throttled.header("retry-after").as_deref(), Some("30"));
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_011_logins_beyond_two_hashes_at_once_are_answered_503_at_once() {
    let f = plant("auth-busy");
    add_user(&f, "anna", Role::Viewer);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let address = site.address;
    let logins = (0..16).map(|_| tokio::spawn(async move { post(address, "/api/v1/login", &credentials("anna", PASSWORD)).await }));
    let answers: Vec<common::Answer> = futures_util::future::join_all(logins).await.into_iter().map(Result::unwrap).collect();
    let busy: Vec<&common::Answer> = answers.iter().filter(|a| a.status == 503).collect();
    assert!(answers.iter().any(|a| a.status == 200), "some logins hash");
    assert!(!busy.is_empty(), "sixteen logins at once exceed the two hashing slots");
    for answer in busy {
        assert_eq!((answer.json()["error"]["code"].clone(), answer.header("retry-after")), (json!("login_busy"), Some("1".to_string())));
    }
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_005_018_alarm_actions_act_as_the_sessions_user_and_role() {
    let f = plant("auth-alarms");
    add_user(&f, "anna", Role::Operator);
    add_user(&f, "bo", Role::Viewer);
    add_user(&f, "cy", Role::Engineer);
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let a = site.address;
    eventually("the level alarm", || async {
        (plant_alarms(&get(a, "/api/v1/alarms").await.json())[0]["state"] == "UNACK_ACTIVE").then_some(())
    })
    .await;
    let (anna, bo, cy) = (login(a, "anna").await, login(a, "bo").await, login(a, "cy").await);
    let base = "/api/v1/alarms/plant.level/high";
    let viewer = post_as(a, &bo, &format!("{base}/acknowledge"), "{}").await;
    assert_eq!((viewer.status, viewer.json()["error"]["code"].clone()), (409, json!("role")), "a viewer never acts");
    assert_eq!(post_as(a, &anna, &format!("{base}/acknowledge"), "{}").await.status, 200);
    let operator = post_as(a, &anna, &format!("{base}/remove-from-service"), r#"{"reason":"work"}"#).await;
    assert_eq!((operator.status, operator.json()["error"]["code"].clone()), (409, json!("role")));
    assert_eq!(post_as(a, &cy, &format!("{base}/remove-from-service"), r#"{"reason":"work"}"#).await.status, 200);
    site.shutdown().await.unwrap();
    let project = iron_config::check(&iron_config::load(&f.project).unwrap()).project;
    let journal = iron_server::AlarmJournal::open(&f.data.join("alarms.db"), &project).unwrap();
    let actors: Vec<(String, String)> = journal
        .entries(0, 1000)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.record {
            Record::Alarm { actor: Some(actor), .. } => Some((actor.identity, actor.role.name().to_string())),
            _ => None,
        })
        .collect();
    assert_eq!(actors, [("anna".to_string(), "operator".to_string()), ("cy".to_string(), "engineer".to_string())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_007_a_damaged_auth_db_is_refused_never_replaced() {
    let f = plant("auth-damaged");
    add_user(&f, "anna", Role::Admin);
    let path = f.data.join(iron_auth::AUTH_FILE);
    let garbage = b"this is not a SQLite database, and it is long enough to have a header to read".repeat(64);
    std::fs::write(&path, &garbage).unwrap();
    let _ = std::fs::remove_file(f.data.join("auth.db-wal"));
    match iron_runtime::start(options(&f)).await {
        Err(Error::Refused(message)) => assert!(message.contains("auth.db"), "{message}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the site started on a damaged auth.db"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), garbage, "the damaged store is kept as it was");
}
