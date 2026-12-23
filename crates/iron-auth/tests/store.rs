use iron_auth::{check_name, password, source_key, Attempt, Auth, Error, Refused, Store, Weakness, AUTH_FILE};
use iron_domain::auth::{Actor, Role, FREE_FAILURES};
use iron_domain::time::Millis;
use iron_testkit::dir::TempDir;
use iron_testkit::repo::vector;
use iron_testkit::time::{at, T0};
use serde_json::Value as J;

const GOOD: &str = "tractor-silo-47";

fn built(j: &J) -> String {
    match j {
        J::String(s) => s.clone(),
        J::Object(o) => {
            let times = usize::try_from(o["times"].as_u64().unwrap()).unwrap();
            o["repeat"].as_str().unwrap().repeat(times) + o.get("then").and_then(J::as_str).unwrap_or("")
        }
        other => panic!("not a password: {other}"),
    }
}

fn attempt(user: &str, password: &str) -> Attempt {
    Attempt { user: user.to_string(), password: password.to_string(), source: "192.0.2.7".to_string() }
}

fn with_anna() -> Auth {
    let mut store = Store::open_in_memory().unwrap();
    store.add("anna", Role::Operator, GOOD).unwrap();
    Auth::new(store)
}

#[test]
fn req_sec_009_a_new_password_is_refused_when_short_long_the_name_or_common() {
    let v = vector("auth.yaml");
    for case in v["passwords"].as_array().unwrap() {
        let got = match password::check(case["user"].as_str().unwrap(), &built(&case["password"])) {
            Ok(()) => "accepted",
            Err(weakness) => weakness.code(),
        };
        assert_eq!(got, case["expect"], "{case}");
    }
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(store.add("anna", Role::Viewer, "password"), Err(Error::Password(Weakness::Common)));
    store.add("anna", Role::Viewer, GOOD).unwrap();
    assert_eq!(store.set_password("anna", "barn-7x"), Err(Error::Password(Weakness::TooShort)));
}

#[test]
fn req_sec_007_users_live_in_auth_db_with_an_argon2id_hash_at_the_owasp_minimum() {
    let dir = TempDir::new("auth-store");
    let path = dir.join(AUTH_FILE);
    let mut store = Store::open(&path).unwrap();
    store.add("anna", Role::Engineer, GOOD).unwrap();
    for bad in ["", "Anna", "local", "a b", &"a".repeat(33)] {
        assert_eq!(store.add(bad, Role::Viewer, GOOD), Err(Error::Name(bad.to_string())), "{bad:?}");
    }
    assert!(check_name(&"a".repeat(32)).is_ok() && check_name("anna.k_1-2").is_ok());
    assert!(matches!(store.add("anna", Role::Viewer, GOOD), Err(Error::Exists(_))));
    drop(store);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let hash: String = conn.query_row("SELECT password_hash FROM users WHERE name = 'anna'", [], |r| r.get(0)).unwrap();
    assert!(hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{hash}");
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.windows(GOOD.len()).any(|w| w == GOOD.as_bytes()), "the password itself is never stored");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.users().unwrap(), vec![iron_auth::User { name: "anna".into(), role: Role::Engineer }]);
}

#[test]
fn req_sec_010_with_no_user_a_login_is_refused_as_no_users() {
    let auth = Auth::new(Store::open_in_memory().unwrap());
    assert!(!auth.has_users().unwrap());
    assert_eq!(auth.login(&attempt("admin", "admin"), at(T0)), Err(Refused::NoUsers));
}

