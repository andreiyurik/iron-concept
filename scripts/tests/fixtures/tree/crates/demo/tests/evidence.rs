#[test]
#[ignore]
fn req_aaa_010_an_ignored_test() {}

#[test]
#[ignore = "flaky"]
fn req_aaa_010_an_ignored_test_with_a_reason() {}

fn req_aaa_011_a_plain_function() {}

#[tokio::test(flavor = "multi_thread")]
async fn req_aaa_012_an_async_test() {}

// #[test]
// fn req_aaa_013_a_commented_out_test() {}

/*
#[test]
fn req_aaa_013_a_test_in_a_block_comment() {}
*/

#[test]
fn a_test_whose_string_mentions_a_name() {
    let _ = "#[test] fn req_aaa_013_inside_a_string() {}";
    let _ = r#"#[test] fn req_aaa_013_inside_a_raw_string() {}"#;
}
