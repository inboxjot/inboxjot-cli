use std::path::Path;

use clap::Args;
use serde::Serialize;
use serde_json::{Value, json};

use super::folder::{self, Draft, Folder, Server};
use super::{Outcome, print_outcomes, print_summary};
use crate::api::Api;
use crate::context::Context;
use crate::error::{Error, Next, Result};
use crate::output::{Column, column};
use crate::ui::mark::Mark;

const PLAN_COLUMNS: [Column; 3] = [
  column("Status", "status"),
  column("Template", "template"),
  column("Change", "change"),
];

const NOT_PUSHED: &str = "not pushed, the server copy is newer";

#[derive(Debug, Default, Args)]
pub struct PushArgs {
  #[arg(
    value_name = "TEMPLATE",
    help = "Push only these templates, by folder name, name or ID"
  )]
  pub names: Vec<String>,

  #[arg(
    long,
    value_name = "TEMPLATE",
    value_delimiter = ',',
    help = "Push only this template; repeat it or separate names with commas"
  )]
  pub only: Vec<String>,

  #[arg(long, help = "Publish each template after its draft is saved")]
  pub publish: bool,

  #[arg(long, help = "Overwrite templates that changed in Inboxjot since the last pull")]
  pub force: bool,
}

#[derive(Debug)]
enum Change {
  Added,
  Modified { fields: Vec<&'static str>, overwrites: Option<String> },
  Unchanged { updated_at: String, publishes: bool },
  Conflict { changed_at: String },
  Missing,
  BlockEditor,
}

struct Plan<'a> {
  folder: &'a Folder,
  change: Change,
}

#[derive(Debug, Serialize)]
struct PlannedChange<'a> {
  template: &'a str,
  id: Option<&'a str>,
  status: &'static str,
  #[serde(skip_serializing_if = "<[_]>::is_empty")]
  fields: &'a [&'static str],
  #[serde(skip_serializing_if = "Option::is_none")]
  reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct Pushed {
  template: String,
  id: String,
  status: &'static str,
  published: bool,
}

#[derive(Debug, Default, Serialize)]
struct TemplateBody<'a> {
  #[serde(skip_serializing_if = "Option::is_none")]
  name: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  subject: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  from: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  reply_to: Option<Option<&'a str>>,
  #[serde(skip_serializing_if = "Option::is_none")]
  preheader: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  editor: Option<&'static str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  html: Option<&'a str>,
  #[serde(skip_serializing_if = "Option::is_none")]
  text: Option<Option<&'a str>>,
  #[serde(skip_serializing_if = "Option::is_none")]
  base_updated_at: Option<&'a str>,
}

impl Change {
  fn status(&self) -> &'static str {
    match self {
      Self::Added => "added",
      Self::Modified { .. } => "modified",
      Self::Unchanged { .. } => "unchanged",
      Self::Conflict { .. } => "conflict",
      Self::Missing => "missing",
      Self::BlockEditor => "skipped",
    }
  }

  fn reason(&self) -> Option<&'static str> {
    match self {
      Self::Modified { overwrites: Some(_), .. } | Self::Conflict { .. } => {
        Some("server_changed")
      }
      Self::Missing => Some("not_found"),
      Self::BlockEditor => Some("block_editor"),
      _ => None,
    }
  }

  fn is_push(&self) -> bool {
    matches!(self, Self::Added | Self::Modified { .. })
  }

  fn is_publish(&self) -> bool {
    matches!(self, Self::Unchanged { publishes: true, .. })
  }
}

