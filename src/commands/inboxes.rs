use clap::{Args, Subcommand};
use inboxjot::{
  CreateInbox, GetInboundStats, InboxDestination, ListInboxes, UpdateInbox,
};
use jiff::Zoned;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::api::{Api, Page};
use crate::cli::ListArgs;
use crate::commands::stats::{Period, parse_period};
use crate::context::Context;
use crate::error::{Error, Result};
use crate::output::{Column, column, status_column};

const LIST_COLUMNS: [Column; 6] = [
  column("Name", "name"),
  column("Address", "address"),
  column("Destination", "destination"),
  status_column("Status", "status"),
  column("Received (30d)", "stats.received"),
  column("Last message", "stats.last_message_at"),
];

const DETAIL_ROWS: [Column; 16] = [
  column("Name", "name"),
  column("ID", "id"),
  column("Address", "address"),
  column("Destination", "destination"),
  column("Webhook", "webhook_endpoint.id"),
  column("Forward to", "forward_to"),
  status_column("Forward status", "forward_status"),
  column("Approver", "forward_approver.name"),
  status_column("Status", "status"),
  column("Paused", "paused_at"),
  column("Received (30d)", "stats.received"),
  column("Failed (30d)", "stats.failed"),
  column("Held (30d)", "stats.held"),
  column("Last message", "stats.last_message_at"),
  column("Created", "created_at"),
  column("Updated", "updated_at"),
];

const STATS_ROWS: [Column; 13] = [
  column("From", "from"),
  column("To", "to"),
  column("Received", "total.received"),
  column("Delivered", "total.delivered"),
  column("Webhook", "total.webhook"),
  column("API", "total.api"),
  column("Forwarded", "total.forwarded"),
  column("Spam", "total.spam"),
  column("Virus", "total.virus"),
  column("Auth failed", "total.auth_failed"),
  column("Failed", "total.failed"),
  column("Rejected", "total.rejected"),
  column("Active inboxes", "total.active_inboxes"),
];

#[derive(Debug, Subcommand)]
pub enum InboxesCommand {
  #[command(
    about = "List inboxes",
    after_help = examples!("inboxjot inboxes list", "inboxjot inboxes list --search support"),
    alias = "ls",
  )]
  List(ListInboxesArgs),
  #[command(
    about = "Show an inbox",
    after_help = examples!("inboxjot inboxes inspect support@inbound.acme.dev"),
  )]
  Inspect(InboxArgs),
  #[command(
    about = "Create an inbox that receives mail",
    after_help = examples!(
      "inboxjot inboxes create --address support@inbound.acme.dev --webhook whk_123",
      "inboxjot inboxes create --address support --api",
      "inboxjot inboxes create --address billing@inbound.acme.dev --forward-to riti@acme.dev",
    ),
  )]
  Create(CreateArgs),
  #[command(
    about = "Change an inbox",
    after_help = examples!("inboxjot inboxes update inb_123 --name Support --api"),
  )]
  Update(UpdateArgs),
  #[command(
    about = "Keep new mail in an inbox without delivering it",
    after_help = examples!("inboxjot inboxes pause inb_123"),
  )]
  Pause(InboxArgs),
  #[command(
    about = "Deliver mail again, with the mail kept while paused",
    after_help = examples!("inboxjot inboxes resume inb_123"),
  )]
  Resume(InboxArgs),
  #[command(
    about = "Send a test message to an inbox",
    after_help = examples!("inboxjot inboxes test inb_123"),
  )]
  Test(InboxArgs),
  #[command(
    name = "resend-link",
    about = "Send the forward approval or confirmation link again",
    after_help = examples!("inboxjot inboxes resend-link inb_123"),
  )]
  ResendLink(InboxArgs),
  #[command(
    about = "Show counts of received mail",
    after_help = examples!(
      "inboxjot inboxes stats",
      "inboxjot inboxes stats --period 30d --inbox inb_123",
    ),
  )]
  Stats(StatsArgs),
  #[command(
    about = "Delete an inbox",
    after_help = examples!("inboxjot inboxes delete inb_123"),
    alias = "rm",
  )]
  Delete(InboxArgs),
}

#[derive(Debug, Args)]
pub struct ListInboxesArgs {
  #[command(flatten)]
  pub page: ListArgs,

  #[arg(long, value_name = "TEXT", help = "Search inbox names and addresses")]
  pub search: Option<String>,
}

#[derive(Debug, Args)]
pub struct InboxArgs {
  #[arg(value_name = "INBOX", help = "Inbox ID, address or name")]
  pub inbox: String,
}

