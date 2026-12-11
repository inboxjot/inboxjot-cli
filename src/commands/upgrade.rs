use std::path::Path;
use std::process::Command;
use std::time::Duration;

use semver::Version;
use serde::Serialize;
use serde_json::json;

use crate::context::Context;
use crate::error::{Error, Result};
use crate::install::{self, InstallMethod};
use crate::ui::style::{ACTION, DIM};
use crate::ui::text::{Line, Span};
use crate::update;

const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
  UpToDate,
  Upgraded,
  Unverified,
  Manual,
}

#[derive(Debug, Serialize)]
struct Report {
  status: Status,
  install_method: InstallMethod,
  version: Version,
  latest_version: Option<Version>,
  installed_version: Option<Version>,
  commands: Vec<String>,
}

pub async fn run(context: &Context) -> Result<()> {
  let method = install::detect_install_method();
  let current = update::get_current_version();
  let latest = read_latest_version(context).await;
  let mut report = Report {
    status: Status::UpToDate,
    install_method: method,
    version: current.clone(),
    latest_version: latest.clone(),
    installed_version: None,
    commands: Vec::new(),
  };

  if latest.as_ref().is_some_and(|latest| latest <= &current) {
    return print_report(&report, context);
  }
  let Some(command) = method.get_upgrade_command() else {
    report.status = Status::Manual;
    report.commands = install::get_all_upgrade_commands().into();
    return print_report(&report, context);
  };

  report.commands = vec![command.join(" ")];
  let exe = install::get_current_exe();
  run_package_manager(command, context)?;
  report.installed_version =
    exe.and_then(|exe| read_installed_version(&install::get_installed_exe(method, &exe)));
  if let (Some(latest), Some(installed)) = (&latest, &report.installed_version)
    && installed <= &current
  {
    let text = command.join(" ");
    return Err(
      Error::failed(
        "upgrade_unchanged",
        format!("The Inboxjot CLI is still {installed}."),
      )
      .with_reason(format!("{text} finished, but did not install {latest}."))
      .with_next(text, "Run the upgrade by hand"),
    );
  }
  report.status = match &report.installed_version {
    Some(installed) if installed > &current => Status::Upgraded,
    Some(_) => Status::UpToDate,
    None => Status::Unverified,
  };
  print_report(&report, context)
}

async fn read_latest_version(context: &Context) -> Option<Version> {
  let spinner = context.output.start_spinner("Checking for a new version…", &[]);
  let latest = match update::build_http(CHECK_TIMEOUT) {
    Ok(http) => update::fetch_latest_version(&http, &update::get_registry_url()).await,
    Err(error) => Err(error),
  };
  spinner.finish();
  latest
    .inspect_err(|_| {
      if !context.output.is_json() {
        context.output.warn("Could not check the latest version.");
      }
    })
    .ok()
}

fn run_package_manager(command: &[&str], context: &Context) -> Result<()> {
  let text = command.join(" ");
  let [program, args @ ..] = command else {
    return Ok(());
  };
  if context.dry_run {
    return Err(Error::planned(json!({ "run": text })));
  }
  let path = which::which(program).map_err(|_| {
    Error::failed("package_manager_not_found", format!("Could not find {program}."))
      .with_next(text.clone(), "Run the upgrade by hand")
  })?;

  if !context.output.is_json() {
    context.output.info(&format!("Running {text}"));
  }
  let status = Command::new(path)
    .args(args)
    .env("HOMEBREW_AUTO_UPDATE_SECS", "0")
    .stdout(std::io::stderr())
    .status()?;
  if status.success() {
    return Ok(());
  }

  let code = status
    .code()
    .map_or_else(|| "a signal".to_owned(), |code| code.to_string());
  Err(
    Error::failed("upgrade_failed", format!("{text} failed."))
      .with_reason(format!("It exited with {code}."))
      .with_next(text, "Run the upgrade by hand"),
  )
}

fn read_installed_version(exe: &Path) -> Option<Version> {
  let output = Command::new(exe)
    .arg("--version")
    .env(update::OPT_OUT_VARIABLE, "1")
    .output()
    .ok()
    .filter(|output| output.status.success())?;
  parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

fn parse_version_output(text: &str) -> Option<Version> {
  Version::parse(text.trim().strip_prefix("inboxjot ")?).ok()
}

fn print_report(report: &Report, context: &Context) -> Result<()> {
  if context.output.is_json() {
    return context.output.print_json(&serde_json::to_value(report)?);
  }

  let output = &context.output;
  let version = report.installed_version.as_ref().unwrap_or(&report.version);
  match report.status {
    Status::UpToDate => {
      output.done("The Inboxjot CLI is up to date", &version.to_string());
    }
    Status::Upgraded => {
      output
        .done("Upgraded the Inboxjot CLI", &format!("{} → {version}", report.version));
    }
    Status::Unverified => {
      output.warn("The upgrade finished, but the new version could not be read.");
      output.next("Check the version:", "inboxjot --version");
    }
    Status::Manual => print_manual_steps(report, context),
  }
  Ok(())
}

fn print_manual_steps(report: &Report, context: &Context) {
  let output = &context.output;
  output.warn("Could not tell how the Inboxjot CLI was installed. Nothing was changed.");
  if let Some(latest) = &report.latest_version {
    output.info(&format!("Version {latest} is available. You have {}.", report.version));
  }
  output.info("Run the command for the way you installed it:");
  let labels = ["with npm", "with Homebrew"];
  for (command, label) in report.commands.iter().zip(labels) {
    if output.is_rich() {
      let line = Line::new(vec![
        Span::raw("    "),
        Span::styled(command.clone(), ACTION),
        Span::styled(format!("   {label}"), DIM),
      ]);
      anstream::eprintln!("{line}");
    } else {
      anstream::eprintln!("    {command}");
    }
  }
}

#[cfg(test)]
mod tests {
  use semver::Version;

  use super::parse_version_output;

  #[test]
  fn reads_the_version_line() {
    assert_eq!(parse_version_output("inboxjot 0.1.2\n"), Some(Version::new(0, 1, 2)));
    assert_eq!(parse_version_output("ij 0.1.2\n"), None);
    assert_eq!(parse_version_output(""), None);
  }
}
