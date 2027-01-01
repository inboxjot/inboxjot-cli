mod support;

use std::path::Path;

use serde_json::{Value, json};
use tempfile::TempDir;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

const BASE: &str = "2026-12-01T10:00:00.000Z";

fn etag(updated_at: &str) -> String {
  format!("\"{updated_at}\"")
}

fn template(id: &str, name: &str, editor: &str, updated_at: &str) -> Value {
  json!({
    "id": id,
    "name": name,
    "from": "Acme <hello@acme.com>",
    "reply_to": null,
    "subject": "Welcome to Acme",
    "preheader": "",
    "editor": editor,
    "html": "<p>Hi</p>",
    "text": "Hi",
    "text_mode": "generated",
    "has_unpublished_changes": true,
    "updated_at": updated_at,
    "etag": etag(updated_at)
  })
}

async fn mount_templates(harness: &Harness, templates: &[Value]) {
  let items: Vec<Value> = templates
    .iter()
    .map(|template| json!({ "id": template["id"], "name": template["name"], "updated_at": template["updated_at"] }))
    .collect();
  Mock::given(method("GET"))
    .and(path("/v1/templates"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": items, "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;
  for template in templates {
    let id = template["id"].as_str().unwrap();
    Mock::given(method("GET"))
      .and(path(format!("/v1/templates/{id}")))
      .respond_with(ResponseTemplate::new(200).set_body_json(template))
      .mount(&harness.server)
      .await;
  }
}

fn read_manifest(dir: &Path, name: &str) -> Value {
  let text = std::fs::read_to_string(
    dir.join("inboxjot/templates").join(name).join("template.json"),
  )
  .unwrap();
  serde_json::from_str(&text).unwrap()
}

async fn pull(harness: &Harness, dir: &TempDir) {
  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "pull", "--json"])
    .output()
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[tokio::test(flavor = "multi_thread")]
async fn pulls_html_templates_and_skips_block_templates() {
  let harness = Harness::start().await;
  let dir = TempDir::new().unwrap();
  mount_templates(
    &harness,
    &[
      template("tpl_1", "Welcome Email", "html", BASE),
      template("tpl_2", "Newsletter", "visual", BASE),
    ],
  )
  .await;

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "pull", "--json"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(
    parse_json(&output.stdout),
    json!({
      "directory": "inboxjot/templates",
      "templates": [
        { "template": "welcome-email", "id": "tpl_1", "status": "written" },
        { "template": "newsletter", "id": "tpl_2", "status": "skipped", "reason": "block_editor" }
      ]
    })
  );
  let manifest = read_manifest(dir.path(), "welcome-email");
  assert_eq!(manifest["id"], "tpl_1");
  assert_eq!(manifest["subject"], "Welcome to Acme");
  assert_eq!(manifest["etag"], etag(BASE));
  assert_eq!(manifest["updated_at"], BASE);
  let folder = dir.path().join("inboxjot/templates/welcome-email");
  assert_eq!(std::fs::read_to_string(folder.join("content.html")).unwrap(), "<p>Hi</p>");
  assert!(!folder.join("content.txt").exists());
  assert!(!dir.path().join("inboxjot/templates/newsletter").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_local_changes_unless_forced() {
  let harness = Harness::start().await;
  let dir = TempDir::new().unwrap();
  mount_templates(&harness, &[template("tpl_1", "Welcome", "html", BASE)]).await;
  pull(&harness, &dir).await;
  let html = dir.path().join("inboxjot/templates/welcome/content.html");
  std::fs::write(&html, "<p>Edited</p>").unwrap();

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "pull", "--json"])
    .output()
    .unwrap();
  assert_eq!(
    parse_json(&output.stdout)["templates"],
    json!([{ "template": "welcome", "id": "tpl_1", "status": "skipped", "reason": "local_changes" }])
  );
  assert_eq!(std::fs::read_to_string(&html).unwrap(), "<p>Edited</p>");

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "pull", "welcome", "--force", "--json"])
    .output()
    .unwrap();
  assert_eq!(parse_json(&output.stdout)["templates"][0]["status"], "written");
  assert_eq!(std::fs::read_to_string(&html).unwrap(), "<p>Hi</p>");
}