#[derive(Debug, Args)]
pub struct CreateArgs {
  #[arg(
    long,
    value_name = "ADDRESS",
    help = "Full address on a receiving domain, or only the part before the @ for the shared address"
  )]
  pub address: String,

  #[arg(long, help = "Inbox name; defaults to the address")]
  pub name: Option<String>,

  #[command(flatten)]
  pub destination: DestinationArgs,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
  #[arg(value_name = "INBOX", help = "Inbox ID, address or name")]
  pub inbox: String,

  #[arg(long, help = "New inbox name")]
  pub name: Option<String>,

  #[arg(
    long,
    value_name = "ADDRESS",
    help = "New full address, or only the part before the @ for the shared address"
  )]
  pub address: Option<String>,

  #[command(flatten)]
  pub destination: DestinationArgs,
}

#[derive(Debug, Args)]
#[group(multiple = false)]
pub struct DestinationArgs {
  #[arg(long, value_name = "ADDRESS", help = "Forward each message to this address")]
  pub forward_to: Option<String>,

  #[arg(
    long,
    value_name = "ENDPOINT",
    help = "Post each message to this webhook endpoint ID or URL"
  )]
  pub webhook: Option<String>,

  #[arg(long, help = "Store each message for the API to fetch")]
  pub api: bool,
}

#[derive(Debug, Args)]
pub struct StatsArgs {
  #[arg(
    long,
    value_name = "PERIOD",
    default_value = "7d",
    value_parser = parse_period,
    help = "Count mail from this long ago until today, such as 30d, or from a date such as 2026-11-01"
  )]
  pub period: Period,

  #[arg(long, value_name = "INBOX", help = "Count only the mail of this inbox")]
  pub inbox: Option<String>,
}

struct Destination {
  kind: InboxDestination,
  webhook_endpoint_id: Option<String>,
  forward_to: Option<String>,
}

pub async fn run(command: InboxesCommand, context: &Context) -> Result<()> {
  match command {
    InboxesCommand::List(args) => list(&args, context).await,
    InboxesCommand::Inspect(args) => inspect(&args, context).await,
    InboxesCommand::Create(args) => create(args, context).await,
    InboxesCommand::Update(args) => update(args, context).await,
    InboxesCommand::Pause(args) => set_paused(&args, true, context).await,
    InboxesCommand::Resume(args) => set_paused(&args, false, context).await,
    InboxesCommand::Test(args) => send_test(&args, context).await,
    InboxesCommand::ResendLink(args) => resend_link(&args, context).await,
    InboxesCommand::Stats(args) => show_stats(&args, context).await,
    InboxesCommand::Delete(args) => delete(&args, context).await,
  }
}

async fn list(args: &ListInboxesArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading inboxes…");
  let query = ListInboxes {
    search: args.search.clone(),
    ..ListInboxes::default()
  };
  let page = api.list(&["v1", "inboxes"], &query, &args.page.to_page()).await?;

  context.output.print_list(
    &page,
    &LIST_COLUMNS,
    "inboxes",
    Some(("add one", "inboxjot inboxes create --address <address> --api")),
  )
}

async fn inspect(args: &InboxArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading the inbox…");
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let inbox = api.get(&["v1", "inboxes", &id], &()).await?;

  context.output.print_detail(&inbox, &DETAIL_ROWS)
}

async fn create(args: CreateArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Creating the inbox…");
  let Some(destination) = resolve_destination(&api, args.destination).await? else {
    return Err(Error::usage(
      "missing_destination",
      "Add --forward-to, --webhook or --api.",
    ));
  };
  let (local_part, domain_id) = resolve_address(&api, &args.address).await?;
  let body = CreateInbox {
    name: args.name.unwrap_or(args.address),
    local_part,
    destination: destination.kind,
    domain_id,
    webhook_endpoint_id: destination.webhook_endpoint_id,
    forward_to: destination.forward_to,
  };
  let inbox = api.post(&["v1", "inboxes"], &body).await?;

  let headline = format!("Created {}", get_text(&inbox, "address"));
  context.output.print_result(
    &inbox,
    &headline,
    "id",
    &[column("Destination", "destination"), column("Status", "status")],
  )?;
  explain_forwarding(&inbox, context);
  Ok(())
}

