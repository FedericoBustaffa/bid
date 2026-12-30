//! A folder of the student's that is only read, and never left.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const MADE_BY_TOOLS: [&str; 6] = ["node_modules", "target", "__pycache__", "venv", "build", "dist"];
/// Enough for any folder of study material, and a stop for one that was chosen by mistake.
const MOST: usize = 20_000;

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

    /// Every file under a place in it, by path. Hidden ones, links and what tools put there are left out.
    pub fn all(&self, place: &str) -> Result<Vec<String>, String> {
        let start = self.inside(place)?;
        if start.is_file() {
            return Ok(vec![self.relative(&start)]);
        }
        let mut out = Vec::new();
        let mut folders = vec![start];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || (kind.is_dir() && MADE_BY_TOOLS.contains(&name.as_str())) {
                    continue;
                }
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    out.push(self.relative(&entry.path()));
                }
            }
            if out.len() > MOST {
                break;
            }
        }
        out.sort();
        Ok(out)
    }

    /// What is right in a folder, the folders first and with a `/`.
    pub fn entries(&self, place: &str) -> Result<Vec<String>, String> {
        let mut all: Vec<(bool, String)> = Vec::new();
        for entry in fs::read_dir(self.inside(place)?).map_err(|_| format!("\"{place}\" is not a folder"))?.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if entry.file_name().to_string_lossy().starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = self.relative(&entry.path());
            all.push((kind.is_file(), if kind.is_dir() { path + "/" } else { path }));
        }
        all.sort();
        Ok(all.into_iter().map(|(_, path)| path).collect())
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
