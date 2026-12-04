mod support;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

fn message() -> Value {
  json!({
    "id": "msg_1",
    "inbox_id": "inb_1",
    "inbox_name": "Support",
    "thread_id": "thr_1",
    "recipient": "support@inbound.acme.dev",
    "from": { "email": "riti@example.com", "name": "Riti" },
    "subject": "Order 4821 arrived damaged",
    "preview": "The box was crushed.",
    "status": "stored",
    "status_reason": null,
    "tags": [],
    "attachment_count": 2,
    "size": 50210,
    "received_at": "2026-11-20T09:14:02Z",
    "to": ["support@inbound.acme.dev"],
    "cc": [],
    "reply_to": [],
    "message_id": "<a@mail.example.com>",
    "in_reply_to": null,
    "references": [],
    "text": "The box was crushed.",
    "html": "<p>The box was crushed.</p>",
    "reply_text": "The box was crushed.",
    "headers": [],
    "authentication": { "spf": "pass", "dkim": "pass", "dmarc": "pass" },
    "spam": "pass",
    "virus": "pass",
    "attachments": [
      { "id": "att_1", "filename": "../photo.jpg", "content_type": "image/jpeg", "size": 4, "content_id": null, "disposition": "attachment", "blocked": false },
      { "id": "att_2", "filename": "invoice.exe", "content_type": "application/octet-stream", "size": 9, "content_id": null, "disposition": "attachment", "blocked": true }
    ],
    "deliveries": [],
    "forward": null,
    "previous_id": null,
    "next_id": null
  })
}