#[test]
fn req_sec_011_a_correct_pair_starts_a_session_and_a_wrong_or_unknown_one_gets_the_same_refusal() {
    let auth = with_anna();
    let login = auth.login(&attempt("anna", GOOD), at(T0)).unwrap();
    assert_eq!(login.actor, Actor { identity: "anna".into(), role: Role::Operator });
    assert_eq!(login.token.as_str().len(), 32, "128 bits as hex");
    assert_eq!(auth.session(&login.token, at(T0)).unwrap(), Some(login.actor.clone()));
    let again = auth.login(&attempt("anna", GOOD), at(T0)).unwrap();
    assert_ne!(again.token, login.token, "every login is a new session");
    assert_eq!(auth.login(&attempt("anna", "wrong-password"), at(T0)), Err(Refused::Failed));
    assert_eq!(auth.login(&attempt("nobody", GOOD), at(T0)), Err(Refused::Failed));
}

#[test]
fn req_sec_013_logout_ends_only_its_own_session() {
    let auth = with_anna();
    let now = at(T0);
    let first = auth.login(&attempt("anna", GOOD), now).unwrap().token;
    let second = auth.login(&attempt("anna", GOOD), now).unwrap().token;
    auth.logout(&first).unwrap();
    assert_eq!(auth.session(&first, now).unwrap(), None);
    assert!(auth.session(&second, now).unwrap().is_some());
}

#[test]
fn req_sec_013_changes_made_by_iron_user_reach_the_sessions_of_a_running_server() {
    let dir = TempDir::new("auth-changes");
    let path = dir.join(AUTH_FILE);
    let mut cli = Store::open(&path).unwrap();
    cli.add("anna", Role::Operator, GOOD).unwrap();
    cli.add("bo", Role::Viewer, GOOD).unwrap();
    let server = Auth::new(Store::open(&path).unwrap());
    let now = at(T0);
    let anna = server.login(&attempt("anna", GOOD), now).unwrap().token;
    let bo = server.login(&attempt("bo", GOOD), now).unwrap().token;
    cli.set_role("anna", Role::Engineer).unwrap();
    assert_eq!(server.session(&anna, now).unwrap().map(|a| a.role), Some(Role::Engineer), "a role change applies at the next request");
    cli.set_password("anna", "a-new-long-phrase").unwrap();
    assert_eq!(server.session(&anna, now).unwrap(), None, "a password change ends every session of the user");
    assert!(server.session(&bo, now).unwrap().is_some());
    cli.remove("bo").unwrap();
    assert_eq!(server.session(&bo, now).unwrap(), None, "removing a user ends their sessions");
    assert!(matches!(cli.remove("bo"), Err(Error::Unknown(_))));
}

#[test]
fn req_sec_012_an_operator_session_ends_after_twelve_idle_hours_and_activity_keeps_it() {
    let auth = with_anna();
    let token = auth.login(&attempt("anna", GOOD), at(T0)).unwrap().token;
    let hour = Millis::from_hours(1);
    assert!(auth.session(&token, at(T0).saturating_add(hour.saturating_mul(11))).unwrap().is_some());
    assert!(auth.session(&token, at(T0).saturating_add(hour.saturating_mul(22))).unwrap().is_some(), "activity at 11 h kept it");
    assert_eq!(auth.session(&token, at(T0).saturating_add(hour.saturating_mul(35))).unwrap(), None);
}

#[test]
fn req_sec_012_a_clock_set_back_never_lengthens_a_session() {
    let hours = |n: i64| at(T0).saturating_add(Millis::from_hours(n));
    let auth = with_anna();
    let token = auth.login(&attempt("anna", GOOD), hours(0)).unwrap().token;
    assert!(auth.session(&token, hours(10)).unwrap().is_some());
    assert!(auth.valid(&token, hours(2)).unwrap().is_some(), "a clock set back eight hours keeps the session");
    assert!(auth.valid(&token, hours(13)).unwrap().is_some());
    assert_eq!(auth.valid(&token, hours(14)).unwrap(), None, "idle for twelve hours since the clock was set back");

    let unseen = auth.login(&attempt("anna", GOOD), hours(48)).unwrap().token;
    let token = auth.login(&attempt("anna", GOOD), hours(48)).unwrap().token;
    assert_eq!(auth.valid(&token, hours(47)).unwrap(), None, "its age cannot be told");
    assert_eq!(auth.valid(&token, hours(49)).unwrap(), None, "an ended session stays ended");
    auth.login(&attempt("anna", GOOD), hours(47)).unwrap();
    assert_eq!(auth.valid(&unseen, hours(49)).unwrap(), None, "a login clears the sessions of the future");
}

