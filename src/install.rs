use std::path::{Path, PathBuf};

use serde::Serialize;

pub const NPM_VARIABLE: &str = "INBOXJOT_MANAGED_BY_NPM";

const NPM_UPGRADE: [&str; 4] = ["npm", "install", "-g", "@inboxjot/cli@latest"];
const HOMEBREW_UPGRADE: [&str; 3] = ["brew", "upgrade", "inboxjot/tap/inboxjot"];
const HOMEBREW_CELLARS: [&str; 3] =
  ["/opt/homebrew/Cellar", "/usr/local/Cellar", "/home/linuxbrew/.linuxbrew/Cellar"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMethod {
  Npm,
  Homebrew,
  Unknown,
}

impl InstallMethod {
  pub fn get_upgrade_command(self) -> Option<&'static [&'static str]> {
    match self {
      Self::Npm => Some(&NPM_UPGRADE),
      Self::Homebrew => Some(&HOMEBREW_UPGRADE),
      Self::Unknown => None,
    }
  }
}

pub fn get_all_upgrade_commands() -> [String; 2] {
  [NPM_UPGRADE.join(" "), HOMEBREW_UPGRADE.join(" ")]
}

pub fn detect_install_method() -> InstallMethod {
  let is_managed_by_npm =
    std::env::var_os(NPM_VARIABLE).is_some_and(|value| value == "1");
  let cellars = get_homebrew_cellars(
    std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from),
    std::env::var_os("HOMEBREW_CELLAR").map(PathBuf::from),
  );
  find_install_method(is_managed_by_npm, get_current_exe().as_deref(), &cellars)
}

pub fn get_current_exe() -> Option<PathBuf> {
  std::env::current_exe().ok()?.canonicalize().ok()
}

pub fn get_installed_exe(method: InstallMethod, exe: &Path) -> PathBuf {
  if method == InstallMethod::Homebrew
    && let Some(path) = get_homebrew_opt_path(exe)
  {
    return path;
  }
  exe.to_path_buf()
}

fn find_install_method(
  is_managed_by_npm: bool,
  exe: Option<&Path>,
  cellars: &[PathBuf],
) -> InstallMethod {
  if is_managed_by_npm {
    return InstallMethod::Npm;
  }
  match exe {
    Some(exe) if cellars.iter().any(|cellar| exe.starts_with(cellar)) => {
      InstallMethod::Homebrew
    }
    _ => InstallMethod::Unknown,
  }
}

fn get_homebrew_cellars(
  prefix: Option<PathBuf>,
  cellar: Option<PathBuf>,
) -> Vec<PathBuf> {
  let mut cellars: Vec<PathBuf> = HOMEBREW_CELLARS.iter().map(PathBuf::from).collect();
  cellars.extend(prefix.map(|prefix| prefix.join("Cellar")));
  cellars.extend(cellar);
  cellars
}

fn get_homebrew_opt_path(exe: &Path) -> Option<PathBuf> {
  let cellar = exe
    .ancestors()
    .find(|path| path.file_name().is_some_and(|name| name == "Cellar"))?;
  let mut parts = exe.strip_prefix(cellar).ok()?.components();
  let formula = parts.next()?;
  parts.next()?;
  Some(cellar.parent()?.join("opt").join(formula).join(parts.as_path()))
}

#[cfg(test)]
mod tests {
  use std::path::{Path, PathBuf};

  use super::{
    InstallMethod, find_install_method, get_homebrew_cellars, get_installed_exe,
  };

  fn find(is_managed_by_npm: bool, exe: &str) -> InstallMethod {
    let cellars = get_homebrew_cellars(Some(PathBuf::from("/custom/brew")), None);
    find_install_method(is_managed_by_npm, Some(Path::new(exe)), &cellars)
  }

  #[test]
  fn trusts_the_npm_wrapper_first() {
    assert_eq!(
      find(true, "/opt/homebrew/Cellar/inboxjot/0.1.1/bin/inboxjot"),
      InstallMethod::Npm
    );
    assert_eq!(
      find(true, "/usr/lib/node_modules/@inboxjot/cli-linux-x64/bin/inboxjot"),
      InstallMethod::Npm
    );
  }

  #[test]
  fn finds_a_homebrew_keg() {
    for exe in [
      "/opt/homebrew/Cellar/inboxjot/0.1.1/bin/inboxjot",
      "/usr/local/Cellar/inboxjot/0.1.1/bin/ij",
      "/home/linuxbrew/.linuxbrew/Cellar/inboxjot/0.1.1/bin/inboxjot",
      "/custom/brew/Cellar/inboxjot/0.1.1/bin/inboxjot",
    ] {
      assert_eq!(find(false, exe), InstallMethod::Homebrew, "{exe}");
    }
  }

  #[test]
  fn does_not_take_other_paths_for_homebrew() {
    for exe in [
      "/opt/homebrew/lib/node_modules/@inboxjot/cli-darwin-arm64/bin/inboxjot",
      "/usr/local/bin/inboxjot",
      "/Users/riti/.cargo/bin/inboxjot",
      "/opt/homebrew-cellar/inboxjot",
    ] {
      assert_eq!(find(false, exe), InstallMethod::Unknown, "{exe}");
    }
    let cellars = get_homebrew_cellars(None, None);
    assert_eq!(find_install_method(false, None, &cellars), InstallMethod::Unknown);
  }

  #[test]
  fn reads_the_homebrew_version_from_the_opt_link() {
    let exe = Path::new("/opt/homebrew/Cellar/inboxjot/0.1.1/bin/inboxjot");
    assert_eq!(
      get_installed_exe(InstallMethod::Homebrew, exe),
      PathBuf::from("/opt/homebrew/opt/inboxjot/bin/inboxjot")
    );
    let npm = Path::new("/usr/lib/node_modules/@inboxjot/cli-linux-x64/bin/inboxjot");
    assert_eq!(get_installed_exe(InstallMethod::Npm, npm), npm);
  }

  #[test]
  fn names_the_upgrade_command() {
    assert_eq!(
      InstallMethod::Npm
        .get_upgrade_command()
        .map(|command| command.join(" ")),
      Some("npm install -g @inboxjot/cli@latest".to_owned())
    );
    assert_eq!(
      InstallMethod::Homebrew
        .get_upgrade_command()
        .map(|command| command.join(" ")),
      Some("brew upgrade inboxjot/tap/inboxjot".to_owned())
    );
    assert_eq!(InstallMethod::Unknown.get_upgrade_command(), None);
  }
}