async fn update(args: UpdateArgs, context: &Context) -> Result<()> {
  let has_destination = args.destination.api
    || args.destination.webhook.is_some()
    || args.destination.forward_to.is_some();
  if args.name.is_none() && args.address.is_none() && !has_destination {
    return Err(Error::usage("missing_input", "Add an option to change the inbox."));
  }

  let api = context.api().await?.loading("Saving the inbox…");
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let mut body = UpdateInbox { name: args.name, ..UpdateInbox::default() };
  if let Some(address) = &args.address {
    let (local_part, domain_id) = resolve_address(&api, address).await?;
    body.local_part = Some(local_part);
    body.domain_id = Some(domain_id);
  }
  if let Some(destination) = resolve_destination(&api, args.destination).await? {
    body.destination = Some(destination.kind);
    body.webhook_endpoint_id = destination.webhook_endpoint_id.map(Some);
    body.forward_to = destination.forward_to.map(Some);
  }
  let inbox = api.patch(&["v1", "inboxes", &id], &body).await?;

  let headline = format!("Updated {}", get_text(&inbox, "address"));
  context.output.print_result(&inbox, &headline, "id", &[])?;
  explain_forwarding(&inbox, context);
  Ok(())
}

async fn set_paused(args: &InboxArgs, paused: bool, context: &Context) -> Result<()> {
  let message = if paused { "Pausing the inbox…" } else { "Resuming the inbox…" };
  let api = context.api().await?.loading(message);
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let body = UpdateInbox { paused: Some(paused), ..UpdateInbox::default() };
  let inbox = api.patch(&["v1", "inboxes", &id], &body).await?;

  let verb = if paused { "Paused" } else { "Resumed" };
  let headline = format!("{verb} {}", get_text(&inbox, "address"));
  context
    .output
    .print_result(&inbox, &headline, "id", &[column("Status", "status")])
}

async fn send_test(args: &InboxArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Sending a test message…");
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let result = api.post(&["v1", "inboxes", &id, "test"], &()).await?;

  context.output.print_result(
    &result,
    &format!("Sent a test message to {id}"),
    "id",
    &[],
  )?;
  context
    .output
    .next("See it with:", &format!("inboxjot messages list --inbox {id}"));
  Ok(())
}

async fn resend_link(args: &InboxArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Sending the link…");
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let inbox = api.post(&["v1", "inboxes", &id, "forwarding", "resend"], &()).await?;

  let headline = if get_text(&inbox, "forward_status") == "awaiting_approval" {
    format!("Sent the approval link to {}", get_approver(&inbox))
  } else {
    format!("Sent the confirmation link to {}", get_text(&inbox, "forward_to"))
  };
  context.output.print_result(&inbox, &headline, "id", &[])
}

async fn show_stats(args: &StatsArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Loading stats…");
  let today = Zoned::now().date();
  if args.period.start > today {
    return Err(Error::usage("invalid_since", "The start date is in the future."));
  }
  let inbox_id = match &args.inbox {
    Some(inbox) => Some(resolve_inbox_id(&api, inbox).await?),
    None => None,
  };
  let query = GetInboundStats {
    from: args.period.start.to_string(),
    to: today.to_string(),
    tz: TimeZone::system().iana_name().map(str::to_owned),
    inbox_id,
    compare: None,
  };
  let report = api.get(&["v1", "inbound", "stats"], &query).await?;

  context.output.print_detail(&report, &STATS_ROWS)
}

async fn delete(args: &InboxArgs, context: &Context) -> Result<()> {
  let api = context.api().await?.loading("Deleting the inbox…");
  let id = resolve_inbox_id(&api, &args.inbox).await?;
  let inbox = api.get(&["v1", "inboxes", &id], &()).await?;
  let address = get_text(&inbox, "address").to_owned();

  context.confirm_delete(
    &format!("Delete {address}?"),
    "Mail to this address stops arriving. Its messages stay.",
  )?;

  api.delete(&["v1", "inboxes", &id]).await?;
  let result = json!({ "id": id, "address": address, "deleted": true });
  context
    .output
    .print_removal(&result, &format!("Deleted {address}"), "id", &[])
}

pub async fn resolve_inbox_id(api: &Api, selector: &str) -> Result<String> {
  if selector.starts_with("inb_") {
    return Ok(selector.to_owned());
  }

  let query = ListInboxes {
    search: Some(selector.to_owned()),
    ..ListInboxes::default()
  };
  let page = api
    .list(&["v1", "inboxes"], &query, &Page { all: true, ..Default::default() })
    .await?;
  find_inbox(&page, selector).ok_or_else(|| {
    Error::failed("not_found", format!("No inbox has the name or address {selector}."))
      .with_next("inboxjot inboxes list", "List the inboxes")
  })
}

fn find_inbox(page: &Value, selector: &str) -> Option<String> {
  page
    .get("data")
    .and_then(Value::as_array)?
    .iter()
    .find(|inbox| {
      get_text(inbox, "address").eq_ignore_ascii_case(selector)
        || get_text(inbox, "name") == selector
    })
    .map(|inbox| get_text(inbox, "id").to_owned())
}

