mod support;

use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use support::Harness;

fn automation(status: &str) -> Value {
  json!({
    "id": "aut_1",
    "name": "Welcome",
    "description": null,
    "status": status,
    "trigger_label": "Signed up",
    "entered_count": 10,
    "active_count": 2,
    "completed_count": 8,
    "exited_count": 0,
    "sent_count": 20,
    "turned_on_at": null,
    "created_at": "2026-11-01T10:00:00Z",
    "updated_at": "2026-11-02T10:00:00Z",
    "problems": [{ "step_id": "s1", "message": "Pick a template." }]
  })
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_automations_by_status() {
  let harness = Harness::start().await;
  harness.save_browser_login(i64::MAX);
  Mock::given(method("GET"))
    .and(path("/v1/automations"))
    .and(query_param("status", "on"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
      "data": [automation("on")], "next_cursor": null, "prev_cursor": null
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["automations", "list", "--status", "on"])
    .output()
    .unwrap();

  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert_eq!(
    String::from_utf8(output.stdout).unwrap(),
    "ID\tName\tStatus\tTrigger\tActive\tSent\tUpdated\naut_1\tWelcome\ton\tSigned up\t2\t20\t2026-11-02T10:00:00Z\n"
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_the_problems_of_an_automation() {
  let harness = Harness::start().await;
  harness.save_browser_login(i64::MAX);
  Mock::given(method("GET"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(automation("draft")))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["automations", "inspect", "aut_1"])
    .output()
    .unwrap();

  assert!(output.status.success());
  assert!(
    String::from_utf8(output.stdout)
      .unwrap()
      .ends_with("Problems\n  Pick a template.\n")
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn turns_an_automation_on_and_off() {
  let harness = Harness::start().await;
  harness.save_browser_login(i64::MAX);
  Mock::given(method("GET"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(automation("off")))
    .mount(&harness.server)
    .await;
  Mock::given(method("POST"))
    .and(path("/v1/automations/aut_1/status"))
    .respond_with(ResponseTemplate::new(200).set_body_json(automation("on")))
    .mount(&harness.server)
    .await;

  let refused = harness
    .inboxjot()
    .args(["automations", "enable", "aut_1"])
    .output()
    .unwrap();
  let enable = harness
    .inboxjot()
    .args(["automations", "enable", "aut_1", "--yes"])
    .output()
    .unwrap();
  let disable = harness
    .inboxjot()
    .args(["automations", "disable", "aut_1"])
    .output()
    .unwrap();

  assert_eq!(refused.status.code(), Some(2));
  assert!(String::from_utf8_lossy(&refused.stderr).contains("Add --yes to confirm."));
  assert!(enable.status.success());
  assert!(disable.status.success());
  assert_eq!(String::from_utf8(enable.stdout).unwrap(), "aut_1\n");
  let bodies: Vec<Value> = harness
    .requests()
    .await
    .iter()
    .filter(|request| request.method.as_str() == "POST")
    .map(|request| request.body_json().unwrap())
    .collect();
  assert_eq!(bodies, [json!({ "status": "on" }), json!({ "status": "off" })]);
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_updates_and_deletes_an_automation() {
  let harness = Harness::start().await;
  let file = harness.config_dir.path().join("welcome.json");
  let input = json!({
    "name": "Welcome",
    "steps": { "s1": { "id": "s1", "type": "wait", "amount": 1, "unit": "days", "next": null } },
    "first_step_id": "s1"
  });
  std::fs::write(&file, input.to_string()).unwrap();
  Mock::given(method("POST"))
    .and(path("/v1/automations"))
    .respond_with(ResponseTemplate::new(201).set_body_json(automation("draft")))
    .mount(&harness.server)
    .await;
  Mock::given(method("GET"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(automation("off")))
    .mount(&harness.server)
    .await;
  Mock::given(method("PATCH"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(automation("off")))
    .mount(&harness.server)
    .await;
  Mock::given(method("DELETE"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "ok" })))
    .mount(&harness.server)
    .await;

  let file = file.to_str().unwrap();
  let update = ["automations", "update", "aut_1", "--file", file];
  for args in [
    vec!["automations", "create", "--file", file],
    update.to_vec(),
    [&update[..], &["--exit-waiting-contacts", "--if-match", "\"v1\""]].concat(),
    vec!["automations", "delete", "aut_1", "--yes"],
  ] {
    let output = harness.inboxjot().args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "aut_1\n");
  }

  let requests = harness.requests().await;
  let writes: Vec<_> = requests
    .iter()
    .filter(|request| request.method.as_str() != "GET")
    .collect();
  assert_eq!(writes[0].body_json::<Value>().unwrap(), input);
  assert_eq!(writes[1].body_json::<Value>().unwrap(), input);
  assert!(!writes[1].headers.contains_key("if-match"));
  let mut confirmed = input.clone();
  confirmed["exit_waiting_contacts"] = json!(true);
  assert_eq!(writes[2].body_json::<Value>().unwrap(), confirmed);
  assert_eq!(writes[2].headers["if-match"], "\"v1\"");
  assert_eq!(writes[3].method.as_str(), "DELETE");
}

#[tokio::test(flavor = "multi_thread")]
async fn names_the_flag_that_removes_steps_with_waiting_contacts() {
  let harness = Harness::start().await;
  let file = harness.config_dir.path().join("welcome.json");
  std::fs::write(&file, r#"{"steps":{}}"#).unwrap();
  Mock::given(method("PATCH"))
    .and(path("/v1/automations/aut_1"))
    .respond_with(ResponseTemplate::new(409).set_body_json(json!({
      "name": "contacts_waiting",
      "status": 409,
      "message": "2 contacts wait at a step that this update removes",
      "errors": [{ "message": "2 contacts wait at this step", "location": "steps.s1" }]
    })))
    .mount(&harness.server)
    .await;

  let output = harness
    .inboxjot()
    .args(["automations", "update", "aut_1", "--file", file.to_str().unwrap()])
    .args(["--if-match", "\"v1\""])
    .output()
    .unwrap();

  assert!(!output.status.success());
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(stderr.contains("2 contacts wait at a step"), "{stderr}");
  assert!(stderr.contains("--exit-waiting-contacts --if-match '\"v1\"'"), "{stderr}");
}
