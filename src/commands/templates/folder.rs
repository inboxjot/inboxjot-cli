use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

pub const ROOT: &str = "inboxjot/templates";
const MANIFEST_FILE: &str = "template.json";
const HTML_FILE: &str = "content.html";
const TEXT_FILE: &str = "content.txt";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub id: Option<String>,
  pub name: String,
  #[serde(default)]
  pub subject: String,
  #[serde(default)]
  pub from: String,
  #[serde(default)]
  pub reply_to: Option<String>,
  #[serde(default)]
  pub preheader: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub etag: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub updated_at: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub checksum: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Draft {
  pub name: String,
  pub subject: String,
  pub from: String,
  pub reply_to: Option<String>,
  pub preheader: String,
  pub html: String,
  pub text: Option<String>,
}

#[derive(Debug)]
pub struct Folder {
  pub name: String,
  pub path: PathBuf,
  pub manifest: Manifest,
  pub draft: Draft,
}

#[derive(Clone, Debug)]
pub struct Server {
  pub id: String,
  pub etag: String,
  pub updated_at: String,
  pub is_html: bool,
  pub draft: Draft,
}

impl Draft {
  pub fn get_checksum(&self) -> String {
    let bytes = serde_json::to_vec(self).unwrap_or_default();
    Sha256::digest(bytes)
      .iter()
      .fold(String::with_capacity(64), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
      })
  }

  pub fn get_changed_fields(&self, other: &Self) -> Vec<&'static str> {
    [
      ("name", self.name != other.name),
      ("subject", self.subject != other.subject),
      ("from", self.from != other.from),
      ("reply_to", self.reply_to != other.reply_to),
      ("preheader", self.preheader != other.preheader),
      (HTML_FILE, self.html != other.html),
      (TEXT_FILE, self.text != other.text),
    ]
    .into_iter()
    .filter_map(|(field, changed)| changed.then_some(field))
    .collect()
  }
}

impl Server {
  pub fn from_value(template: &Value) -> Self {
    let read = |field: &str| {
      template
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
    };
    let is_custom_text =
      template.get("text_mode").and_then(Value::as_str) == Some("custom");

    Self {
      id: read("id"),
      etag: read("etag"),
      updated_at: read("updated_at"),
      is_html: template.get("editor").and_then(Value::as_str) == Some("html"),
      draft: Draft {
        name: read("name"),
        subject: read("subject"),
        from: read("from"),
        reply_to: template.get("reply_to").and_then(Value::as_str).map(str::to_owned),
        preheader: read("preheader"),
        html: read("html"),
        text: is_custom_text.then(|| read("text")),
      },
    }
  }
}

impl Folder {
  pub fn has_local_changes(&self) -> bool {
    self.manifest.checksum.as_deref() != Some(self.draft.get_checksum().as_str())
  }

  pub fn matches(&self, name: &str) -> bool {
    self.name == name
      || self.manifest.id.as_deref() == Some(name)
      || self.manifest.name.eq_ignore_ascii_case(name)
  }
}

pub fn read_all(root: &Path) -> Result<Vec<Folder>> {
  let entries = match std::fs::read_dir(root) {
    Ok(entries) => entries,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(error) => return Err(get_read_error(root, &error)),
  };

  let mut folders = Vec::new();
  for entry in entries {
    let path = entry?.path();
    if path.join(MANIFEST_FILE).is_file() {
      folders.push(read(&path)?);
    }
  }
  folders.sort_by(|left, right| left.name.cmp(&right.name));
  Ok(folders)
}

fn read(path: &Path) -> Result<Folder> {
  let manifest_path = path.join(MANIFEST_FILE);
  let manifest_text = read_file(&manifest_path)?;
  let manifest: Manifest = serde_json::from_str(&manifest_text).map_err(|error| {
    Error::usage(
      "invalid_template_file",
      format!("{} is not valid: {error}", manifest_path.display()),
    )
  })?;
  let html_path = path.join(HTML_FILE);
  if !html_path.is_file() {
    return Err(Error::usage(
      "missing_template_html",
      format!("{} is missing. Add the HTML of the email there.", html_path.display()),
    ));
  }
  let html = read_file(&html_path)?;
  let text_path = path.join(TEXT_FILE);
  let text = text_path.is_file().then(|| read_file(&text_path)).transpose()?;

  Ok(Folder {
    name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    path: path.to_owned(),
    draft: Draft {
      name: manifest.name.clone(),
      subject: manifest.subject.clone(),
      from: manifest.from.clone(),
      reply_to: manifest.reply_to.clone(),
      preheader: manifest.preheader.clone(),
      html,
      text,
    },
    manifest,
  })
}