#[test]
fn req_sec_014_failures_are_counted_per_name_and_address_and_survive_a_restart() {
    let dir = TempDir::new("auth-throttle");
    let path = dir.join(AUTH_FILE);
    Store::open(&path).unwrap().add("anna", Role::Operator, GOOD).unwrap();
    let auth = Auth::new(Store::open(&path).unwrap());
    let now = at(T0);
    for _ in 0..FREE_FAILURES {
        assert_eq!(auth.login(&attempt("anna", "wrong-password"), now), Err(Refused::Failed));
    }
    assert_eq!(auth.login(&attempt("anna", GOOD), now), Err(Refused::Throttled(Millis::from_secs(30))), "the right password waits too");
    let elsewhere = Attempt { source: "192.0.2.8".into(), ..attempt("anna", GOOD) };
    assert!(auth.login(&elsewhere, now).is_ok(), "another address is not delayed");
    for _ in 0..FREE_FAILURES {
        assert_eq!(auth.login(&attempt("ghost", "wrong-password"), now), Err(Refused::Failed));
    }
    assert!(
        matches!(auth.login(&attempt("ghost", "wrong-password"), now), Err(Refused::Throttled(_))),
        "an unknown name is throttled alike"
    );
    drop(auth);
    let restarted = Auth::new(Store::open(&path).unwrap());
    let later = now.saturating_add(Millis::from_secs(10));
    assert_eq!(
        restarted.login(&attempt("anna", GOOD), later),
        Err(Refused::Throttled(Millis::from_secs(20))),
        "refusals neither count nor extend"
    );
    assert!(
        restarted.login(&attempt("anna", GOOD), now.saturating_add(Millis::from_secs(30))).is_ok(),
        "the wait ends and a success resets"
    );
    assert_eq!(restarted.login(&attempt("anna", "wrong-password"), now.saturating_add(Millis::from_secs(31))), Err(Refused::Failed));
}

#[test]
fn req_sec_014_an_ipv6_source_counts_by_its_64_and_a_mapped_ipv4_as_ipv4() {
    assert_eq!(source_key("2001:db8:1:2:aaaa::1".parse().unwrap()), source_key("2001:db8:1:2:bbbb::9".parse().unwrap()));
    assert_ne!(source_key("2001:db8:1:2::1".parse().unwrap()), source_key("2001:db8:1:3::1".parse().unwrap()));
    assert_eq!(source_key("::ffff:192.0.2.7".parse().unwrap()), "192.0.2.7");
}

#[test]
fn req_sec_014_concurrent_wrong_logins_of_a_pair_get_no_guess_beyond_the_fifth() {
    let auth = std::sync::Arc::new(with_anna());
    let now = at(T0);
    for _ in 1..FREE_FAILURES {
        assert_eq!(auth.login(&attempt("anna", "wrong-password"), now), Err(Refused::Failed));
    }
    let racers = 4;
    let start = std::sync::Arc::new(std::sync::Barrier::new(racers));
    let logins: Vec<_> = (0..racers)
        .map(|_| {
            let (auth, start) = (auth.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                auth.login(&attempt("anna", "wrong-password"), now)
            })
        })
        .collect();
    let answers: Vec<_> = logins.into_iter().map(|l| l.join().unwrap()).collect();
    let checked = answers.iter().filter(|a| **a == Err(Refused::Failed)).count();
    assert_eq!(checked, 1, "only the fifth guess has its password checked: {answers:?}");
}
