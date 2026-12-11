use std::time::Duration;

use clap::{Args, Subcommand};
use reqwest::header::ACCEPT;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

use crate::api::{AGENT_HEADER, read_api_error};
use crate::commands::open::open_browser;
use crate::context::Context;
use crate::error::{Error, Next, Result};
use crate::output::format_count;
use crate::ui::spinner;
use crate::ui::style::{ACTION, SECONDARY, TITLE};
use crate::ui::text::{Line, Span};
use crate::update::build_http;

const DOCS_URL: &str = "https://inboxjot.com";
const DOCS_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_LINES: usize = 1_000;

#[derive(Debug, Args)]
pub struct DocsArgs {
  #[command(subcommand)]
  pub command: Option<DocsCommand>,
}

#[derive(Debug, Subcommand)]
pub enum DocsCommand {
  #[command(
    about = "Search the docs and the guides",
    after_help = examples!(
      "inboxjot docs search \"verify webhook signature\"",
      "inboxjot docs search idempotency --limit 10",
    ),
  )]
  Search(SearchArgs),
  #[command(
    about = "Print a docs page as Markdown",
    after_help = examples!(
      "inboxjot docs read /docs/webhooks",
      "inboxjot docs read /docs/webhooks#verify-the-signature",
    ),
  )]
  Read(ReadArgs),
  #[command(
    about = "Open a docs page in the browser",
    after_help = examples!("inboxjot docs open", "inboxjot docs open /docs/templates"),
  )]
  Open(OpenArgs),
}

#[derive(Debug, Args)]
pub struct SearchArgs {
  #[arg(
    value_name = "QUERY",
    required = true,
    help = "What to find, such as \"retry a send\""
  )]
  pub query: Vec<String>,

  #[arg(
    short = 'n',
    long,
    default_value_t = 5,
    value_parser = clap::value_parser!(u8).range(1..=20),
    help = "Show at most this many pages, up to 20"
  )]
  pub limit: u8,
}

#[derive(Debug, Args)]
pub struct ReadArgs {
  #[arg(
    value_name = "PAGE",
    help = "Docs path or URL, such as /docs/webhooks; add #section to print one part"
  )]
  pub page: String,
}