pub async fn run(args: &PushArgs, context: &Context) -> Result<()> {
  let root = Path::new(folder::ROOT);
  let folders = folder::read_all(root)?;
  if folders.is_empty() {
    return Err(
      Error::usage("no_templates", format!("No templates in {}.", folder::ROOT))
        .with_next("inboxjot templates pull", "Pull the templates first"),
    );
  }
  let folders = select_folders(&folders, args)?;

  let api = context.api().await?.loading("Comparing templates…");
  let mut plans = Vec::with_capacity(folders.len());
  for folder in folders {
    let change = plan_change(&api, folder, args).await?;
    plans.push(Plan { folder, change });
  }

  let conflicts = get_conflict_names(&plans);
  if context.dry_run {
    print_plan(&plans, context)?;
    return if conflicts.is_empty() { Ok(()) } else { Err(get_conflict_error()) };
  }

  let pushes = plans.iter().filter(|plan| plan.change.is_push()).count();
  let publishes = plans.iter().filter(|plan| plan.change.is_publish()).count();
  if pushes + publishes == 0 {
    print_plan(&plans, context)?;
    if !context.output.is_json() {
      if conflicts.is_empty() {
        print_summary("Nothing to push.", context);
      } else {
        let outcomes: Vec<Outcome> = conflicts
          .iter()
          .map(|name| (Mark::Error, name.as_str(), NOT_PUSHED.to_owned()))
          .collect();
        anstream::eprintln!();
        print_outcomes(&outcomes, context);
      }
      print_next_steps(&conflicts, &[], args, context);
    }
    return if conflicts.is_empty() { Ok(()) } else { Err(get_conflict_error()) };
  }

  if !context.output.is_json() {
    print_plan(&plans, context)?;
  }
  context.confirm(&get_question(pushes, publishes, args.publish))?;

  let api = api.loading("Pushing templates…");
  let mut pushed = Vec::new();
  for plan in &plans {
    if let Some(result) = push_template(&api, plan, args).await? {
      pushed.push(result);
    }
  }
  let outcomes: Vec<Outcome> = pushed.iter().map(get_outcome).collect();
  if context.output.is_rich() {
    anstream::eprintln!();
  }
  print_outcomes(&outcomes, context);

  let rejected: Vec<String> = pushed
    .iter()
    .filter(|result| result.status == "conflict")
    .map(|result| result.template.clone())
    .collect();
  let saved: Vec<&str> = pushed
    .iter()
    .filter(|result| matches!(result.status, "saved" | "created") && !result.published)
    .map(|result| result.id.as_str())
    .collect();

  if context.output.is_json() {
    let next = get_next_steps(&rejected, &saved, args);
    context
      .output
      .print_json(&json!({ "templates": pushed, "next": next }))?;
  } else {
    print_next_steps(&rejected, &saved, args, context);
  }
  if rejected.is_empty() { Ok(()) } else { Err(get_conflict_error()) }
}

fn select_folders<'a>(folders: &'a [Folder], args: &PushArgs) -> Result<Vec<&'a Folder>> {
  let names: Vec<&String> = args.names.iter().chain(&args.only).collect();
  if names.is_empty() {
    return Ok(folders.iter().collect());
  }

  if let Some(missing) = names
    .iter()
    .find(|name| !folders.iter().any(|folder| folder.matches(name)))
  {
    return Err(Error::usage(
      "template_not_found",
      format!("No folder in {} matches {missing}.", folder::ROOT),
    ));
  }
  Ok(
    folders
      .iter()
      .filter(|folder| names.iter().any(|name| folder.matches(name)))
      .collect(),
  )
}

async fn plan_change(api: &Api, folder: &Folder, args: &PushArgs) -> Result<Change> {
  let Some(id) = &folder.manifest.id else {
    return Ok(Change::Added);
  };

  let template = match api.get(&["v1", "templates", id], &()).await {
    Ok(template) => template,
    Err(error) if error.name == "not_found" => return Ok(Change::Missing),
    Err(error) => return Err(error),
  };
  let server = Server::from_value(&template);
  if !server.is_html {
    return Ok(Change::BlockEditor);
  }

  let fields = folder.draft.get_changed_fields(&server.draft);
  if fields.is_empty() {
    let has_draft_changes = template
      .get("has_unpublished_changes")
      .and_then(Value::as_bool)
      .unwrap_or(false);
    return Ok(Change::Unchanged {
      updated_at: server.updated_at,
      publishes: args.publish && has_draft_changes,
    });
  }

  let is_server_changed =
    folder.manifest.base.as_deref() != Some(server.updated_at.as_str());
  match (is_server_changed, args.force) {
    (false, _) => Ok(Change::Modified { fields, overwrites: None }),
    (true, true) => Ok(Change::Modified { fields, overwrites: Some(server.updated_at) }),
    (true, false) => Ok(Change::Conflict { changed_at: server.updated_at }),
  }
}