pub fn write(path: &Path, server: &Server) -> Result<()> {
  std::fs::create_dir_all(path)?;
  write_manifest(path, server, &server.draft)?;
  std::fs::write(path.join(HTML_FILE), &server.draft.html)?;
  let text_path = path.join(TEXT_FILE);
  match &server.draft.text {
    Some(text) => std::fs::write(text_path, text)?,
    None if text_path.is_file() => std::fs::remove_file(text_path)?,
    None => {}
  }
  Ok(())
}

pub fn write_manifest(path: &Path, server: &Server, draft: &Draft) -> Result<()> {
  let manifest = Manifest {
    id: Some(server.id.clone()),
    name: draft.name.clone(),
    subject: draft.subject.clone(),
    from: draft.from.clone(),
    reply_to: draft.reply_to.clone(),
    preheader: draft.preheader.clone(),
    etag: Some(server.etag.clone()),
    updated_at: Some(server.updated_at.clone()),
    checksum: Some(draft.get_checksum()),
  };
  let mut text = serde_json::to_string_pretty(&manifest)?;
  text.push('\n');
  std::fs::write(path.join(MANIFEST_FILE), text)?;
  Ok(())
}

pub fn get_free_name(name: &str, id: &str, taken: &[String]) -> String {
  let slug = slugify(name);
  let base = if slug.is_empty() { id.to_owned() } else { slug };
  (1..)
    .map(|count| if count == 1 { base.clone() } else { format!("{base}-{count}") })
    .find(|candidate| !taken.contains(candidate))
    .unwrap_or(base)
}

fn slugify(name: &str) -> String {
  let mut slug = String::with_capacity(name.len());
  for character in name.to_lowercase().chars() {
    if character.is_ascii_alphanumeric() {
      slug.push(character);
    } else if !slug.is_empty() && !slug.ends_with('-') {
      slug.push('-');
    }
  }
  slug.trim_end_matches('-').to_owned()
}

fn read_file(path: &Path) -> Result<String> {
  std::fs::read_to_string(path).map_err(|error| get_read_error(path, &error))
}

fn get_read_error(path: &Path, error: &std::io::Error) -> Error {
  Error::usage("unreadable_file", format!("Could not read {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use super::{Draft, Server, get_free_name, read_all, write};

  #[test]
  fn names_a_folder_after_the_template() {
    assert_eq!(get_free_name("Welcome Email!", "tpl_1", &[]), "welcome-email");
    assert_eq!(get_free_name("👋", "tpl_1", &[]), "tpl_1");
    let taken = ["welcome-email".to_owned(), "welcome-email-2".to_owned()];
    assert_eq!(get_free_name("Welcome email", "tpl_1", &taken), "welcome-email-3");
  }

  #[test]
  fn keeps_custom_text_only() {
    let template = json!({
      "id": "tpl_1", "name": "Welcome", "subject": "Hi", "from": "a@acme.com",
      "reply_to": null, "preheader": "", "editor": "html", "html": "<p>Hi</p>",
      "text": "Hi", "text_mode": "generated", "updated_at": "2026-12-10T10:00:00.000Z",
      "etag": "\"v1\""
    });
    let server = Server::from_value(&template);

    assert!(server.is_html);
    assert_eq!(server.draft.text, None);
    assert_eq!(server.etag, "\"v1\"");
    assert_eq!(server.updated_at, "2026-12-10T10:00:00.000Z");
  }

  #[test]
  fn reads_back_what_it_wrote_without_local_changes() {
    let root =
      std::env::temp_dir().join(format!("inboxjot-folder-{}", uuid::Uuid::new_v4()));
    let draft = Draft {
      name: "Welcome".to_owned(),
      html: "<p>Hi</p>".to_owned(),
      text: Some("Hi".to_owned()),
      ..Draft::default()
    };
    let server = Server {
      id: "tpl_1".to_owned(),
      etag: "\"v1\"".to_owned(),
      updated_at: "2026-12-10T10:00:00.000Z".to_owned(),
      is_html: true,
      draft: draft.clone(),
    };
    write(&root.join("welcome"), &server).unwrap();

    let folders = read_all(&root).unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].draft, draft);
    assert!(!folders[0].has_local_changes());

    std::fs::write(root.join("welcome/content.html"), "<p>Hello</p>").unwrap();
    let folders = read_all(&root).unwrap();
    assert!(folders[0].has_local_changes());
    assert_eq!(folders[0].draft.get_changed_fields(&draft), ["content.html"]);
    std::fs::remove_dir_all(root).unwrap();
  }
}
