use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::ListArgs;
use crate::commands::templates::{delete_document, read_text_file, require_change};
use crate::context::Context;
use crate::error::{Error, Result};
use crate::output::{Column, column};

const LIST_COLUMNS: [Column; 7] = [
  column("ID", "id"),
  column("Name", "name"),
  column("Status", "status"),
  column("Trigger", "trigger_label"),
  column("Active", "active_count"),
  column("Sent", "sent_count"),
  column("Updated", "updated_at"),
];

const DETAIL_ROWS: [Column; 12] = [
  column("Name", "name"),
  column("ID", "id"),
  column("Status", "status"),
  column("Description", "description"),
  column("Trigger", "trigger_label"),
  column("Entered", "entered_count"),
  column("Active", "active_count"),
  column("Completed", "completed_count"),
  column("Exited", "exited_count"),
  column("Sent", "sent_count"),
  column("Turned on", "turned_on_at"),
  column("Updated", "updated_at"),
];

#[derive(Debug, Subcommand)]
pub enum AutomationsCommand {
  #[command(
    about = "List automations",
    after_help = examples!("inboxjot automations list --status on"),
    alias = "ls",
  )]
  List(ListAutomationsArgs),
  #[command(
    about = "Show an automation and its problems",
    after_help = examples!("inboxjot automations inspect aut_123"),
  )]
  Inspect(AutomationArgs),
  #[command(
    about = "Create an automation as a draft from a JSON file",
    after_help = examples!(
      "inboxjot automations create --file welcome.json",
      "inboxjot automations create --file - < welcome.json",
    ),
  )]
  Create(CreateArgs),
  #[command(
    about = "Change an automation from a JSON file",
    long_about = "Change an automation from a JSON file. Only the fields in the file change, but steps replaces every step. Turn the automation off before you change its trigger, steps or exit rules.",
    after_help = examples!(
      "inboxjot automations inspect aut_123 --json > welcome.json",
      "inboxjot automations update aut_123 --file welcome.json",
    ),
  )]
  Update(UpdateArgs),
  #[command(
    about = "Turn an automation on",
    after_help = examples!("inboxjot automations enable aut_123 --yes"),
  )]
  Enable(AutomationArgs),
  #[command(
    about = "Turn an automation off",
    after_help = examples!("inboxjot automations disable aut_123"),
  )]
  Disable(AutomationArgs),
  #[command(
    about = "Delete an automation that is off",
    after_help = examples!("inboxjot automations delete aut_123"),
    alias = "rm",
  )]
  Delete(AutomationArgs),
}

#[derive(Debug, Args)]
pub struct ListAutomationsArgs {
  #[arg(long, value_enum, help = "Show only automations with this status")]
  pub status: Option<Status>,

  #[arg(long, help = "Show only automations whose name contains this text")]
  pub query: Option<String>,

  #[command(flatten)]
  pub list: ListArgs,
}

#[derive(Debug, Args)]
pub struct AutomationArgs {
  #[arg(value_name = "AUTOMATION_ID", help = "Automation ID")]
  pub id: String,
}

#[derive(Debug, Args)]
pub struct CreateArgs {
  #[arg(
    long,
    value_name = "PATH",
    help = "Read the automation as JSON from this file, or - for stdin"
  )]
  pub file: PathBuf,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
  #[arg(value_name = "AUTOMATION_ID", help = "Automation ID")]
  pub id: String,

  #[arg(
    long,
    value_name = "PATH",
    help = "Read the changes as JSON from this file, or - for stdin"
  )]
  pub file: PathBuf,

  #[arg(
    long,
    value_name = "ETAG",
    help = "Change it only when it still has this etag from inspect --json"
  )]
  pub if_match: Option<String>,

  #[arg(
    long,
    help = "Remove steps where contacts wait. They leave when the automation turns on again"
  )]
  pub exit_waiting_contacts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
  Draft,
  On,
  Off,
}

#[derive(Debug, Serialize)]
struct ListQuery<'a> {
  status: Option<Status>,
  query: Option<&'a str>,
}