async fn mount_message(harness: &Harness) {
  Mock::given(method("GET"))
    .and(path("/v1/messages/msg_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(message()))
    .mount(&harness.server)
    .await;
}

async fn mount_download(harness: &Harness, route: &str, file: &str, body: &str) {
  let location =
    format!("{}/storage/{file}?X-Amz-Signature=secret", harness.server.uri());
  Mock::given(method("GET"))
    .and(path(route))
    .respond_with(ResponseTemplate::new(302).insert_header("location", location.as_str()))
    .mount(&harness.server)
    .await;
  Mock::given(method("GET"))
    .and(path(format!("/storage/{file}")))
    .respond_with(ResponseTemplate::new(200).set_body_string(body))
    .mount(&harness.server)
    .await;
}

fn assert_storage_gets_no_key(requests: &[wiremock::Request]) {
  let storage: Vec<_> = requests
    .iter()
    .filter(|request| request.url.path().starts_with("/storage/"))
    .collect();
  assert!(!storage.is_empty());
  assert!(
    storage
      .iter()
      .all(|request| !request.headers.contains_key("authorization"))
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn prints_the_fields_and_text_of_a_message() {
  let harness = Harness::start().await;
  mount_message(&harness).await;

  let output = harness
    .inboxjot()
    .args(["messages", "inspect", "msg_1"])
    .output()
    .unwrap();
  assert!(output.status.success());
  let stdout = String::from_utf8(output.stdout).unwrap();
  assert!(stdout.starts_with("ID              msg_1\n"));
  assert!(stdout.contains("SPF             pass\n"));
  assert!(stdout.ends_with("\nThe box was crushed.\n"));

  let html = harness
    .inboxjot()
    .args(["messages", "inspect", "msg_1", "--html"])
    .output()
    .unwrap();
  assert_eq!(String::from_utf8(html.stdout).unwrap(), "<p>The box was crushed.</p>\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn saves_the_raw_message_without_the_api_key_and_never_overwrites() {
  let harness = Harness::start().await;
  mount_download(
    &harness,
    "/v1/messages/msg_1/raw",
    "raw.eml",
    "From: riti@example.com\r\n",
  )
  .await;
  let folder = tempfile::tempdir().unwrap();
  let file = folder.path().join("message.eml");

  let output = harness
    .inboxjot()
    .args(["messages", "raw", "msg_1", "-o"])
    .arg(&file)
    .args(["--debug"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(std::fs::read_to_string(&file).unwrap(), "From: riti@example.com\r\n");
  assert!(!String::from_utf8(output.stderr).unwrap().contains("X-Amz-Signature"));
  assert_storage_gets_no_key(&harness.requests().await);

  let again = harness
    .inboxjot()
    .args(["messages", "raw", "msg_1", "--json", "-o"])
    .arg(&file)
    .output()
    .unwrap();
  assert!(!again.status.success());
  assert_eq!(parse_json(&again.stderr)["error"]["name"], "file_exists");

  let default = harness
    .inboxjot()
    .current_dir(folder.path())
    .args(["messages", "raw", "msg_1"])
    .output()
    .unwrap();
  assert!(default.status.success());
  assert!(folder.path().join("msg_1.eml").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_attachments_and_skips_blocked_files() {
  let harness = Harness::start().await;
  mount_message(&harness).await;
  mount_download(&harness, "/v1/messages/msg_1/attachments/att_1", "photo.jpg", "JPEG")
    .await;
  let folder = tempfile::tempdir().unwrap();

  let output = harness
    .inboxjot()
    .args(["messages", "attachments", "download", "msg_1", "--json", "-o"])
    .arg(folder.path())
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  let saved = parse_json(&output.stdout);
  assert_eq!(saved["data"].as_array().unwrap().len(), 1);
  assert_eq!(std::fs::read_to_string(folder.path().join("photo.jpg")).unwrap(), "JPEG");
  let requests = harness.requests().await;
  assert!(!requests.iter().any(|request| request.url.path().ends_with("att_2")));
  assert_storage_gets_no_key(&requests);
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_before_sending_a_reply() {
  let harness = Harness::start().await;
  mount_message(&harness).await;
  Mock::given(method("POST"))
    .and(path("/v1/messages/msg_1/reply"))
    .respond_with(ResponseTemplate::new(202).set_body_json(json!({ "id": "eml_9" })))
    .mount(&harness.server)
    .await;
  let reply =
    ["messages", "reply", "msg_1", "--from", "support@acme.dev", "--text", "On it."];

  let refused = harness.inboxjot().args(reply).arg("--json").output().unwrap();
  assert!(!refused.status.success());
  let error = parse_json(&refused.stderr);
  assert_eq!(
    error["error"]["message"],
    "Send this reply to riti@example.com? Add --yes to confirm."
  );

  let output = harness.inboxjot().args(reply).arg("--yes").output().unwrap();
  assert!(output.status.success());
  assert_eq!(String::from_utf8(output.stdout).unwrap(), "eml_9\n");
  let requests = harness.requests().await;
  let posts: Vec<_> = requests
    .iter()
    .filter(|request| request.method.as_str() == "POST")
    .collect();
  assert_eq!(posts.len(), 1);
  assert_eq!(
    posts[0].body_json::<Value>().unwrap(),
    json!({ "from": "support@acme.dev", "text": "On it." })
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_a_message_and_filters_the_list_by_inbox() {
  let harness = Harness::start().await;
  Mock::given(method("PATCH"))
    .and(path("/v1/messages/msg_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(message()))
    .mount(&harness.server)
    .await;
  Mock::given(method("GET"))
    .and(path("/v1/messages"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": [message()], "total": 1, "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["messages", "tag", "msg_1", "--add", "billing,urgent", "--remove", "new"])
    .output()
    .unwrap();
  assert!(output.status.success());

  let list = harness
    .inboxjot()
    .args(["messages", "list", "--inbox", "inb_1", "--status", "held,failed"])
    .output()
    .unwrap();
  assert!(list.status.success());

  let requests = harness.requests().await;
  assert_eq!(
    requests[0].body_json::<Value>().unwrap(),
    json!({ "add_tags": ["billing", "urgent"], "remove_tags": ["new"] })
  );
  assert_eq!(
    requests[1].url.query(),
    Some("status=held%2Cfailed&inbox_id=inb_1&per_page=50")
  );
}
