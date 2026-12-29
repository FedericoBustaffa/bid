//! The student's notes: Markdown files in their vault. Nothing here can change them.

use crate::folder::Folder;
use serde::Serialize;
use std::{fs, io, path::Path};

/// Longer notes are refused rather than cut without saying.
const LONGEST: u64 = 200_000;

pub struct Vault {
    folder: Folder,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Note {
    /// Relative to the vault.
    pub path: String,
    pub name: String,
}

impl Vault {
    pub fn open(root: &Path) -> io::Result<Self> {
        Ok(Self { folder: Folder::open(root)? })
    }

    /// Every note, the last edited first. Only names and dates are looked at.
    pub fn list(&self) -> Result<Vec<Note>, String> {
        let mut all: Vec<_> = self
            .folder
            .files("", "md")?
            .into_iter()
            .map(|path| {
                let edited = self.folder.inside(&path).ok().and_then(|p| fs::metadata(p).ok()?.modified().ok());
                (edited, Note { name: name(&path).into(), path })
            })
            .collect();
        all.sort_by(|(a, _), (b, _)| b.cmp(a));
        Ok(all.into_iter().map(|(_, note)| note).collect())
    }

    /// The note as it is now.
    pub fn read(&self, path: &str) -> Result<String, String> {
        if !path.to_lowercase().ends_with(".md") {
            return Err(format!("\"{path}\" is not a note"));
        }
        let full = self.folder.inside(path).map_err(|e| format!("The note can't be opened: {e}. If you moved or renamed it, start a new review."))?;
        if fs::metadata(&full).map_err(|e| e.to_string())?.len() > LONGEST {
            return Err(format!("\"{path}\" is too long to review at once"));
        }
        fs::read_to_string(full).map_err(|e| format!("\"{path}\" can't be read: {e}"))
    }
}

/// `Notes/BinarySearch.md` as `BinarySearch`.
pub fn name(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".md").unwrap_or(file)
}

/// The note for the tutor's instructions.
pub fn context(path: &str, text: &str) -> String {
    let text = if text.trim().is_empty() { "(The note is empty.)" } else { text };
    format!("The note under review, `{path}`, as it is now, between the two marks:\n\n<<<<<<<< NOTE\n{text}\n>>>>>>>> NOTE")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn notes_are_listed_and_read_inside_the_vault_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Notes")).unwrap();
        fs::create_dir_all(root.join(".obsidian")).unwrap();
        fs::write(root.join("Notes/Old.md"), "old").unwrap();
        fs::write(root.join("Notes/New.md"), "new").unwrap();
        fs::write(root.join("Notes/figure.svg"), "x").unwrap();
        fs::write(root.join(".obsidian/x.md"), "x").unwrap();
        fs::write(dir.path().join("private.md"), "x").unwrap();
        let old = fs::File::options().write(true).open(root.join("Notes/Old.md")).unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();

        let vault = Vault::open(&root).unwrap();
        let names: Vec<_> = vault.list().unwrap().into_iter().map(|n| n.name).collect();
        assert_eq!(names, ["New", "Old"]);
        assert_eq!(vault.read("Notes/New.md").unwrap(), "new");
        fs::write(root.join("Notes/New.md"), "newer").unwrap();
        assert_eq!(vault.read("Notes/New.md").unwrap(), "newer");
        for wrong in ["../private.md", "Notes/figure.svg", "Notes/Gone.md"] {
            assert!(vault.read(wrong).is_err(), "{wrong}");
        }
    }
}