#[derive(Debug, Args)]
pub struct OpenArgs {
  #[arg(value_name = "PAGE", help = "Docs path or URL, such as /docs/templates")]
  pub page: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct SearchResult {
  title: String,
  section: String,
  description: String,
  path: String,
  url: String,
}

#[derive(Debug, Deserialize)]
struct SearchPage {
  data: Vec<SearchResult>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct IndexSection {
  title: String,
  pages: Vec<IndexPage>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct IndexPage {
  title: String,
  path: String,
  description: String,
}

#[derive(Debug, PartialEq, Eq)]
struct PageRef {
  path: String,
  anchor: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Heading {
  line: usize,
  level: usize,
  anchor: String,
}

pub async fn run(args: DocsArgs, context: &Context) -> Result<()> {
  match args.command {
    None => list(context).await,
    Some(DocsCommand::Search(args)) => search(&args, context).await,
    Some(DocsCommand::Read(args)) => read(&args, context).await,
    Some(DocsCommand::Open(args)) => open(&args, context),
  }
}

async fn list(context: &Context) -> Result<()> {
  let docs_url = get_docs_url()?;
  let index_url = join_url(&docs_url, "/llms.txt")?;
  let text = fetch_text(context, index_url, "Loading the docs…").await?;
  let sections = parse_index(&text, &docs_url);

  if context.output.is_json() {
    let next = [Next {
      command: "inboxjot docs search <question>".to_owned(),
      description: "Find the page that answers a question",
    }];
    return context
      .output
      .print_json(&json!({ "sections": sections, "next": next }));
  }

  if !context.output.is_stdout_tty() {
    for section in &sections {
      for page in &section.pages {
        context
          .output
          .print_line(&format!("{}\t{}\t{}", section.title, page.title, page.path));
      }
    }
    return Ok(());
  }

  let width = sections
    .iter()
    .flat_map(|section| &section.pages)
    .map(|page| page.title.width())
    .max()
    .unwrap_or(0);
  for (index, section) in sections.iter().enumerate() {
    if index > 0 {
      anstream::println!();
    }
    anstream::println!(
      "{}",
      Line::from(Span::styled(format!("  {}", section.title), TITLE))
    );
    for page in &section.pages {
      let padding = " ".repeat(width - page.title.width() + 3);
      anstream::println!(
        "{}",
        Line::new(vec![
          Span::raw(format!("    {}{padding}", page.title)),
          Span::styled(page.path.clone(), SECONDARY),
        ])
      );
    }
  }
  context.output.print_next(&[
    ("find a page", "inboxjot docs search <question>"),
    ("read a page", "inboxjot docs read <path>"),
  ]);
  Ok(())
}

async fn search(args: &SearchArgs, context: &Context) -> Result<()> {
  let query = args.query.join(" ");
  let mut url = join_url(
    &Url::parse(&context.get_api_url()?).map_err(to_url_error)?,
    "/v1/docs/search",
  )?;
  url
    .query_pairs_mut()
    .append_pair("query", &query)
    .append_pair("limit", &args.limit.to_string());

  let http = build_http(DOCS_TIMEOUT)?;
  let mut request = http.get(url);
  if let Some(agent) = context.get_agent_id() {
    request = request.header(AGENT_HEADER, agent);
  }
  let loading = context.output.shows_loading().then_some("Searching the docs…");
  let response = spinner::show_loading(loading, async {
    let response = request.send().await?;
    let status = response.status();
    let body = response.bytes().await?;
    Ok::<_, reqwest::Error>((status, body))
  })
  .await?;
  let (status, body) = response;
  if !status.is_success() {
    return Err(read_api_error(status, &body));
  }
  let results = serde_json::from_slice::<SearchPage>(&body)?.data;

  print_results(&results, &query, context)
}

fn print_results(results: &[SearchResult], query: &str, context: &Context) -> Result<()> {
  let first = results.first().map(|result| result.path.clone());
  let read_command = first.as_ref().map(|path| format!("inboxjot docs read {path}"));

  if context.output.is_json() {
    let next: Vec<Next> = read_command
      .iter()
      .map(|command| Next {
        command: command.clone(),
        description: "Read the page",
      })
      .collect();
    return context
      .output
      .print_json(&json!({ "results": results, "next": next }));
  }

  if results.is_empty() {
    if context.output.is_rich() {
      anstream::eprintln!(
        "{}",
        Line::from(Span::styled(format!("  No docs match “{query}”."), SECONDARY))
      );
      context.output.print_next(&[("list every page", "inboxjot docs")]);
    } else {
      anstream::eprintln!("No docs match \"{query}\".");
    }
    return Ok(());
  }

  if !context.output.is_stdout_tty() {
    for result in results {
      context
        .output
        .print_line(&format!("{}\t{} › {}", result.path, result.section, result.title));
    }
    return Ok(());
  }

  for (index, result) in results.iter().enumerate() {
    if index > 0 {
      anstream::println!();
    }
    let heading = if result.section.is_empty() || result.section == result.title {
      result.title.clone()
    } else {
      format!("{} › {}", result.section, result.title)
    };
    anstream::println!("{}", Line::from(Span::styled(format!("  {heading}"), TITLE)));
    if !result.description.is_empty() {
      anstream::println!(
        "{}",
        Line::from(Span::styled(format!("  {}", result.description), SECONDARY))
      );
    }
    anstream::println!(
      "{}",
      Line::from(Span::styled(format!("  {}", result.path), ACTION))
    );
  }
  if let Some(command) = &read_command {
    context.output.print_next(&[("read a page", command)]);
  }
  Ok(())
}

async fn read(args: &ReadArgs, context: &Context) -> Result<()> {
  let docs_url = get_docs_url()?;
  let page = parse_page(&args.page, &docs_url)?;
  let url = join_url(&docs_url, &format!("{}.md", page.path))?;
  let markdown = fetch_text(context, url.clone(), "Loading the page…")
    .await
    .map_err(|error| explain_missing_page(error, &page.path))?;

  let lines: Vec<&str> = markdown.lines().collect();
  let headings = find_headings(&lines);
  let (start, end) = match &page.anchor {
    Some(anchor) => find_section(&headings, anchor, lines.len())
      .ok_or_else(|| get_unknown_section_error(&page, &headings))?,
    None => (0, lines.len()),
  };
  let shown_end = end.min(start + MAX_LINES);
  let text = lines[start..shown_end].join("\n");
  let hint = (shown_end < end).then(|| {
    let rest = headings
      .iter()
      .find(|heading| heading.line >= shown_end && heading.line < end)
      .map_or_else(
        || format!("Read the rest at {url}."),
        |heading| {
          format!(
            "Read one part with inboxjot docs read {}#{}.",
            page.path, heading.anchor
          )
        },
      );
    format!(
      "Cut at {} of {} lines. {rest}",
      format_count(MAX_LINES as u64),
      format_count((end - start) as u64)
    )
  });

  if context.output.prints_raw_content() {
    context.output.print_content(text.trim_end())?;
    if let Some(hint) = &hint {
      context.output.print_content(&format!("\n{hint}"))?;
    }
    return Ok(());
  }

  context.output.print_json(&json!({
    "path": page.path,
    "anchor": page.anchor,
    "url": url.as_str(),
    "markdown": text,
    "hint": hint,
  }))
}

fn open(args: &OpenArgs, context: &Context) -> Result<()> {
  let docs_url = get_docs_url()?;
  let url = match &args.page {
    Some(page) => {
      let page = parse_page(page, &docs_url)?;
      let mut url = join_url(&docs_url, &page.path)?;
      url.set_fragment(page.anchor.as_deref());
      url
    }
    None => join_url(&docs_url, "/docs")?,
  };

  if context.output.is_json() {
    context.output.print_json(&json!({ "url": url.as_str() }))?;
  } else {
    context.output.print_line(url.as_str());
  }
  if !open_browser(url.as_str()) {
    context.output.info("Open the address above in your browser.");
  }
  Ok(())
}

async fn fetch_text(context: &Context, url: Url, loading: &str) -> Result<String> {
  let http = build_http(DOCS_TIMEOUT)?;
  let request = http.get(url).header(ACCEPT, "text/markdown, text/plain;q=0.9");
  let loading = context.output.shows_loading().then_some(loading);
  let (status, body) = spinner::show_loading(loading, async {
    let response = request.send().await?;
    let status = response.status();
    let body = response.text().await?;
    Ok::<_, reqwest::Error>((status, body))
  })
  .await?;

  if status == StatusCode::NOT_FOUND {
    return Err(Error::failed("page_not_found", "The docs have no page at this path."));
  }
  if !status.is_success() {
    return Err(Error::failed(
      "docs_unavailable",
      format!("The docs answered with status {}.", status.as_u16()),
    ));
  }
  Ok(body)
}

fn explain_missing_page(error: Error, path: &str) -> Error {
  if error.name != "page_not_found" {
    return error;
  }
  let topic = path.rsplit('/').next().unwrap_or_default().replace('-', " ");
  Error::failed("page_not_found", format!("The docs have no page at {path}."))
    .with_next(
      format!("inboxjot docs search {}", shlex::try_quote(&topic).unwrap_or_default()),
      "Search the docs",
    )
    .with_next("inboxjot docs", "List every page")
}

fn get_unknown_section_error(page: &PageRef, headings: &[Heading]) -> Error {
  let anchor = page.anchor.as_deref().unwrap_or_default();
  let anchors: Vec<&str> = headings
    .iter()
    .filter(|heading| heading.level > 1)
    .map(|heading| heading.anchor.as_str())
    .collect();
  let mut error =
    Error::usage("unknown_section", format!("{} has no section #{anchor}.", page.path));
  if !anchors.is_empty() {
    error = error.with_reason(format!("Sections: {}.", anchors.join(", ")));
  }
  error.with_next(format!("inboxjot docs read {}", page.path), "Read the whole page")
}

fn get_docs_url() -> Result<Url> {
  let url = std::env::var("INBOXJOT_DOCS_URL")
    .ok()
    .filter(|url| !url.is_empty())
    .unwrap_or_else(|| DOCS_URL.to_owned());
  Url::parse(&url).map_err(to_url_error)
}

fn to_url_error(error: impl std::fmt::Display) -> Error {
  Error::usage("invalid_url", format!("The URL is not valid: {error}"))
}

fn join_url(base: &Url, path: &str) -> Result<Url> {
  base.join(path).map_err(to_url_error)
}

fn parse_page(input: &str, docs_url: &Url) -> Result<PageRef> {
  let input = input.trim();
  let (path, anchor) = match Url::parse(input) {
    Ok(url) => {
      if url.host_str() != docs_url.host_str() {
        return Err(Error::usage(
          "invalid_page",
          format!("{input} is not a page of the Inboxjot docs."),
        ));
      }
      (url.path().to_owned(), url.fragment().map(str::to_owned))
    }
    Err(_) => match input.split_once('#') {
      Some((path, anchor)) => (path.to_owned(), Some(anchor.to_owned())),
      None => (input.to_owned(), None),
    },
  };

  let path = path.trim_end_matches('/').trim_end_matches(".md");
  let path = match path.trim_start_matches('/') {
    "" => "/docs".to_owned(),
    rest if rest.starts_with("docs") || rest.starts_with("blog") => format!("/{rest}"),
    rest => format!("/docs/{rest}"),
  };
  let anchor = anchor.filter(|anchor| !anchor.is_empty());
  Ok(PageRef { path, anchor })
}

fn parse_index(text: &str, docs_url: &Url) -> Vec<IndexSection> {
  let mut sections: Vec<IndexSection> = Vec::new();
  for line in text.lines() {
    if let Some(title) = line.strip_prefix("## ") {
      sections.push(IndexSection { title: title.trim().to_owned(), pages: Vec::new() });
      continue;
    }
    let (Some(section), Some(page)) =
      (sections.last_mut(), parse_index_link(line, docs_url))
    else {
      continue;
    };
    section.pages.push(page);
  }
  sections.retain(|section| !section.pages.is_empty());
  sections
}

fn parse_index_link(line: &str, docs_url: &Url) -> Option<IndexPage> {
  let rest = line.trim_start().strip_prefix("- [")?;
  let (title, rest) = rest.split_once("](")?;
  let (link, rest) = rest.split_once(')')?;
  let description = rest.trim_start_matches(':').trim();
  let path = match Url::parse(link) {
    Ok(url) if url.host_str() == docs_url.host_str() => url.path().to_owned(),
    Ok(_) => return None,
    Err(_) => link.to_owned(),
  };

  Some(IndexPage {
    title: title.to_owned(),
    path: path.trim_end_matches(".md").to_owned(),
    description: description.to_owned(),
  })
}

fn find_headings(lines: &[&str]) -> Vec<Heading> {
  let mut headings = Vec::new();
  let mut fence: Option<&str> = None;

  for (index, line) in lines.iter().enumerate() {
    let trimmed = line.trim_start();
    let marker = ["```", "~~~"].into_iter().find(|marker| trimmed.starts_with(marker));
    match (fence, marker) {
      (None, Some(marker)) => {
        fence = Some(marker);
        continue;
      }
      (Some(open), Some(marker)) if open == marker => {
        fence = None;
        continue;
      }
      (Some(_), _) => continue,
      (None, None) => {}
    }

    let level = trimmed.chars().take_while(|character| *character == '#').count();
    let Some(title) = trimmed.get(level..).and_then(|rest| rest.strip_prefix(' ')) else {
      continue;
    };
    if !(1..=6).contains(&level) {
      continue;
    }
    let anchor = slugify(title.trim().trim_end_matches('#').trim());
    headings.push(Heading { line: index, level, anchor });
  }

  headings
}

fn find_section(
  headings: &[Heading],
  anchor: &str,
  total: usize,
) -> Option<(usize, usize)> {
  let anchor = anchor.to_lowercase();
  let position = headings.iter().position(|heading| heading.anchor == anchor)?;
  let heading = &headings[position];
  let end = headings[position + 1..]
    .iter()
    .find(|next| next.level <= heading.level)
    .map_or(total, |next| next.line);
  Some((heading.line, end))
}

fn slugify(title: &str) -> String {
  let mut slug = String::with_capacity(title.len());
  for character in strip_inline_markup(title).to_lowercase().chars() {
    if character.is_ascii_alphanumeric() {
      slug.push(character);
    } else if !slug.ends_with('-') {
      slug.push('-');
    }
  }
  slug.trim_matches('-').to_owned()
}

fn strip_inline_markup(title: &str) -> String {
  let mut text = String::with_capacity(title.len());
  let mut rest = title;
  while let Some(start) = rest.find('[') {
    let Some((label, after)) = rest[start + 1..].split_once("](") else {
      break;
    };
    let Some((_, after)) = after.split_once(')') else {
      break;
    };
    text.push_str(&rest[..start]);
    text.push_str(label);
    rest = after;
  }
  text.push_str(rest);
  text.replace(['`', '*'], "")
}

#[cfg(test)]
mod tests {
  use reqwest::Url;

  use super::{
    Heading, IndexPage, IndexSection, PageRef, find_headings, find_section, parse_index,
    parse_page, slugify,
  };

  fn docs_url() -> Url {
    Url::parse("https://inboxjot.com").unwrap()
  }

  #[test]
  fn reads_a_page_from_a_path_a_name_or_a_url() {
    let page = |input: &str| parse_page(input, &docs_url()).unwrap();
    let webhooks = PageRef { path: "/docs/webhooks".to_owned(), anchor: None };

    assert_eq!(page("/docs/webhooks"), webhooks);
    assert_eq!(page("webhooks"), webhooks);
    assert_eq!(page("docs/webhooks.md"), webhooks);
    assert_eq!(page("https://inboxjot.com/docs/webhooks.md"), webhooks);
    assert_eq!(
      page("/docs/webhooks#verify-the-signature").anchor.as_deref(),
      Some("verify-the-signature")
    );
    assert_eq!(page("/blog/launch").path, "/blog/launch");
    assert!(parse_page("https://example.com/docs/webhooks", &docs_url()).is_err());
  }

  #[test]
  fn slugs_headings_like_the_docs_site() {
    assert_eq!(slugify("Verify the Signature"), "verify-the-signature");
    assert_eq!(slugify("Use `Idempotency-Key`"), "use-idempotency-key");
    assert_eq!(slugify("What's [next](/docs/x)?"), "what-s-next");
    assert_eq!(slugify("Step 2: Send — Done"), "step-2-send-done");
  }

  #[test]
  fn finds_a_section_and_skips_code() {
    let markdown = "# Webhooks\nIntro\n## Verify\nText\n```sh\n# not a heading\n```\n### Steps\nMore\n## Retry\nEnd";
    let lines: Vec<&str> = markdown.lines().collect();
    let headings = find_headings(&lines);

    assert_eq!(
      headings,
      [
        Heading { line: 0, level: 1, anchor: "webhooks".to_owned() },
        Heading { line: 2, level: 2, anchor: "verify".to_owned() },
        Heading { line: 7, level: 3, anchor: "steps".to_owned() },
        Heading { line: 9, level: 2, anchor: "retry".to_owned() },
      ]
    );
    assert_eq!(find_section(&headings, "verify", lines.len()), Some((2, 9)));
    assert_eq!(find_section(&headings, "retry", lines.len()), Some((9, 11)));
    assert_eq!(find_section(&headings, "nope", lines.len()), None);
  }

  #[test]
  fn reads_the_sections_of_llms_txt() {
    let text = "# Inboxjot Docs\n\n> About\n\n## Sending\n\n- [Domains](https://inboxjot.com/docs/domains.md): Add a domain.\n- [Other](https://example.com/x.md): Skip.\n\n## Empty\n";

    assert_eq!(
      parse_index(text, &docs_url()),
      [IndexSection {
        title: "Sending".to_owned(),
        pages: vec![IndexPage {
          title: "Domains".to_owned(),
          path: "/docs/domains".to_owned(),
          description: "Add a domain.".to_owned(),
        }],
      }]
    );
  }
}
