#![no_main]

use iron_command::journal::MAX_COMMAND_NAME;
use iron_command::request::{parse, MAX_REQUEST_ID};
use iron_domain::Value;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    match parse(data) {
        Ok(request) => {
            assert!((1..=MAX_COMMAND_NAME).contains(&request.command.len()));
            assert!((1..=MAX_REQUEST_ID).contains(&request.request_id.len()));
            assert!(request.request_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            if let Value::Number(n) = request.value {
                assert!(n.is_finite(), "a request carried {n}");
            }
            let again = serde_json::json!({
                "command": request.command,
                "value": match request.value { Value::Number(n) => serde_json::json!(n), Value::Bool(b) => serde_json::json!(b) },
                "request_id": request.request_id,
                "confirmed": request.confirmed,
                "mark": request.mark,
            });
            assert_eq!(parse(again.to_string().as_bytes()), Ok(request), "a parsed request reads the same when written out again");
        }
        Err(e) => assert!(matches!(e.code, "bad_body" | "request_id") && !e.message.is_empty()),
    }
});
