//! A folder of the student's that is only read, and never left.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub struct Folder {
    root: PathBuf,
}

impl Folder {
    /// Fails when the folder isn't there.
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
        }
        Ok(Self { root })
    }

    /// The full path of something inside, whatever is asked for.
    pub fn inside(&self, path: &str) -> Result<PathBuf, String> {
        let path = path.trim().trim_start_matches("./").trim_matches('/');
        let full = self.root.join(path).canonicalize().map_err(|_| format!("there is no \"{path}\" in this folder"))?;
        if !full.starts_with(&self.root) {
            return Err("only what is inside this folder can be read".into());
        }
        Ok(full)
    }

    /// Relative to the folder, with `/`.
    pub fn relative(&self, path: &Path) -> String {
        let parts = path.strip_prefix(&self.root).unwrap_or(path).components();
        parts.map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
    }

    /// Every file with this extension under a place in it, by path. Hidden ones and links are left out.
    pub fn files(&self, place: &str, extension: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut folders = vec![self.inside(place)?];
        while let Some(folder) = folders.pop() {
            // One unreadable folder shouldn't hide the others.
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else { continue };
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
                    out.push(self.relative(&path));
                }
            }
        }
        out.sort();
        Ok(out)
    }
}
