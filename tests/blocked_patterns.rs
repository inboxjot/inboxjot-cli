mod support;

use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

fn pattern() -> Value {
  json!({
    "id": "bpt_1",
    "pattern": "*@example.com",
    "description": "Competitor",
    "creator_name": null,
    "created_at": "2026-12-24T10:00:00Z",
    "updated_at": "2026-12-24T10:00:00Z"
  })
}

async fn start() -> Harness {
  let harness = Harness::start().await;
  harness.save_browser_login(i64::MAX);
  Mock::given(method("GET"))
    .and(path("/v1/blocked-patterns"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": [pattern()], "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;
  harness
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_blocked_patterns_by_text() {
  let harness = Harness::start().await;
  harness.save_browser_login(i64::MAX);
  Mock::given(method("GET"))
    .and(path("/v1/blocked-patterns"))
    .and(query_param("query", "compet"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": [pattern()], "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["blocked-patterns", "ls", "--query", "compet"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(
    String::from_utf8(output.stdout).unwrap(),
    "ID\tPattern\tDescription\tCreated\nbpt_1\t*@example.com\tCompetitor\t2026-12-24T10:00:00Z\n"
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn adds_a_pattern_with_a_description() {
  let harness = start().await;
  Mock::given(method("POST"))
    .and(path("/v1/blocked-patterns"))
    .and(body_json(json!({ "pattern": "*@example.com", "description": "Competitor" })))
    .respond_with(ResponseTemplate::new(201).set_body_json(pattern()))
    .expect(1)
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["blocked-patterns", "add", "*@example.com"])
    .args(["--description", "Competitor", "--json"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(parse_json(&output.stdout)["id"], "bpt_1");
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_a_pattern_by_its_text_to_update_and_remove() {
  let harness = start().await;
  Mock::given(method("PATCH"))
    .and(path("/v1/blocked-patterns/bpt_1"))
    .and(body_json(json!({ "description": "" })))
    .respond_with(ResponseTemplate::new(200).set_body_json(pattern()))
    .expect(1)
    .mount(&harness.server)
    .await;
  Mock::given(method("DELETE"))
    .and(path("/v1/blocked-patterns/bpt_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "ok" })))
    .expect(1)
    .mount(&harness.server)
    .await;

  for args in [
    ["update", "*@Example.com", "--description", ""].as_slice(),
    &["rm", "*@example.com", "--yes"],
  ] {
    let output = harness
      .inboxjot()
      .arg("blocked-patterns")
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  }
}

#[tokio::test(flavor = "multi_thread")]
async fn names_a_pattern_that_is_not_blocked() {
  let harness = start().await;

  let output = harness
    .inboxjot()
    .args(["blocked-patterns", "remove", "*@other.com", "--yes", "--json"])
    .output()
    .unwrap();

  assert!(!output.status.success());
  assert_eq!(parse_json(&output.stderr)["error"]["name"], "not_found");
}