#[tokio::test(flavor = "multi_thread")]
async fn plans_a_push_and_exits_two_on_a_conflict() {
  let harness = Harness::start().await;
  let dir = TempDir::new().unwrap();
  mount_templates(
    &harness,
    &[
      template("tpl_1", "Welcome", "html", BASE),
      template("tpl_2", "Reset", "html", BASE),
    ],
  )
  .await;
  pull(&harness, &dir).await;
  std::fs::write(
    dir.path().join("inboxjot/templates/welcome/content.html"),
    "<p>New</p>",
  )
  .unwrap();
  std::fs::write(dir.path().join("inboxjot/templates/reset/content.html"), "<p>Mine</p>")
    .unwrap();
  harness.server.reset().await;
  mount_templates(
    &harness,
    &[
      template("tpl_1", "Welcome", "html", BASE),
      template("tpl_2", "Reset", "html", "2026-12-10T09:00:00.000Z"),
    ],
  )
  .await;

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .env("AI_AGENT", "claude-code")
    .args(["templates", "push", "--dry-run"])
    .output()
    .unwrap();

  assert_eq!(
    output.status.code(),
    Some(2),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    parse_json(&output.stdout),
    json!({
      "status": "planned",
      "changes": [
        { "template": "reset", "id": "tpl_2", "status": "conflict", "reason": "server_changed" },
        { "template": "welcome", "id": "tpl_1", "status": "modified", "fields": ["content.html"] }
      ],
      "next": [
        { "command": "inboxjot templates pull reset", "description": "Get the server copy" },
        { "command": "inboxjot templates push reset --force", "description": "Overwrite the server copy" }
      ]
    })
  );
  let changed = harness
    .requests()
    .await
    .iter()
    .any(|request| request.method.as_str() != "GET");
  assert!(!changed);
}

#[tokio::test(flavor = "multi_thread")]
async fn pushes_changes_with_if_match_and_creates_new_folders() {
  let harness = Harness::start().await;
  let dir = TempDir::new().unwrap();
  mount_templates(&harness, &[template("tpl_1", "Welcome", "html", BASE)]).await;
  pull(&harness, &dir).await;
  let root = dir.path().join("inboxjot/templates");
  std::fs::write(root.join("welcome/content.html"), "<p>New</p>").unwrap();
  std::fs::create_dir_all(root.join("trial-ending")).unwrap();
  std::fs::write(
    root.join("trial-ending/template.json"),
    r#"{ "name": "Trial ending", "subject": "Your trial ends soon" }"#,
  )
  .unwrap();
  std::fs::write(root.join("trial-ending/content.html"), "<p>Soon</p>").unwrap();
  std::fs::write(root.join("trial-ending/content.txt"), "Soon").unwrap();

  let saved_at = "2026-12-11T08:00:00.000Z";
  Mock::given(method("PATCH"))
    .and(path("/v1/templates/tpl_1"))
    .and(header("if-match", etag(BASE).as_str()))
    .and(body_json(json!({ "html": "<p>New</p>" })))
    .respond_with(
      ResponseTemplate::new(200)
        .set_body_json(template("tpl_1", "Welcome", "html", saved_at)),
    )
    .mount(&harness.server)
    .await;
  Mock::given(method("POST"))
    .and(path("/v1/templates"))
    .and(body_json(json!({
      "name": "Trial ending",
      "subject": "Your trial ends soon",
      "preheader": "",
      "editor": "html",
      "html": "<p>Soon</p>",
      "text": "Soon"
    })))
    .respond_with(ResponseTemplate::new(201).set_body_json(template(
      "tpl_9",
      "Trial ending",
      "html",
      saved_at,
    )))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "push", "--json"])
    .output()
    .unwrap();
  assert_eq!(output.status.code(), Some(2));
  assert_eq!(parse_json(&output.stderr)["error"]["name"], "confirmation_required");

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "push", "--yes", "--json"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(
    parse_json(&output.stdout),
    json!({
      "templates": [
        { "template": "trial-ending", "id": "tpl_9", "status": "created", "published": false },
        { "template": "welcome", "id": "tpl_1", "status": "saved", "published": false }
      ],
      "next": [{ "command": "inboxjot templates push --publish", "description": "Make the drafts live" }]
    })
  );
  assert_eq!(read_manifest(dir.path(), "welcome")["etag"], etag(saved_at));
  assert_eq!(read_manifest(dir.path(), "trial-ending")["id"], "tpl_9");
  assert_eq!(read_manifest(dir.path(), "trial-ending")["from"], "Acme <hello@acme.com>");
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_a_conflict_the_server_finds() {
  let harness = Harness::start().await;
  let dir = TempDir::new().unwrap();
  mount_templates(&harness, &[template("tpl_1", "Welcome", "html", BASE)]).await;
  pull(&harness, &dir).await;
  std::fs::write(
    dir.path().join("inboxjot/templates/welcome/content.html"),
    "<p>New</p>",
  )
  .unwrap();
  Mock::given(method("PATCH"))
    .and(path("/v1/templates/tpl_1"))
    .respond_with(ResponseTemplate::new(412).set_body_json(json!({
      "name": "precondition_failed",
      "message": "The template changed after the version in If-Match."
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .current_dir(dir.path())
    .args(["templates", "push", "--yes", "--json"])
    .output()
    .unwrap();

  assert_eq!(output.status.code(), Some(2));
  assert_eq!(
    parse_json(&output.stdout)["templates"],
    json!([{ "template": "welcome", "id": "tpl_1", "status": "conflict", "published": false }])
  );
  assert_eq!(read_manifest(dir.path(), "welcome")["etag"], etag(BASE));
}
