mod common;

use common::{eventually, fixture, options, request, Answer, Captured, Fixture, NOTIFY_TAGS};
use iron_auth::{Store, AUTH_FILE};
use iron_domain::time::Timestamp;
use iron_testkit::store::single_i64;
use serde_json::json;
use std::net::SocketAddr;

const COMMANDS: &str = "plant:\n  valve: { target: \"modbus://plc_01/coil/1\", type: bool }\n";

const ECHO: &str = "  echo: { source: \"modbus://plc_01/coil/1\", simulate: \"cycle:10s:false:true\", type: bool }\n";

fn log() -> &'static Captured {
    static LOG: std::sync::OnceLock<Captured> = std::sync::OnceLock::new();
    LOG.get_or_init(|| Captured::install(Vec::new()))
}

fn plant(what: &str) -> Fixture {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (tags, connections) = (format!("{NOTIFY_TAGS}{ECHO}"), common::connections(closed));
    let f = fixture(
        what,
        &[("config/tags/plant.yaml", &tags), ("config/commands/plant.yaml", COMMANDS), ("config/connections.yaml", &connections)],
    );
    common::add_user(&f, "anna", iron_domain::auth::Role::Admin);
    f
}

fn store(f: &Fixture) -> Store {
    Store::open(&f.data.join(AUTH_FILE)).unwrap()
}

fn now() -> Timestamp {
    Timestamp::from_epoch_ms(common::now_ms())
}

fn issue(f: &Fixture, name: &str) -> String {
    format!("Bearer {}", store(f).add_read_token(name, now()).unwrap().reveal())
}

async fn with(a: SocketAddr, bearer: &str, method: &str, path: &str, more: &[(&str, &str)]) -> Answer {
    let headers = [&[("Authorization", bearer), ("Content-Type", "application/json")], more].concat();
    request(a, method, path, &headers, Some("{}")).await
}

