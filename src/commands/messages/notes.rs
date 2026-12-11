use clap::{Args, Subcommand};
use inboxjot::InboundNoteInput;
use serde_json::json;

use super::MessageArgs;
use crate::cli::ListArgs;
use crate::context::Context;
use crate::error::Result;
use crate::output::{Column, column};

const LIST_COLUMNS: [Column; 5] = [
  column("ID", "id"),
  column("Author", "author.name"),
  column("API key", "api_key.name"),
  column("Note", "body"),
  column("Created", "created_at"),
];

#[derive(Debug, Subcommand)]
pub enum NotesCommand {
  #[command(
    about = "List the notes on a message",
    after_help = examples!("inboxjot messages notes list msg_123"),
    alias = "ls",
  )]
  List(ListNotesArgs),
  #[command(
    about = "Add a note to a message",
    after_help = examples!("inboxjot messages notes add msg_123 --body \"Refund sent.\""),
  )]
  Add(AddArgs),
  #[command(
    about = "Change the text of a note",
    after_help = examples!("inboxjot messages notes update msg_123 note_456 --body \"Refund sent twice.\""),
  )]
  Update(UpdateArgs),
  #[command(
    about = "Delete a note",
    after_help = examples!("inboxjot messages notes delete msg_123 note_456"),
    alias = "rm",
  )]
  Delete(NoteArgs),
}

#[derive(Debug, Args)]
pub struct ListNotesArgs {
  #[command(flatten)]
  pub message: MessageArgs,

  #[command(flatten)]
  pub page: ListArgs,
}

#[derive(Debug, Args)]
pub struct AddArgs {
  #[command(flatten)]
  pub message: MessageArgs,

  #[arg(long, value_name = "TEXT", help = "Note text, up to 5,000 characters")]
  pub body: String,
}

#[derive(Debug, Args)]
pub struct NoteArgs {
  #[command(flatten)]
  pub message: MessageArgs,

  #[arg(value_name = "NOTE", help = "Note ID")]
  pub note: String,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
  #[command(flatten)]
  pub note: NoteArgs,

  #[arg(long, value_name = "TEXT", help = "New note text, up to 5,000 characters")]
  pub body: String,
}

pub async fn run(command: NotesCommand, context: &Context) -> Result<()> {
  match command {
    NotesCommand::List(args) => list(&args, context).await,
    NotesCommand::Add(args) => add(args, context).await,
    NotesCommand::Update(args) => update(args, context).await,
    NotesCommand::Delete(args) => delete(&args, context).await,
  }
}

async fn list(args: &ListNotesArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading notes…");
  let segments = ["v1", "messages", &args.message.id, "notes"];
  let page = api.list(&segments, &(), &args.page.to_page(context)).await?;

  context.output.print_list(&page, &LIST_COLUMNS, "notes", None)
}

async fn add(args: AddArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Adding the note…");
  let body = InboundNoteInput { body: args.body };
  let note = api
    .post(&["v1", "messages", &args.message.id, "notes"], &body)
    .await?;

  let headline = format!("Added a note to {}", args.message.id);
  context.output.print_result(&note, &headline, "id", &[])
}

async fn update(args: UpdateArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Saving the note…");
  let body = InboundNoteInput { body: args.body };
  let segments = ["v1", "messages", &args.note.message.id, "notes", &args.note.note];
  let note = api.patch(&segments, &body).await?;

  context.output.print_result(
    &note,
    &format!("Updated the note {}", args.note.note),
    "id",
    &[],
  )
}

async fn delete(args: &NoteArgs, context: &Context) -> Result<()> {
  context.confirm_delete(
    &format!("Delete the note {}?", args.note),
    "Your team no longer sees it on the message.",
  )?;

  let api = context.api().await?.loading("Deleting the note…");
  api
    .delete(&["v1", "messages", &args.message.id, "notes", &args.note])
    .await?;
  let result = json!({ "id": args.note, "deleted": true });
  context.output.print_removal(
    &result,
    &format!("Deleted the note {}", args.note),
    "id",
    &[],
  )
}
