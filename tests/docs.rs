mod support;

use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use support::{Harness, parse_json};

const PAGE: &str = "# Webhooks\n\nIntro.\n\n## Verify Signatures\n\nSign the body.\n\n```sh\n# not a heading\n```\n\n## Retries\n\nWe retry.\n";

async fn mount_page(harness: &Harness) {
  Mock::given(method("GET"))
    .and(path("/docs/webhooks.md"))
    .respond_with(ResponseTemplate::new(200).set_body_string(PAGE))
    .mount(&harness.server)
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn searches_the_docs_for_an_agent() {
  let harness = Harness::start().await;
  Mock::given(method("GET"))
    .and(path("/v1/docs/search"))
    .and(query_param("query", "verify webhook signature"))
    .and(query_param("limit", "5"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": [{
        "title": "Verify Signatures",
        "section": "Webhooks",
        "description": "Check that a request came from Inboxjot.",
        "path": "/docs/webhooks#verify-signatures",
        "url": "https://inboxjot.com/docs/webhooks#verify-signatures"
      }]
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .env("AI_AGENT", "claude-code")
    .args(["docs", "search", "verify", "webhook", "signature"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
  assert_eq!(
    parse_json(&output.stdout),
    json!({
      "results": [{
        "title": "Verify Signatures",
        "section": "Webhooks",
        "description": "Check that a request came from Inboxjot.",
        "path": "/docs/webhooks#verify-signatures",
        "url": "https://inboxjot.com/docs/webhooks#verify-signatures"
      }],
      "next": [{
        "command": "inboxjot docs read /docs/webhooks#verify-signatures",
        "description": "Read the page"
      }]
    })
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_one_section_as_markdown_even_for_an_agent() {
  let harness = Harness::start().await;
  mount_page(&harness).await;

  let output = harness
    .inboxjot()
    .env("AI_AGENT", "claude-code")
    .env("INBOXJOT_DOCS_URL", harness.server.uri())
    .args(["docs", "read", "/docs/webhooks#verify-signatures"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
  assert_eq!(
    String::from_utf8_lossy(&output.stdout),
    "## Verify Signatures\n\nSign the body.\n\n```sh\n# not a heading\n```\n"
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn names_the_sections_when_an_anchor_is_missing() {
  let harness = Harness::start().await;
  mount_page(&harness).await;

  let output = harness
    .inboxjot()
    .env("AI_AGENT", "claude-code")
    .env("INBOXJOT_DOCS_URL", harness.server.uri())
    .args(["docs", "read", "webhooks#signing"])
    .output()
    .unwrap();

  assert_eq!(output.status.code(), Some(2));
  let error = parse_json(&output.stdout);
  assert_eq!(error["reason"], "unknown_section");
  assert_eq!(
    error["message"],
    "/docs/webhooks has no section #signing. Sections: verify-signatures, retries."
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_pages_from_llms_txt() {
  let harness = Harness::start().await;
  let index = format!(
    "# Inboxjot Docs\n\n> About\n\n## Developers\n\n- [Webhooks]({}/docs/webhooks.md): Get events.\n",
    harness.server.uri()
  );
  Mock::given(method("GET"))
    .and(path("/llms.txt"))
    .respond_with(ResponseTemplate::new(200).set_body_string(index))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .env("INBOXJOT_DOCS_URL", harness.server.uri())
    .args(["docs", "--json"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(
    parse_json(&output.stdout)["sections"],
    json!([{
      "title": "Developers",
      "pages": [{ "title": "Webhooks", "path": "/docs/webhooks", "description": "Get events." }]
    }])
  );
}