pub async fn run(command: AutomationsCommand, context: &Context) -> Result<()> {
  match command {
    AutomationsCommand::List(args) => list(&args, context).await,
    AutomationsCommand::Inspect(args) => inspect(&args, context).await,
    AutomationsCommand::Create(args) => create(&args, context).await,
    AutomationsCommand::Update(args) => update(&args, context).await,
    AutomationsCommand::Enable(args) => set_status(&args, "on", context).await,
    AutomationsCommand::Disable(args) => set_status(&args, "off", context).await,
    AutomationsCommand::Delete(args) => {
      delete_document("automations", "automation", &args.id, context).await
    }
  }
}

async fn list(args: &ListAutomationsArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading automations…");
  let query = ListQuery { status: args.status, query: args.query.as_deref() };
  let url = ["v1", "automations"];
  let page = api.list(&url, &query, &args.list.to_page(context)).await?;

  context.output.print_list(&page, &LIST_COLUMNS, "automations", None)
}

async fn inspect(args: &AutomationArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading the automation…");
  let url = ["v1", "automations", &args.id];
  let automation = api.get(&url, &()).await?;

  context.output.print_detail(&automation, &DETAIL_ROWS)?;
  if !context.output.is_json() {
    print_problems(&automation, context);
  }
  Ok(())
}

async fn create(args: &CreateArgs, context: &Context) -> Result<()> {
  let body = read_automation(&args.file)?;
  let api = context.api().await?.loading("Creating the automation…");
  let automation = api.post(&["v1", "automations"], &body).await?;

  let id = automation.get("id").and_then(Value::as_str).unwrap_or_default();
  let name = automation.get("name").and_then(Value::as_str).unwrap_or(id);
  context
    .output
    .print_result(&automation, &format!("Created {name}"), "id", &[])?;
  context
    .output
    .next("Check it, then turn it on:", &format!("inboxjot automations enable {id}"));
  Ok(())
}

async fn update(args: &UpdateArgs, context: &Context) -> Result<()> {
  let mut body = read_automation(&args.file)?;
  require_change(&body)?;
  if args.exit_waiting_contacts {
    body["exit_waiting_contacts"] = Value::Bool(true);
  }

  let api = context.api().await?.loading("Saving the automation…");
  let url = ["v1", "automations", &args.id];
  let result = match &args.if_match {
    Some(etag) => api.patch_if_match(&url, &body, etag).await,
    None => api.patch(&url, &body).await,
  };
  let automation = result.map_err(|error| {
    if error.name != "contacts_waiting" {
      return error;
    }
    error.with_next(
      format!(
        "inboxjot automations update {} --file {} --exit-waiting-contacts",
        args.id,
        args.file.display()
      ),
      "Remove the steps anyway",
    )
  })?;

  let name = automation.get("name").and_then(Value::as_str).unwrap_or(&args.id);
  context
    .output
    .print_result(&automation, &format!("Updated {name}"), "id", &[])
}

fn read_automation(path: &Path) -> Result<Value> {
  let body: Value = serde_json::from_str(&read_text_file(path)?)?;
  if !body.is_object() {
    return Err(Error::usage("invalid_input", "The file must hold a JSON object."));
  }

  Ok(body)
}

async fn set_status(
  args: &AutomationArgs,
  status: &str,
  context: &Context,
) -> Result<()> {
  let is_on = status == "on";
  let api = context.api().await?.loading(if is_on {
    "Turning on the automation…"
  } else {
    "Turning off the automation…"
  });
  if is_on {
    let automation = api.get(&["v1", "automations", &args.id], &()).await?;
    let name = automation.get("name").and_then(Value::as_str).unwrap_or(&args.id);
    context.confirm(&format!(
      "Turn on {name}? It starts sending email to contacts who match its trigger."
    ))?;
  }
  let url = ["v1", "automations", &args.id, "status"];
  let automation = api.post(&url, &json!({ "status": status })).await?;

  let name = automation.get("name").and_then(Value::as_str).unwrap_or(&args.id);
  let headline = format!("Turned {status} {name}");
  context
    .output
    .print_result(&automation, &headline, "id", &[column("Status", "status")])
}

fn print_problems(automation: &Value, context: &Context) {
  let problems = automation.get("problems").and_then(Value::as_array);
  let messages: Vec<&str> = problems
    .into_iter()
    .flatten()
    .filter_map(|problem| problem.get("message").and_then(Value::as_str))
    .collect();
  if messages.is_empty() {
    return;
  }

  context.output.print_line("");
  context.output.print_line("Problems");
  for message in messages {
    context.output.print_line(&format!("  {message}"));
  }
}
