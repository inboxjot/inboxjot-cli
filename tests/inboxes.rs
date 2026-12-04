mod support;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

fn inbox() -> Value {
  json!({
    "id": "inb_1",
    "name": "Support",
    "local_part": "support",
    "domain_id": "dom_2",
    "address": "support@inbound.acme.dev",
    "host": "inbound.acme.dev",
    "destination": "webhook",
    "webhook_endpoint": { "id": "whk_1", "name": "App", "url": "https://acme.dev/hooks" },
    "forward_to": null,
    "forward_status": null,
    "forward_approver": null,
    "status": "receiving",
    "paused_at": null,
    "paused_by": null,
    "stats": {
      "received": 12, "failed": 0, "held": 1, "last_message_at": null,
      "received_last_day": 2, "delivered_last_day": 2, "spam_last_day": 0, "avg_delivery_ms": 40
    },
    "created_at": "2026-11-01T10:00:00Z",
    "updated_at": "2026-11-01T10:00:00Z"
  })
}

async fn mount_page(harness: &Harness, route: &str, data: Value) {
  Mock::given(method("GET"))
    .and(path(route))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": data, "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;
}

fn find_body(requests: &[wiremock::Request], verb: &str) -> Value {
  requests
    .iter()
    .find(|request| request.method.as_str() == verb)
    .unwrap()
    .body_json()
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_an_inbox_on_a_receiving_domain_for_a_webhook_url() {
  let harness = Harness::start().await;
  mount_page(
    &harness,
    "/v1/domains",
    json!([
      { "id": "dom_1", "name": "acme.dev", "receiving_host": null },
      { "id": "dom_2", "name": "acme.dev", "receiving_host": "inbound.acme.dev" }
    ]),
  )
  .await;
  mount_page(
    &harness,
    "/v1/webhooks",
    json!([{ "id": "whk_1", "url": "https://acme.dev/hooks" }]),
  )
  .await;
  Mock::given(method("POST"))
    .and(path("/v1/inboxes"))
    .respond_with(ResponseTemplate::new(201).set_body_json(inbox()))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["inboxes", "create", "--address", "support@inbound.acme.dev"])
    .args(["--webhook", "https://acme.dev/hooks", "--name", "Support"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(String::from_utf8(output.stdout).unwrap(), "inb_1\n");
  assert_eq!(
    find_body(&harness.requests().await, "POST"),
    json!({
      "name": "Support", "local_part": "support", "destination": "webhook",
      "domain_id": "dom_2", "webhook_endpoint_id": "whk_1"
    })
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_an_inbox_on_the_shared_address_from_a_local_part() {
  let harness = Harness::start().await;
  Mock::given(method("POST"))
    .and(path("/v1/inboxes"))
    .respond_with(ResponseTemplate::new(201).set_body_json(inbox()))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["inboxes", "create", "--address", "support", "--api"])
    .output()
    .unwrap();

  assert!(output.status.success());
  let requests = harness.requests().await;
  assert_eq!(requests.len(), 1);
  assert_eq!(
    find_body(&requests, "POST"),
    json!({ "name": "support", "local_part": "support", "destination": "api" })
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_an_address_on_a_host_that_does_not_receive() {
  let harness = Harness::start().await;
  mount_page(&harness, "/v1/domains", json!([{ "id": "dom_1", "receiving_host": null }]))
    .await;

  let output = harness
    .inboxjot()
    .args(["inboxes", "create", "--address", "hi@acme.dev", "--api", "--json"])
    .output()
    .unwrap();

  assert!(!output.status.success());
  let error = parse_json(&output.stderr);
  assert_eq!(error["error"]["message"], "No receiving domain uses the host acme.dev.");
  assert!(
    harness
      .requests()
      .await
      .iter()
      .all(|request| request.method.as_str() == "GET")
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn needs_a_destination_and_only_one() {
  let harness = Harness::start().await;

  let missing = harness
    .inboxjot()
    .args(["inboxes", "create", "--address", "support"])
    .output()
    .unwrap();
  assert!(!missing.status.success());
  assert!(
    String::from_utf8(missing.stderr)
      .unwrap()
      .contains("--forward-to, --webhook or --api")
  );

  let both = harness
    .inboxjot()
    .args(["inboxes", "create", "--address", "support", "--api", "--webhook", "whk_1"])
    .output()
    .unwrap();
  assert!(!both.status.success());
  assert!(harness.requests().await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn pauses_an_inbox_found_by_address() {
  let harness = Harness::start().await;
  mount_page(&harness, "/v1/inboxes", json!([inbox()])).await;
  Mock::given(method("PATCH"))
    .and(path("/v1/inboxes/inb_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(inbox()))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["inboxes", "pause", "support@inbound.acme.dev"])
    .output()
    .unwrap();

  assert!(output.status.success());
  let requests = harness.requests().await;
  assert_eq!(
    requests[0].url.query(),
    Some("search=support%40inbound.acme.dev&per_page=100")
  );
  assert_eq!(find_body(&requests, "PATCH"), json!({ "paused": true }));
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_before_deleting_an_inbox() {
  let harness = Harness::start().await;
  Mock::given(method("GET"))
    .and(path("/v1/inboxes/inb_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(inbox()))
    .mount(&harness.server)
    .await;
  Mock::given(method("DELETE"))
    .and(path("/v1/inboxes/inb_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "ok" })))
    .mount(&harness.server)
    .await;

  let refused = harness
    .inboxjot()
    .args(["inboxes", "delete", "inb_1", "--json"])
    .output()
    .unwrap();
  assert!(!refused.status.success());
  assert_eq!(parse_json(&refused.stderr)["error"]["name"], "confirmation_required");
  assert!(
    harness
      .requests()
      .await
      .iter()
      .all(|request| request.method.as_str() == "GET")
  );

  let output = harness
    .inboxjot()
    .args(["inboxes", "delete", "inb_1", "--json", "--yes"])
    .output()
    .unwrap();
  assert!(output.status.success());
  assert_eq!(
    parse_json(&output.stdout),
    json!({ "id": "inb_1", "address": "support@inbound.acme.dev", "deleted": true })
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn resends_the_approval_link_to_the_approver() {
  let harness = Harness::start().await;
  let mut waiting = inbox();
  waiting["destination"] = json!("forward");
  waiting["forward_to"] = json!("team@acme.dev");
  waiting["forward_status"] = json!("awaiting_approval");
  waiting["forward_approver"] = json!({ "id": "usr_1", "name": "Riti Shah" });
  Mock::given(method("POST"))
    .and(path("/v1/inboxes/inb_1/forwarding/resend"))
    .respond_with(ResponseTemplate::new(200).set_body_json(waiting))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["inboxes", "resend-link", "inb_1"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(
    String::from_utf8(output.stderr)
      .unwrap()
      .contains("Sent the approval link to Riti Shah")
  );
}
