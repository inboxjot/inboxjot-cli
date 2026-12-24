use clap::{Args, Subcommand};
use inboxjot::CreateBlockedPattern;
use serde_json::{Value, json};

use crate::api::Api;
use crate::cli::ListArgs;
use crate::context::Context;
use crate::error::{Error, Result};
use crate::output::{Column, column, get_text};

const LIST_COLUMNS: [Column; 4] = [
  column("ID", "id"),
  column("Pattern", "pattern"),
  column("Description", "description"),
  column("Created", "created_at"),
];

const MAX_PATTERNS: u32 = 100;

#[derive(Debug, Subcommand)]
pub enum BlockedPatternsCommand {
  #[command(
    about = "List blocked patterns",
    after_help = examples!("inboxjot blocked-patterns list"),
    alias = "ls",
  )]
  List(ListBlockedPatternsArgs),
  #[command(
    about = "Stop sending to every address that matches a pattern",
    after_help = examples!(
      "inboxjot blocked-patterns add '*@example.com' --description Competitor",
    ),
  )]
  Add(AddArgs),
  #[command(
    about = "Change the description of a blocked pattern",
    after_help = examples!(
      "inboxjot blocked-patterns update '*@example.com' --description \"Former partner\"",
    ),
  )]
  Update(UpdateArgs),
  #[command(
    about = "Send to the addresses of a blocked pattern again",
    after_help = examples!("inboxjot blocked-patterns remove '*@example.com'"),
    alias = "rm",
  )]
  Remove(RemoveArgs),
}

#[derive(Debug, Args)]
pub struct ListBlockedPatternsArgs {
  #[arg(long, help = "Show only patterns or descriptions that contain this text")]
  pub query: Option<String>,

  #[command(flatten)]
  pub list: ListArgs,
}

#[derive(Debug, Args)]
pub struct AddArgs {
  #[arg(
    value_name = "PATTERN",
    help = "Email address with * for any characters, in quotes, such as '*@example.com'"
  )]
  pub pattern: String,

  #[arg(long, help = "What the pattern is for")]
  pub description: Option<String>,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
  #[arg(value_name = "PATTERN", help = "Blocked pattern or its ID")]
  pub pattern: String,

  #[arg(long, help = "What the pattern is for. Empty text clears it")]
  pub description: String,
}

#[derive(Debug, Args)]
pub struct RemoveArgs {
  #[arg(value_name = "PATTERN", help = "Blocked pattern or its ID")]
  pub pattern: String,
}

pub async fn run(command: BlockedPatternsCommand, context: &Context) -> Result<()> {
  match command {
    BlockedPatternsCommand::List(args) => list(&args, context).await,
    BlockedPatternsCommand::Add(args) => add(args, context).await,
    BlockedPatternsCommand::Update(args) => update(&args, context).await,
    BlockedPatternsCommand::Remove(args) => remove(&args, context).await,
  }
}

async fn list(args: &ListBlockedPatternsArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading blocked patterns…");
  let query = json!({ "query": args.query });
  let url = ["v1", "blocked-patterns"];
  let page = api.list(&url, &query, &args.list.to_page(context)).await?;

  context.output.print_list(
    &page,
    &LIST_COLUMNS,
    "blocked patterns",
    Some(("add one", "inboxjot blocked-patterns add <pattern>")),
  )
}

async fn add(args: AddArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading(format!("Blocking {}…", args.pattern));
  let body = CreateBlockedPattern {
    pattern: args.pattern,
    description: args.description,
  };
  let pattern = api.post(&["v1", "blocked-patterns"], &body).await?;

  let headline = format!("Blocked {}", get_text(&pattern, "pattern"));
  context.output.print_result(&pattern, &headline, "id", &[])
}

async fn update(args: &UpdateArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Saving the blocked pattern…");
  let id = resolve_id(&api, &args.pattern).await?;
  let body = json!({ "description": args.description });
  let pattern = api.patch(&["v1", "blocked-patterns", &id], &body).await?;

  let headline = format!("Updated {}", get_text(&pattern, "pattern"));
  context.output.print_result(&pattern, &headline, "id", &[])
}

async fn remove(args: &RemoveArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Removing the blocked pattern…");
  let id = resolve_id(&api, &args.pattern).await?;
  context.confirm(&format!(
    "Remove {} from the blocked patterns? Email to matching addresses sends again.",
    args.pattern
  ))?;

  api.delete(&["v1", "blocked-patterns", &id]).await?;
  let result = json!({ "id": id, "pattern": args.pattern, "removed": true });
  context
    .output
    .print_removal(&result, &format!("Removed {}", args.pattern), "id", &[])
}

async fn resolve_id(api: &Api, selector: &str) -> Result<String> {
  if !selector.contains('@') {
    return Ok(selector.to_owned());
  }

  let query = json!({ "per_page": MAX_PATTERNS });
  let page = api.get(&["v1", "blocked-patterns"], &query).await?;
  page
    .get("data")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
    .find(|row| get_text(row, "pattern").eq_ignore_ascii_case(selector))
    .map(|row| get_text(row, "id").to_owned())
    .ok_or_else(|| {
      Error::failed("not_found", format!("{selector} is not a blocked pattern."))
        .with_next("inboxjot blocked-patterns list", "List the blocked patterns")
    })
}