fn code(answer: &Answer) -> (u16, String) {
    (answer.status, answer.json()["error"]["code"].as_str().unwrap_or_default().to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_023_a_read_token_reads_and_changes_nothing_on_any_route_even_where_everyone_else_is_admin() {
    let log = log();
    for sim in [true, false] {
        let f = plant(&format!("token-routes-{sim}"));
        let bearer = issue(&f, "reader");
        let mut o = options(&f);
        o.sim = sim;
        let site = iron_runtime::start(o).await.unwrap();
        let a = site.address;
        for path in ["/api/v1/tags", "/api/v1/current", "/api/v1/alarms", "/api/v1/commands"] {
            assert_eq!(with(a, &bearer, "GET", path, &[]).await.status, 200, "{path}");
        }
        assert_eq!(with(a, &bearer, "GET", "/api/v1/session", &[]).await.json(), json!({ "identity": "token:reader", "role": "viewer" }));
        if sim {
            eventually("the level alarm", || async {
                let alarms = with(a, &bearer, "GET", "/api/v1/alarms", &[]).await.json();
                (common::plant_alarms(&alarms)[0]["state"] == "UNACK_ACTIVE").then_some(())
            })
            .await;
        }
        for path in [
            "/api/v1/alarms/plant.level/high/acknowledge",
            "/api/v1/alarms/plant.level/high/shelve",
            "/api/v1/commands",
            "/api/v1/manual",
            "/api/v1/login",
            "/api/v1/logout",
            "/api/v1/dev/edits",
            "/api/v1/a/route/added/later",
        ] {
            for method in ["POST", "PUT", "PATCH", "DELETE"] {
                let refused = with(a, &bearer, method, path, &[]).await;
                assert_eq!(code(&refused), (403, "read_only_token".into()), "{method} {path}");
            }
        }
        let upgrade = [
            ("Connection", "Upgrade, close"),
            ("Upgrade", "websocket"),
            ("Sec-WebSocket-Version", "13"),
            ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ];
        let feed = tokio::time::timeout(std::time::Duration::from_secs(5), with(a, &bearer, "GET", "/api/v1/ws", &upgrade)).await;
        assert_eq!(code(&feed.expect("a refusal, not an open feed")), (403, "read_only_token".into()));
        if sim {
            let alarms = with(a, &bearer, "GET", "/api/v1/alarms", &[]).await.json();
            assert_eq!(common::plant_alarms(&alarms)[0]["unacknowledged"], true);
        }
        site.shutdown().await.unwrap();
    }
    let text = log.text();
    assert!(text.contains("identity=token:reader source=127.0.0.1"), "a refused write is in the log: {text}");
    assert!(!text.contains("iron_read_"), "no token is in the log");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_022_024_a_token_is_stored_hashed_audited_throttled_and_gone_when_revoked() {
    let log = log();
    let f = plant("token-life");
    let bearer = issue(&f, "reader");
    let db = f.data.join(AUTH_FILE);
    let mut o = options(&f);
    o.sim = true;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    assert!(store(&f).read_tokens().unwrap()[0].last_used.is_none());
    assert_eq!(with(a, &bearer, "GET", "/api/v1/tags", &[]).await.status, 200);
    let (used, from) = store(&f).read_tokens().unwrap()[0].last_used.clone().unwrap();
    assert!(now().saturating_since(used).as_ms() < 60_000 && from == "127.0.0.1");
    let secret = bearer.strip_prefix("Bearer iron_read_").unwrap();
    for file in std::fs::read_dir(&f.data).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()) {
        let bytes = std::fs::read(&file).unwrap();
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "the token is in {}", file.display());
    }
    store(&f).revoke_read_token("reader", now()).unwrap();
    assert_eq!(code(&with(a, &bearer, "GET", "/api/v1/tags", &[]).await), (401, "bad_token".into()), "no fallback to local");
    assert!(store(&f).add_read_token("reader", now()).is_err(), "a name is never used twice");
    assert!(store(&f).read_tokens().unwrap()[0].revoked.is_some(), "a revoked token stays listed");
    let good = issue(&f, "second");
    for wrong in
        ["Bearer iron_read_", "bearer iron_read_nonsense", "Bearer iron_read_00000000000000000000000000000000", "Bearer  iron_read_x"]
    {
        assert_eq!(code(&with(a, wrong, "GET", "/api/v1/health", &[]).await), (401, "bad_token".into()), "{wrong}");
    }
    let throttled = with(a, "Bearer iron_read_nonsense", "GET", "/api/v1/tags", &[]).await;
    assert_eq!(code(&throttled), (429, "token_throttled".into()));
    assert!(throttled.header("retry-after").is_some());
    assert!(log.text().contains("throttled source=127.0.0.1"), "a throttled refusal is in the log");
    assert_eq!(with(a, &good, "GET", "/api/v1/tags", &[]).await.status, 200, "a valid token is not held up by another's failures");
    assert_eq!(single_i64(&db, "SELECT count(*) FROM login_failures"), 1);
    let two = request(a, "GET", "/api/v1/tags", &[("Authorization", &good), ("Authorization", &good)], None).await;
    assert_eq!(two.status, 429, "two read tokens are none");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_023_a_foreign_authorization_header_leaves_logins_and_the_ui_alone_and_a_cookie_lends_a_token_nothing() {
    let f = plant("token-foreign");
    let bearer = issue(&f, "reader");
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let cookie = common::login(a, "anna").await;
    for foreign in ["Basic YTpi", "Bearer eyJhbGciOiJIUzI1NiJ9.e30.x", "Negotiate abc", "Bearer"] {
        for _ in 0..8 {
            assert_eq!(with(a, foreign, "GET", "/", &[]).await.status, 200, "{foreign}: static files");
            let session = with(a, foreign, "GET", "/api/v1/session", &[("Cookie", &cookie)]).await;
            assert_eq!(session.json()["identity"], "anna", "{foreign}: {}", session.body);
        }
        assert_eq!(code(&with(a, foreign, "GET", "/api/v1/tags", &[]).await), (401, "unauthenticated".into()), "{foreign}");
    }
    let headers = [("Authorization", "Basic YTpi"), ("Authorization", bearer.as_str())];
    assert_eq!(request(a, "GET", "/api/v1/session", &headers, None).await.json()["identity"], "token:reader");
    let write = with(a, &bearer, "POST", "/api/v1/commands", &[("Cookie", &cookie)]).await;
    assert_eq!(code(&write), (403, "read_only_token".into()), "an admin's cookie does not turn a token into a login");
    assert_eq!(with(a, &bearer, "GET", "/api/v1/session", &[("Cookie", &cookie)]).await.json()["role"], "viewer");
    site.shutdown().await.unwrap();
}
