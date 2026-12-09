use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use etcetera::BaseStrategy;
use jiff::Timestamp;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::api::{CLI_USER_AGENT, get_fallback_roots};
use crate::cli::Command;
use crate::error::{Error, Result};
use crate::install::detect_install_method;
use crate::output::{BOLD, Output};
use crate::ui::style::{ACTION, DIM, SECONDARY};
use crate::ui::text::{Line, Span};

pub const OPT_OUT_VARIABLE: &str = "INBOXJOT_NO_UPDATE_NOTIFIER";

const REGISTRY_URL: &str = "https://registry.npmjs.org";
const PACKAGE: &str = "@inboxjot/cli";
const CACHE_FILE: &str = "update-check.json";
const CHECK_INTERVAL_SECONDS: i64 = 24 * 60 * 60;
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
struct Cache {
  latest_version: Option<Version>,
  checked_at: i64,
}

#[derive(Deserialize)]
struct DistTags {
  latest: Version,
}

#[derive(Debug)]
pub struct UpdateCheck {
  cached: Option<Version>,
  refresh: Option<JoinHandle<Option<Version>>>,
}

impl UpdateCheck {
  fn start(path: PathBuf, registry_url: String, now: i64) -> Self {
    let cache = read_cache(&path);
    let cached = cache.as_ref().and_then(|cache| cache.latest_version.clone());
    if cache.as_ref().is_some_and(|cache| !is_stale(cache, now)) {
      return Self { cached, refresh: None };
    }

    let previous = cached.clone();
    let refresh = std::thread::spawn(move || {
      let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
      runtime.block_on(refresh_cache(&path, &registry_url, previous, now))
    });
    Self { cached, refresh: Some(refresh) }
  }

  fn read_latest_version(self) -> Option<Version> {
    match self.refresh {
      Some(refresh) if refresh.is_finished() => {
        refresh.join().ok().flatten().or(self.cached)
      }
      _ => self.cached,
    }
  }

  pub fn print_notice(self) {
    let current = get_current_version();
    let Some(latest) = find_newer_version(self.read_latest_version(), &current) else {
      return;
    };
    let command = detect_install_method()
      .get_upgrade_command()
      .map_or_else(|| "inboxjot upgrade".to_owned(), |command| command.join(" "));
    anstream::eprintln!();
    for line in render_notice(&current, &latest, &command) {
      anstream::eprintln!("{line}");
    }
  }
}

pub fn start_check(command: &Command, output: &Output) -> Option<UpdateCheck> {
  let has_terminals = output.is_rich() && output.is_stdout_tty();
  if !is_check_wanted(command, has_terminals, |name| std::env::var_os(name)) {
    return None;
  }
  let path = get_cache_path().ok()?;
  Some(UpdateCheck::start(path, get_registry_url(), Timestamp::now().as_second()))
}

pub fn get_current_version() -> Version {
  Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(0, 0, 0))
}

pub fn get_registry_url() -> String {
  std::env::var("INBOXJOT_REGISTRY_URL")
    .ok()
    .filter(|url| !url.is_empty())
    .unwrap_or_else(|| REGISTRY_URL.to_owned())
}

pub fn build_http(timeout: Duration) -> Result<reqwest::Client> {
  Ok(
    reqwest::Client::builder()
      .user_agent(CLI_USER_AGENT)
      .timeout(timeout)
      .tls_certs_merge(get_fallback_roots())
      .build()?,
  )
}

pub async fn fetch_latest_version(
  http: &reqwest::Client,
  registry_url: &str,
) -> Result<Version> {
  let url =
    format!("{}/-/package/{PACKAGE}/dist-tags", registry_url.trim_end_matches('/'));
  let tags: DistTags = http.get(url).send().await?.error_for_status()?.json().await?;
  Ok(tags.latest)
}

pub fn find_newer_version(latest: Option<Version>, current: &Version) -> Option<Version> {
  latest.filter(|latest| latest > current)
}

fn is_check_wanted(
  command: &Command,
  has_terminals: bool,
  read_env: impl Fn(&str) -> Option<OsString>,
) -> bool {
  let is_quiet_command =
    matches!(command, Command::Upgrade | Command::Completion(_) | Command::Help(_));
  let is_ci = read_env("CI").is_some();
  let is_opted_out = read_env(OPT_OUT_VARIABLE).is_some_and(|value| !value.is_empty());
  has_terminals && !is_quiet_command && !is_ci && !is_opted_out
}

