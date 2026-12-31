//! Settings shared between devices, and this device's own identity.

use crate::provider::Provider;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const DEFAULT_TUTOR: &str = include_str!("tutor.md");

/// How to run a lesson, added to the tutor's rules.
pub const TEACH: &str = include_str!("teach.md");

/// How to review a note, added to the tutor's rules.
pub const REVIEW: &str = include_str!("review.md");

/// How to run an exam, added to the tutor's rules.
pub const PRACTICE: &str = include_str!("practice.md");

/// How to behave in a chat that is none of these, added to the tutor's rules.
pub const CHAT: &str = include_str!("chat.md");

/// A model and how hard it thinks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider: Provider,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { provider: Provider::OpenRouter, model: "anthropic/claude-sonnet-5.6".into(), effort: None }
    }
}

/// The models that work next to the tutor's. None means the tutor's does it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Roles {
    /// Searches, reads, and makes visuals and exercises.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub helper: Option<Settings>,
    /// Looks at handwriting, figures and scans.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision: Option<Settings>,
}

/// What new chats start with.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Defaults {
    #[serde(flatten)]
    pub tutor: Settings,
    #[serde(flatten)]
    pub roles: Roles,
}

impl Defaults {
    pub fn load(data: &Path) -> io::Result<Self> {
        Ok(read_json(&data.join("config/settings.json"))?.unwrap_or_default())
    }

    pub fn save(&self, data: &Path) -> io::Result<()> {
        write_json(&data.join("config/settings.json"), self)
    }
}

/// The tutor's rules: a file you can edit, created with the defaults.
pub fn tutor_rules(data: &Path) -> io::Result<String> {
    let path = data.join("config/tutor.md");
    match fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            write(&path, DEFAULT_TUTOR.as_bytes())?;
            Ok(DEFAULT_TUTOR.into())
        }
        Err(e) => Err(e),
    }
}

/// This device's id, which names the files it writes. It is never synced.
pub fn device_id(local: &Path) -> io::Result<String> {
    #[derive(Serialize, Deserialize)]
    struct Device {
        id: uuid::Uuid,
    }
    let path = local.join("device.json");
    if let Some(device) = read_json::<Device>(&path)? {
        return Ok(device.id.to_string());
    }
    let device = Device { id: uuid::Uuid::new_v4() };
    write_json(&path, &device)?;
    Ok(device.id.to_string())
}

/// Folders of the student's. Where they are depends on the device, so they are never synced.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// Course files, in PDF.
    Course,
    /// The notes, in Markdown.
    Vault,
    /// More that the helper may read.
    Other,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Chosen {
    Folders(Vec<PathBuf>),
    /// Before there could be several. An empty path means none.
    One { folder: PathBuf },
}

impl Place {
    fn file(self, local: &Path) -> PathBuf {
        local.join(match self {
            Place::Course => "course.json",
            Place::Vault => "vault.json",
            Place::Other => "folders.json",
        })
    }

    /// The folders chosen in the app. For the course files, else `COURSE_DIR`.
    pub fn folders(self, local: &Path) -> io::Result<Vec<PathBuf>> {
        let mut all = match read_json(&self.file(local))? {
            Some(Chosen::Folders(all)) => all,
            Some(Chosen::One { folder }) => vec![folder],
            None => std::env::var_os("COURSE_DIR").filter(|_| self == Place::Course).map(PathBuf::from).into_iter().collect(),
        };
        all.retain(|f| !f.as_os_str().is_empty());
        Ok(all)
    }

    /// An empty list means no folder, even with `COURSE_DIR` set.
    pub fn save(self, local: &Path, folders: &[PathBuf]) -> io::Result<()> {
        write_json(&self.file(local), &folders)
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write(path, &serde_json::to_vec_pretty(value)?)
}

/// Replaces a file in one step, so a crash can't leave half of it.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("config files have a folder"))?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes)?;
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_kept_and_the_old_single_ones_understood() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        assert!(Place::Vault.folders(local).unwrap().is_empty());
        fs::write(local.join("vault.json"), r#"{ "folder": "/home/me/vault" }"#).unwrap();
        assert_eq!(Place::Vault.folders(local).unwrap(), [PathBuf::from("/home/me/vault")]);
        fs::write(local.join("course.json"), r#"{ "folder": "" }"#).unwrap();
        assert!(Place::Course.folders(local).unwrap().is_empty());
        fs::write(local.join("folders.json"), r#"["/a", "/b"]"#).unwrap();
        assert_eq!(Place::Other.folders(local).unwrap().len(), 2);
        let two = [PathBuf::from("/a"), PathBuf::from("/b")];
        Place::Vault.save(local, &two).unwrap();
        assert_eq!(Place::Vault.folders(local).unwrap(), two);
    }
}
