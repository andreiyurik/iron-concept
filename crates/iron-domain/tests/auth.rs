use iron_domain::alarm_state::Action;
use iron_domain::auth::{records_activity, retry_after_secs, throttled_for, Role, Session};
use iron_domain::time::Millis;
use iron_testkit::repo::vector;
use iron_testkit::time::at;
use serde_json::Value as J;

fn role(j: &J) -> Role {
    Role::parse(j.as_str().unwrap()).unwrap_or_else(|| panic!("unknown role {j}"))
}

fn minimum(action: &J) -> Role {
    if let Some(required) = action.get("command_requires") {
        return role(required);
    }
    let reason = String::new();
    match action.as_str().unwrap() {
        "read" => Role::Viewer,
        "acknowledge" => Action::Acknowledge.minimum_role(),
        "shelve" => Action::Shelve { duration: Millis::from_mins(1), reason }.minimum_role(),
        "unshelve" => Action::Unshelve.minimum_role(),
        "remove_from_service" => Action::RemoveFromService { reason }.minimum_role(),
        "return_to_service" => Action::ReturnToService.minimum_role(),
        other => panic!("unknown action {other}"),
    }
}

fn cases<'a>(v: &'a J, key: &str) -> &'a Vec<J> {
    v[key].as_array().unwrap_or_else(|| panic!("no {key} in conformance/auth.yaml"))
}

#[test]
fn req_sec_005_a_role_is_permitted_exactly_when_it_is_at_least_the_actions_minimum() {
    let v = vector("auth.yaml");
    let roles: Vec<Role> = v["roles"].as_array().unwrap().iter().map(role).collect();
    assert_eq!(roles, Role::ALL);
    for case in cases(&v, "permits") {
        let needed = minimum(&case["action"]);
        let got: Vec<bool> = roles.iter().map(|r| r.permits(needed)).collect();
        let want: Vec<bool> = case["allowed"].as_array().unwrap().iter().map(|b| b.as_bool().unwrap()).collect();
        assert_eq!(got, want, "{case}");
    }
}

#[test]
fn req_sec_012_a_session_ends_idle_for_those_who_act_and_at_its_lifetime_for_everyone() {
    let v = vector("auth.yaml");
    for case in cases(&v, "sessions") {
        let ms = |k: &str| at(case[k].as_i64().unwrap());
        let got = match Session::at(role(&case["role"]), ms("login"), ms("activity"), ms("now")) {
            Session::Valid => "valid",
            Session::Idle => "idle",
            Session::Lifetime => "lifetime",
        };
        assert_eq!(got, case["expect"], "{case}");
    }
    for case in cases(&v, "activity") {
        let got = records_activity(at(case["recorded"].as_i64().unwrap()), at(case["now"].as_i64().unwrap()));
        assert_eq!(J::Bool(got), case["records"], "{case}");
    }
}

#[test]
fn req_sec_014_failed_logins_of_a_pair_wait_thirty_seconds_doubling_to_fifteen_minutes() {
    let v = vector("auth.yaml");
    for case in cases(&v, "throttle") {
        let failures = u32::try_from(case["failures"].as_u64().unwrap()).unwrap();
        let now = at(case["now"].as_i64().unwrap());
        let wait = case["last_failure"].as_i64().and_then(|last| throttled_for(failures, at(last), now));
        let got = wait.map_or_else(|| J::from("allowed"), |w| serde_json::json!({ "refused": retry_after_secs(w) }));
        assert_eq!(got, case["expect"], "{case}");
    }
}