fn get_cache_path() -> Result<PathBuf> {
  let strategy = etcetera::choose_base_strategy().map_err(|error| {
    Error::failed("config_error", format!("Could not find the home directory: {error}"))
  })?;
  let dir = strategy.state_dir().unwrap_or_else(|| strategy.cache_dir());
  Ok(dir.join("inboxjot").join(CACHE_FILE))
}

fn is_stale(cache: &Cache, now: i64) -> bool {
  !(0..CHECK_INTERVAL_SECONDS).contains(&(now - cache.checked_at))
}

async fn refresh_cache(
  path: &Path,
  registry_url: &str,
  previous: Option<Version>,
  now: i64,
) -> Option<Version> {
  let latest = match build_http(CHECK_TIMEOUT) {
    Ok(http) => fetch_latest_version(&http, registry_url).await.ok(),
    Err(_) => None,
  };
  let latest_version = latest.or(previous);
  let cache = Cache {
    latest_version: latest_version.clone(),
    checked_at: now,
  };
  let _ = write_cache(path, &cache);
  latest_version
}

fn read_cache(path: &Path) -> Option<Cache> {
  serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn write_cache(path: &Path, cache: &Cache) -> Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let draft = path.with_extension("json.tmp");
  fs::write(&draft, serde_json::to_string(cache)?)?;
  fs::rename(&draft, path)?;
  Ok(())
}

fn render_notice(
  current: &Version,
  latest: &Version,
  command: &str,
) -> [Line<'static>; 2] {
  [
    Line::new(vec![
      Span::styled("  Inboxjot CLI ", SECONDARY),
      Span::styled(latest.to_string(), BOLD),
      Span::styled(format!(" is available. You have {current}."), SECONDARY),
    ]),
    Line::new(vec![
      Span::styled("  Run ", DIM),
      Span::styled(command.to_owned(), ACTION),
      Span::styled(" to update.", DIM),
    ]),
  ]
}

#[cfg(test)]
mod tests {
  use std::ffi::OsString;

  use semver::Version;
  use tempfile::TempDir;
  use wiremock::matchers::{method, path};
  use wiremock::{Mock, MockServer, ResponseTemplate};

  use super::{
    CHECK_INTERVAL_SECONDS, Cache, UpdateCheck, fetch_latest_version, find_newer_version,
    is_check_wanted, is_stale, read_cache, refresh_cache, render_notice, write_cache,
  };
  use crate::cli::Command;
  use crate::commands::completion::CompletionArgs;
  use crate::commands::help::HelpArgs;

  const NOW: i64 = 1_800_000_000;
  const DIST_TAGS: &str = "/-/package/@inboxjot/cli/dist-tags";

  fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
  }

  fn read_no_env(_: &str) -> Option<OsString> {
    None
  }

  async fn mount_latest(server: &MockServer, latest: &str) {
    Mock::given(method("GET"))
      .and(path(DIST_TAGS))
      .respond_with(
        ResponseTemplate::new(200)
          .set_body_json(serde_json::json!({ "latest": latest, "next": "0.9.0-beta.1" })),
      )
      .mount(server)
      .await;
  }

  #[test]
  fn compares_versions_by_semver() {
    let current = version("0.1.9");
    assert_eq!(
      find_newer_version(Some(version("0.1.10")), &current),
      Some(version("0.1.10"))
    );
    assert_eq!(find_newer_version(Some(version("0.1.9")), &current), None);
    assert_eq!(find_newer_version(Some(version("0.1.8")), &current), None);
    assert_eq!(
      find_newer_version(Some(version("0.2.0-beta.1")), &current),
      Some(version("0.2.0-beta.1"))
    );
    assert_eq!(
      find_newer_version(Some(version("0.2.0")), &version("0.2.0-beta.1")),
      Some(version("0.2.0"))
    );
    assert_eq!(find_newer_version(None, &current), None);
  }

  #[test]
  fn checks_only_in_a_terminal_for_normal_commands() {
    assert!(is_check_wanted(&Command::Doctor, true, read_no_env));
    assert!(!is_check_wanted(&Command::Doctor, false, read_no_env));
    assert!(!is_check_wanted(&Command::Upgrade, true, read_no_env));
    let completion =
      Command::Completion(CompletionArgs { shell: clap_complete::Shell::Zsh });
    assert!(!is_check_wanted(&completion, true, read_no_env));
    let help = Command::Help(HelpArgs { path: Vec::new(), all: false });
    assert!(!is_check_wanted(&help, true, read_no_env));
  }

  #[test]
  fn skips_the_check_in_ci_and_when_turned_off() {
    let ci = |name: &str| (name == "CI").then(|| OsString::from("true"));
    assert!(!is_check_wanted(&Command::Doctor, true, ci));
    let opted_out =
      |name: &str| (name == "INBOXJOT_NO_UPDATE_NOTIFIER").then(|| OsString::from("1"));
    assert!(!is_check_wanted(&Command::Doctor, true, opted_out));
    let empty = |name: &str| (name == "INBOXJOT_NO_UPDATE_NOTIFIER").then(OsString::new);
    assert!(is_check_wanted(&Command::Doctor, true, empty));
  }

  #[test]
  fn refreshes_the_cache_once_a_day() {
    let fresh = Cache { latest_version: None, checked_at: NOW - 60 };
    assert!(!is_stale(&fresh, NOW));
    let old = Cache {
      latest_version: None,
      checked_at: NOW - CHECK_INTERVAL_SECONDS,
    };
    assert!(is_stale(&old, NOW));
    let ahead = Cache { latest_version: None, checked_at: NOW + 60 };
    assert!(is_stale(&ahead, NOW));
  }

  #[test]
  fn reads_back_the_cache_it_writes() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("state/update-check.json");
    assert_eq!(read_cache(&path), None);
    let cache = Cache {
      latest_version: Some(version("0.2.0")),
      checked_at: NOW,
    };
    write_cache(&path, &cache).unwrap();
    assert_eq!(read_cache(&path), Some(cache));
    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(read_cache(&path), None);
  }

  #[tokio::test]
  async fn reads_the_latest_dist_tag() {
    let server = MockServer::start().await;
    mount_latest(&server, "0.3.1").await;
    let http = reqwest::Client::new();
    assert_eq!(
      fetch_latest_version(&http, &server.uri()).await.unwrap(),
      version("0.3.1")
    );
  }

  #[tokio::test]
  async fn keeps_the_last_known_version_when_the_registry_fails() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
      .respond_with(ResponseTemplate::new(503))
      .mount(&server)
      .await;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("update-check.json");

    let latest = refresh_cache(&path, &server.uri(), Some(version("0.2.0")), NOW).await;
    assert_eq!(latest, Some(version("0.2.0")));
    let cache = read_cache(&path).unwrap();
    assert_eq!(
      cache,
      Cache {
        latest_version: Some(version("0.2.0")),
        checked_at: NOW
      }
    );
  }

  #[tokio::test(flavor = "multi_thread")]
  async fn refreshes_a_stale_cache_in_the_background() {
    let server = MockServer::start().await;
    mount_latest(&server, "9.0.0").await;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("update-check.json");
    let stale = Cache {
      latest_version: Some(version("0.2.0")),
      checked_at: NOW - CHECK_INTERVAL_SECONDS,
    };
    write_cache(&path, &stale).unwrap();

    let check = UpdateCheck::start(path.clone(), server.uri(), NOW);
    assert_eq!(check.cached, Some(version("0.2.0")));
    while !check.refresh.as_ref().unwrap().is_finished() {
      tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(check.read_latest_version(), Some(version("9.0.0")));
    assert_eq!(read_cache(&path).unwrap().latest_version, Some(version("9.0.0")));
  }

  #[tokio::test]
  async fn uses_a_fresh_cache_without_a_request() {
    let server = MockServer::start().await;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("update-check.json");
    write_cache(
      &path,
      &Cache {
        latest_version: Some(version("0.4.0")),
        checked_at: NOW - 60,
      },
    )
    .unwrap();

    let check = UpdateCheck::start(path, server.uri(), NOW);
    assert!(check.refresh.is_none());
    assert_eq!(check.read_latest_version(), Some(version("0.4.0")));
    assert!(server.received_requests().await.unwrap().is_empty());
  }

  #[test]
  fn names_the_command_in_the_notice() {
    let lines = render_notice(
      &version("0.1.1"),
      &version("0.2.0"),
      "brew upgrade inboxjot/tap/inboxjot",
    );
    assert_eq!(
      lines[0].render(false),
      "  Inboxjot CLI 0.2.0 is available. You have 0.1.1."
    );
    assert_eq!(
      lines[1].render(false),
      "  Run brew upgrade inboxjot/tap/inboxjot to update."
    );
  }
}
