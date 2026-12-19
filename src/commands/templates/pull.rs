use std::path::Path;

use clap::Args;
use serde::Serialize;
use serde_json::{Value, json};

use super::folder::{self, Folder, Server};
use super::{Outcome, print_outcomes, print_summary};
use crate::api::Page;
use crate::context::Context;
use crate::error::{Error, Next, Result};
use crate::ui::mark::Mark;

#[derive(Debug, Args)]
pub struct PullArgs {
  #[arg(
    value_name = "TEMPLATE",
    help = "Pull only these templates, by name, folder name, alias or ID"
  )]
  pub names: Vec<String>,

  #[arg(long, help = "Overwrite local changes with the copy in Inboxjot")]
  pub force: bool,
}

#[derive(Debug, Serialize)]
struct Pulled {
  template: String,
  id: String,
  status: Status,
  #[serde(skip_serializing_if = "Option::is_none")]
  reason: Option<Reason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
  Written,
  Unchanged,
  Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
  LocalChanges,
  BlockEditor,
}

pub async fn run(args: &PullArgs, context: &Context) -> Result<()> {
  let root = Path::new(folder::ROOT);
  let folders = folder::read_all(root)?;
  let api = context.api().await?.loading("Pulling templates…");
  let page = api
    .list(&["v1", "templates"], &(), &Page { all: true, ..Page::default() })
    .await?;
  let listed = page
    .get("data")
    .and_then(Value::as_array)
    .cloned()
    .unwrap_or_default();
  let listed = select_templates(&listed, &folders, &args.names)?;

  let mut taken: Vec<String> = folders.iter().map(|folder| folder.name.clone()).collect();
  let mut pulled = Vec::new();
  for item in listed {
    let id = read(item, "id");
    let local = folders
      .iter()
      .find(|folder| folder.manifest.id.as_deref() == Some(id));
    let pull = match local {
      Some(local) if local.has_local_changes() && !args.force => Pulled {
        template: local.name.clone(),
        id: id.to_owned(),
        status: Status::Skipped,
        reason: Some(Reason::LocalChanges),
      },
      Some(local)
        if !local.has_local_changes()
          && local.manifest.updated_at.as_deref() == Some(read(item, "updated_at")) =>
      {
        Pulled {
          template: local.name.clone(),
          id: id.to_owned(),
          status: Status::Unchanged,
          reason: None,
        }
      }
      _ => {
        let template = api.get(&["v1", "templates", id], &()).await?;
        pull_template(&Server::from_value(&template), local, &mut taken, context)?
      }
    };
    pulled.push(pull);
  }

  print_report(&pulled, context)
}

fn select_templates<'a>(
  listed: &'a [Value],
  folders: &[Folder],
  names: &[String],
) -> Result<Vec<&'a Value>> {
  if names.is_empty() {
    return Ok(listed.iter().collect());
  }

  let matches = |item: &Value, name: &str| {
    let id = read(item, "id");
    let title = read(item, "name");
    id == name
      || item.get("alias").and_then(Value::as_str) == Some(name)
      || title.eq_ignore_ascii_case(name)
      || folder::get_free_name(title, id, &[]) == name
      || folders
        .iter()
        .any(|folder| folder.manifest.id.as_deref() == Some(id) && folder.name == name)
  };
  if let Some(missing) = names
    .iter()
    .find(|name| !listed.iter().any(|item| matches(item, name)))
  {
    return Err(
      Error::usage(
        "template_not_found",
        format!("No template in Inboxjot matches {missing}."),
      )
      .with_next("inboxjot templates list", "List the templates"),
    );
  }

  Ok(
    listed
      .iter()
      .filter(|item| names.iter().any(|name| matches(item, name)))
      .collect(),
  )
}

fn pull_template(
  server: &Server,
  local: Option<&Folder>,
  taken: &mut Vec<String>,
  context: &Context,
) -> Result<Pulled> {
  let name = local.map_or_else(
    || folder::get_free_name(&server.draft.name, &server.id, taken),
    |local| local.name.clone(),
  );
  let mut pulled = Pulled {
    template: name.clone(),
    id: server.id.clone(),
    status: Status::Written,
    reason: None,
  };

  if !server.is_html {
    pulled.status = Status::Skipped;
    pulled.reason = Some(Reason::BlockEditor);
    return Ok(pulled);
  }
  if let Some(local) = local
    && local.draft == server.draft
  {
    pulled.status = Status::Unchanged;
    if !context.dry_run {
      folder::write_manifest(&local.path, server, &server.draft)?;
    }
    return Ok(pulled);
  }

  if local.is_none() {
    taken.push(name.clone());
  }
  if !context.dry_run {
    let path = Path::new(folder::ROOT).join(&name);
    folder::write(&path, server)?;
  }
  Ok(pulled)
}

fn print_report(pulled: &[Pulled], context: &Context) -> Result<()> {
  let count = |status: Status| pulled.iter().filter(|pull| pull.status == status).count();
  let has_local_changes =
    pulled.iter().any(|pull| pull.reason == Some(Reason::LocalChanges));
  let next = has_local_changes.then(|| Next {
    command: "inboxjot templates pull --force".to_owned(),
    description: "Overwrite local changes",
  });

  if context.output.is_json() {
    let mut report = json!({ "directory": folder::ROOT, "templates": pulled });
    if context.dry_run {
      report =
        json!({ "status": "planned", "directory": folder::ROOT, "templates": pulled });
    }
    if let Some(next) = &next {
      report["next"] = json!([next]);
    }
    return context.output.print_json(&report);
  }

  let outcomes: Vec<Outcome> = pulled
    .iter()
    .filter(|pull| pull.status != Status::Unchanged)
    .map(|pull| match (pull.status, pull.reason) {
      (Status::Skipped, Some(Reason::LocalChanges)) => {
        (Mark::Warning, pull.template.as_str(), "local changes, skipped".to_owned())
      }
      (Status::Skipped, _) => {
        (Mark::Removed, pull.template.as_str(), "block editor, skipped".to_owned())
      }
      _ => (Mark::Done, pull.template.as_str(), "written".to_owned()),
    })
    .collect();
  print_outcomes(&outcomes, context);

  let summary = [
    (count(Status::Written), "written"),
    (count(Status::Unchanged), "unchanged"),
    (count(Status::Skipped), "skipped"),
  ]
  .iter()
  .filter(|(count, _)| *count > 0)
  .map(|(count, label)| format!("{count} {label}"))
  .collect::<Vec<_>>()
  .join(", ");
  let summary = if summary.is_empty() { "No templates".to_owned() } else { summary };
  let lead = if context.dry_run { "Dry run. Nothing was changed. " } else { "" };
  print_summary(&format!("{lead}{summary} in {}", folder::ROOT), context);
  if let Some(next) = &next {
    context.output.print_next(&[(next.description, &next.command)]);
  }
  Ok(())
}

fn read<'a>(item: &'a Value, field: &str) -> &'a str {
  item.get(field).and_then(Value::as_str).unwrap_or_default()
}
