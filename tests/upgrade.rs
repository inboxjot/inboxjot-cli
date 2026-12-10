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

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn fails_when_the_package_manager_installs_nothing_new() {
  use std::os::unix::fs::PermissionsExt;

  let harness = Harness::start().await;
  let body = json!({ "latest": "99.0.0" });
  mount_latest(&harness, ResponseTemplate::new(200).set_body_json(body)).await;
  let bin = harness.config_dir.path().join("bin");
  std::fs::create_dir_all(&bin).unwrap();
  let npm = bin.join("npm");
  std::fs::write(&npm, "#!/bin/sh\nexit 0\n").unwrap();
  std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();
  let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());

  let output = harness
    .inboxjot()
    .env("INBOXJOT_REGISTRY_URL", harness.server.uri())
    .env("INBOXJOT_MANAGED_BY_NPM", "1")
    .env("PATH", path)
    .args(["upgrade", "--json"])
    .output()
    .unwrap();

  assert!(!output.status.success());
  let error: Value = serde_json::from_slice(&output.stderr).unwrap();
  assert_eq!(error["error"]["name"], "upgrade_unchanged");
  assert_eq!(error["error"]["message"], format!("The Inboxjot CLI is still {VERSION}."));
}