async fn push_template(
  api: &Api,
  plan: &Plan<'_>,
  args: &PushArgs,
) -> Result<Option<Pushed>> {
  let folder = plan.folder;
  let draft = &folder.draft;
  let (status, server) = match &plan.change {
    Change::Added => {
      let body = TemplateBody {
        name: Some(&draft.name),
        subject: Some(&draft.subject),
        from: Some(draft.from.as_str()).filter(|from| !from.is_empty()),
        reply_to: draft.reply_to.as_deref().map(Some),
        preheader: Some(&draft.preheader),
        editor: Some("html"),
        html: Some(&draft.html),
        text: draft.text.as_deref().map(Some),
        base_updated_at: None,
      };
      let template = api.post(&["v1", "templates"], &body).await?;
      ("created", Server::from_value(&template))
    }
    Change::Modified { fields, overwrites } => {
      let id = folder.manifest.id.clone().unwrap_or_default();
      let base = match overwrites {
        Some(_) => None,
        None => folder.manifest.base.as_deref(),
      };
      let body = get_update_body(draft, fields, base);
      match api.patch(&["v1", "templates", &id], &body).await {
        Ok(template) => ("saved", Server::from_value(&template)),
        Err(error) if error.name == "edit_conflict" => {
          return Ok(Some(Pushed {
            template: folder.name.clone(),
            id,
            status: "conflict",
            published: false,
          }));
        }
        Err(error) => return Err(error),
      }
    }
    Change::Unchanged { updated_at, publishes: true } => {
      let id = folder.manifest.id.clone().unwrap_or_default();
      let server = Server {
        id,
        updated_at: updated_at.clone(),
        is_html: true,
        draft: draft.clone(),
      };
      ("unchanged", server)
    }
    Change::Unchanged { updated_at, publishes: false } => {
      if folder.manifest.base.as_deref() != Some(updated_at.as_str())
        || folder.has_local_changes()
      {
        let id = folder.manifest.id.as_deref().unwrap_or_default();
        folder::write_manifest(&folder.path, id, updated_at, draft)?;
      }
      return Ok(None);
    }
    Change::Conflict { .. } => {
      return Ok(Some(Pushed {
        template: folder.name.clone(),
        id: folder.manifest.id.clone().unwrap_or_default(),
        status: "conflict",
        published: false,
      }));
    }
    Change::Missing | Change::BlockEditor => return Ok(None),
  };

  let id = server.id;
  let saved = Draft {
    html: draft.html.clone(),
    text: draft.text.clone(),
    ..server.draft
  };
  folder::write_manifest(&folder.path, &id, &server.updated_at, &saved)?;
  let published = args.publish;
  if published {
    api.post(&["v1", "templates", &id, "publish"], &()).await?;
  }
  Ok(Some(Pushed {
    template: folder.name.clone(),
    id,
    status,
    published,
  }))
}

fn get_update_body<'a>(
  draft: &'a Draft,
  fields: &[&str],
  base: Option<&'a str>,
) -> TemplateBody<'a> {
  let has = |field: &str| fields.contains(&field);
  TemplateBody {
    name: has("name").then_some(draft.name.as_str()),
    subject: has("subject").then_some(draft.subject.as_str()),
    from: has("from").then_some(draft.from.as_str()),
    reply_to: has("reply_to").then_some(draft.reply_to.as_deref()),
    preheader: has("preheader").then_some(draft.preheader.as_str()),
    editor: None,
    html: has("content.html").then_some(draft.html.as_str()),
    text: has("content.txt").then_some(draft.text.as_deref()),
    base_updated_at: base,
  }
}

