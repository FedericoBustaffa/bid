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

/// What a new chat starts with: the last model picked.
#[derive(Clone, Serialize, Deserialize)]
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

impl Settings {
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

/// Where this device keeps the course files: a path, so it is never synced.
#[derive(Default, Serialize, Deserialize)]
struct Course {
    folder: PathBuf,
}

/// The folder chosen in the app, else `COURSE_DIR`.
pub fn course_folder(local: &Path) -> io::Result<Option<PathBuf>> {
    let chosen = read_json::<Course>(&local.join("course.json"))?.map(|c| c.folder);
    Ok(chosen.or_else(|| std::env::var_os("COURSE_DIR").map(PathBuf::from)).filter(|f| !f.as_os_str().is_empty()))
}

/// An empty path means no folder, even with `COURSE_DIR` set.
pub fn set_course_folder(local: &Path, folder: PathBuf) -> io::Result<()> {
    write_json(&local.join("course.json"), &Course { folder })
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write(path, &serde_json::to_vec_pretty(value)?)
}

/// Replaces a file in one step, so a crash can't leave half of it.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("config files have a folder"))?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes)?;
    fs::rename(temp, path)
}
