mod support;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

const VERSION: &str = env!("CARGO_PKG_VERSION");

async fn mount_latest(harness: &Harness, response: ResponseTemplate) {
  Mock::given(method("GET"))
    .and(path("/-/package/@inboxjot/cli/dist-tags"))
    .respond_with(response)
    .mount(&harness.server)
    .await;
}

async fn run_upgrade(harness: &Harness) -> (std::process::Output, Value) {
  let output = harness
    .inboxjot()
    .env("INBOXJOT_REGISTRY_URL", harness.server.uri())
    .args(["upgrade", "--json"])
    .output()
    .unwrap();
  let report = parse_json(&output.stdout);
  (output, report)
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_nothing_when_the_cli_is_current() {
  let harness = Harness::start().await;
  let body = json!({ "latest": VERSION });
  mount_latest(&harness, ResponseTemplate::new(200).set_body_json(body)).await;

  let (output, report) = run_upgrade(&harness).await;

  assert!(output.status.success());
  assert_eq!(report["status"], "up_to_date");
  assert_eq!(report["version"], VERSION);
  assert_eq!(report["latest_version"], VERSION);
  assert_eq!(report["commands"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn prints_both_commands_for_an_unknown_install() {
  let harness = Harness::start().await;
  let body = json!({ "latest": "99.0.0" });
  mount_latest(&harness, ResponseTemplate::new(200).set_body_json(body)).await;

  let (output, report) = run_upgrade(&harness).await;

  assert!(output.status.success());
  assert_eq!(report["status"], "manual");
  assert_eq!(report["install_method"], "unknown");
  assert_eq!(report["latest_version"], "99.0.0");
  assert_eq!(
    report["commands"],
    json!(["npm install -g @inboxjot/cli@latest", "brew upgrade inboxjot/tap/inboxjot"])
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn still_lists_the_commands_when_the_registry_fails() {
  let harness = Harness::start().await;
  mount_latest(&harness, ResponseTemplate::new(503)).await;

  let (output, report) = run_upgrade(&harness).await;

  assert!(output.status.success());
  assert_eq!(report["status"], "manual");
  assert_eq!(report["latest_version"], Value::Null);
}