fn get_conflict_names(plans: &[Plan<'_>]) -> Vec<String> {
  plans
    .iter()
    .filter(|plan| matches!(plan.change, Change::Conflict { .. }))
    .map(|plan| plan.folder.name.clone())
    .collect()
}

fn get_question(pushes: usize, publishes: usize, publish: bool) -> String {
  let count = |count: usize| {
    if count == 1 { "1 template".to_owned() } else { format!("{count} templates") }
  };
  match (pushes, publish) {
    (0, _) => format!(
      "Publish {}? Sends that use them switch to the new version.",
      count(publishes)
    ),
    (_, true) => format!(
      "Push and publish {}? Sends that use them switch to the new version.",
      count(pushes + publishes)
    ),
    (1, false) => "Push 1 template as a draft?".to_owned(),
    (_, false) => format!("Push {} as drafts?", count(pushes)),
  }
}

fn print_plan(plans: &[Plan<'_>], context: &Context) -> Result<()> {
  if context.output.is_json() {
    let changes: Vec<PlannedChange> = plans
      .iter()
      .filter(|plan| !matches!(plan.change, Change::Unchanged { publishes: false, .. }))
      .map(|plan| PlannedChange {
        template: &plan.folder.name,
        id: plan.folder.manifest.id.as_deref(),
        status: plan.change.status(),
        fields: match &plan.change {
          Change::Modified { fields, .. } => fields,
          _ => &[],
        },
        reason: plan.change.reason(),
      })
      .collect();
    let conflicts = get_conflict_names(plans);
    let next = get_next_steps(&conflicts, &[], &PushArgs::default());
    let mut report = json!({ "changes": changes, "next": next });
    if context.dry_run {
      report = json!({ "status": "planned", "changes": changes, "next": next });
    }
    return context.output.print_json(&report);
  }

  let rows: Vec<Value> = plans
    .iter()
    .map(|plan| {
      let (status, change) = describe_change(&plan.change);
      json!({ "status": status, "template": plan.folder.name, "change": change })
    })
    .collect();
  anstream::println!();
  context.output.print_table(&rows, &PLAN_COLUMNS);
  if context.dry_run {
    print_summary("Dry run. Nothing was changed.", context);
  }
  Ok(())
}

fn describe_change(change: &Change) -> (&'static str, String) {
  match change {
    Change::Added => ("Added", "new template".to_owned()),
    Change::Modified { fields, overwrites: None } => ("Modified", fields.join(", ")),
    Change::Modified { fields, overwrites: Some(changed_at) } => (
      "Modified",
      format!(
        "{}, overwrites a change from {}",
        fields.join(", "),
        format_day(changed_at)
      ),
    ),
    Change::Unchanged { publishes: true, .. } => {
      ("Unchanged", "publish the draft".to_owned())
    }
    Change::Unchanged { .. } => ("Unchanged", String::new()),
    Change::Conflict { changed_at } => {
      ("Conflict", format!("changed in Inboxjot on {}", format_day(changed_at)))
    }
    Change::Missing => {
      ("Missing", "not in Inboxjot, remove the id to create it".to_owned())
    }
    Change::BlockEditor => ("Skipped", "block editor".to_owned()),
  }
}

fn format_day(timestamp: &str) -> String {
  timestamp
    .parse::<jiff::Timestamp>()
    .map(|timestamp| {
      timestamp
        .to_zoned(jiff::tz::TimeZone::system())
        .strftime("%b %-d")
        .to_string()
    })
    .unwrap_or_else(|_| timestamp.to_owned())
}

fn get_outcome(pushed: &Pushed) -> Outcome<'_> {
  let text = match (pushed.status, pushed.published) {
    ("conflict", _) => {
      return (
        Mark::Error,
        &pushed.template,
        "not pushed, the server copy is newer".to_owned(),
      );
    }
    ("created", true) => "created and published",
    ("created", false) => "created",
    (_, true) => "published",
    (_, false) => "draft saved",
  };
  (Mark::Done, &pushed.template, text.to_owned())
}

fn get_next_steps(conflicts: &[String], saved: &[&str], args: &PushArgs) -> Vec<Next> {
  let mut next = Vec::new();
  if !conflicts.is_empty() {
    next.push(Next {
      command: format!("inboxjot templates pull {}", conflicts.join(" ")),
      description: "Get the server copy",
    });
    next.push(Next {
      command: format!("inboxjot templates push {} --force", conflicts.join(" ")),
      description: "Overwrite the server copy",
    });
  }
  match saved {
    [] => {}
    [id] => next.push(Next {
      command: format!("inboxjot templates publish {id}"),
      description: "Make the draft live",
    }),
    _ if !args.publish => next.push(Next {
      command: "inboxjot templates push --publish".to_owned(),
      description: "Make the drafts live",
    }),
    _ => {}
  }
  next
}

fn print_next_steps(
  conflicts: &[String],
  saved: &[&str],
  args: &PushArgs,
  context: &Context,
) {
  let next = get_next_steps(conflicts, saved, args);
  let steps: Vec<(&str, &str)> = next
    .iter()
    .map(|next| (next.description, next.command.as_str()))
    .collect();
  context.output.print_next(&steps);
}

fn get_conflict_error() -> Error {
  Error::conflict("Some templates changed in Inboxjot since the last pull.")
}