async fn resolve_address(api: &Api, address: &str) -> Result<(String, Option<String>)> {
  let Some((local_part, host)) = address.rsplit_once('@') else {
    return Ok((address.to_owned(), None));
  };

  let page = api
    .list(&["v1", "domains"], &(), &Page { all: true, ..Default::default() })
    .await?;
  let domain_id = find_receiving_domain(&page, host).ok_or_else(|| {
    Error::usage("not_found", format!("No receiving domain uses the host {host}."))
      .with_reason("For the shared address, give only the part before the @.")
      .with_next("inboxjot domains list", "List the domains")
  })?;

  Ok((local_part.to_owned(), Some(domain_id)))
}

fn find_receiving_domain(page: &Value, host: &str) -> Option<String> {
  page
    .get("data")
    .and_then(Value::as_array)?
    .iter()
    .find(|domain| get_text(domain, "receiving_host").eq_ignore_ascii_case(host))
    .map(|domain| get_text(domain, "id").to_owned())
}

async fn resolve_destination(
  api: &Api,
  args: DestinationArgs,
) -> Result<Option<Destination>> {
  if let Some(address) = args.forward_to {
    return Ok(Some(Destination {
      kind: InboxDestination::Forward,
      webhook_endpoint_id: None,
      forward_to: Some(address),
    }));
  }

  if let Some(endpoint) = args.webhook {
    return Ok(Some(Destination {
      kind: InboxDestination::Webhook,
      webhook_endpoint_id: Some(resolve_webhook_id(api, &endpoint).await?),
      forward_to: None,
    }));
  }

  Ok(args.api.then_some(Destination {
    kind: InboxDestination::Api,
    webhook_endpoint_id: None,
    forward_to: None,
  }))
}

async fn resolve_webhook_id(api: &Api, selector: &str) -> Result<String> {
  if selector.starts_with("whk_") {
    return Ok(selector.to_owned());
  }

  let page = api
    .list(&["v1", "webhooks"], &(), &Page { all: true, ..Default::default() })
    .await?;
  page
    .get("data")
    .and_then(Value::as_array)
    .and_then(|endpoints| {
      endpoints
        .iter()
        .find(|endpoint| get_text(endpoint, "url") == selector)
    })
    .map(|endpoint| get_text(endpoint, "id").to_owned())
    .ok_or_else(|| {
      Error::failed("not_found", format!("No webhook endpoint has the URL {selector}."))
        .with_next(format!("inboxjot webhooks create --url {selector}"), "Create it")
    })
}

fn explain_forwarding(inbox: &Value, context: &Context) {
  match get_text(inbox, "forward_status") {
    "awaiting_approval" => context.output.info(&format!(
      "Mail waits until {} approves the forward from the email we sent.",
      get_approver(inbox)
    )),
    "pending" => context.output.info(&format!(
      "Mail waits until someone at {} clicks the confirmation link.",
      get_text(inbox, "forward_to")
    )),
    _ => return,
  }
  context.output.next(
    "Send the link again with:",
    &format!("inboxjot inboxes resend-link {}", get_text(inbox, "id")),
  );
}

fn get_approver(inbox: &Value) -> &str {
  inbox
    .pointer("/forward_approver/name")
    .and_then(Value::as_str)
    .unwrap_or("the member who connected the AI tool")
}

fn get_text<'a>(value: &'a Value, key: &str) -> &'a str {
  value.get(key).and_then(Value::as_str).unwrap_or_default()
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use super::{find_inbox, find_receiving_domain};

  #[test]
  fn finds_the_domain_that_receives_on_a_host() {
    let page = json!({ "data": [
      { "id": "dom_1", "name": "acme.dev", "receiving_host": null },
      { "id": "dom_2", "name": "acme.com", "receiving_host": "inbound.acme.com" },
    ]});

    assert_eq!(
      find_receiving_domain(&page, "Inbound.Acme.com").as_deref(),
      Some("dom_2")
    );
    assert_eq!(find_receiving_domain(&page, "acme.dev"), None);
  }

  #[test]
  fn finds_an_inbox_by_address_or_name() {
    let page = json!({ "data": [
      { "id": "inb_1", "name": "Support", "address": "support@inbound.acme.com" },
    ]});

    assert_eq!(find_inbox(&page, "SUPPORT@inbound.acme.com").as_deref(), Some("inb_1"));
    assert_eq!(find_inbox(&page, "Support").as_deref(), Some("inb_1"));
    assert_eq!(find_inbox(&page, "support"), None);
  }
}
