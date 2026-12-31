//! Folders of the student's that are only read, and never left.
//!
//! Several can be used as one. Paths in them then start with the folder's name, while with one they
//! don't. Sessions keep these paths, so both forms are understood however many folders there are.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const MADE_BY_TOOLS: [&str; 6] = ["node_modules", "target", "__pycache__", "venv", "build", "dist"];
/// Enough for any folder of study material, and a stop for one that was chosen by mistake.
const MOST: usize = 20_000;

pub struct Folder {
    /// Never empty. The names are all different.
    roots: Vec<(String, PathBuf)>,
}

/// A name for each folder: its own, with a number if another one has it.
fn names(folders: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for folder in folders {
        let own = folder.file_name().map(|n| n.to_string_lossy().trim_start_matches('.').to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "files".into());
        let free = std::iter::once(own.clone()).chain((2..).map(|i| format!("{own}-{i}"))).find(|n| !names.contains(n)).expect("endless");
        names.push(free);
    }
    names
}

impl Folder {
    /// Fails when the folder isn't there.
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::open_all(&[root.to_path_buf()])
    }

    /// Leaves out the folders that aren't there, and fails when none is.
    pub fn open_all(folders: &[PathBuf]) -> io::Result<Self> {
        let mut roots = Vec::new();
        let mut wrong = io::Error::new(io::ErrorKind::NotFound, "no folder");
        for (name, folder) in names(folders).into_iter().zip(folders) {
            match folder.canonicalize() {
                Ok(root) if root.is_dir() => roots.push((name, root)),
                Ok(_) => wrong = io::Error::new(io::ErrorKind::NotADirectory, "not a folder"),
                Err(e) => wrong = e,
            }
        }
        if roots.is_empty() { Err(wrong) } else { Ok(Self { roots }) }
    }

    /// The full path of something inside, whatever is asked for.
    pub fn inside(&self, path: &str) -> Result<PathBuf, String> {
        let path = path.trim().trim_start_matches("./").trim_matches('/');
        let within = |root: &PathBuf, rest: &str| {
            let full = root.join(rest).canonicalize().map_err(|_| format!("there is no \"{path}\" in this folder"))?;
            if full.starts_with(root) { Ok(full) } else { Err("only what is inside this folder can be read".to_string()) }
        };
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        let named = || self.roots.iter().find(|(name, _)| name == first).and_then(|(_, root)| within(root, rest).ok());
        if self.roots.len() > 1 {
            if let Some(full) = named() {
                return Ok(full);
            }
        }
        let mut wrong = None;
        for (_, root) in &self.roots {
            match within(root, path) {
                Ok(full) => return Ok(full),
                Err(e) => wrong = wrong.or(Some(e)),
            }
        }
        named().ok_or_else(|| wrong.unwrap_or_default())
    }

    /// Where to look for what is asked: in every folder, if nothing is.
    fn places(&self, path: &str) -> Result<Vec<PathBuf>, String> {
        if path.trim().trim_start_matches("./").trim_matches('/').is_empty() {
            return Ok(self.roots.iter().map(|(_, root)| root.clone()).collect());
        }
        Ok(vec![self.inside(path)?])
    }

    /// Relative to the folder, with `/`, and after its name if there are several.
    pub fn relative(&self, path: &Path) -> String {
        // The innermost, if one is in another, so that a file has one path only.
        let root = self.roots.iter().filter(|(_, root)| path.starts_with(root)).max_by_key(|(_, root)| root.components().count());
        let parts = root.and_then(|(_, root)| path.strip_prefix(root).ok()).unwrap_or(path).components();
        let name = root.filter(|_| self.roots.len() > 1).map(|(name, _)| name.as_str().into());
        name.into_iter().chain(parts.map(|c| c.as_os_str().to_string_lossy())).collect::<Vec<_>>().join("/")
    }

    /// Every file under a place in it, by path. Hidden ones, links and what tools put there are left out.
    pub fn all(&self, place: &str) -> Result<Vec<String>, String> {
        let mut folders = self.places(place)?;
        if let [file] = &folders[..] {
            if file.is_file() {
                return Ok(vec![self.relative(file)]);
            }
        }
        let mut out = Vec::new();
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
        out.dedup(); // when one folder is in another
        Ok(out)
    }

    /// What is right in a folder, the folders first and with a `/`.
    pub fn entries(&self, place: &str) -> Result<Vec<String>, String> {
        if let several @ [_, _, ..] = &self.places(place)?[..] {
            return Ok(several.iter().map(|root| self.relative(root) + "/").collect());
        }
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
        let mut folders = self.places(place)?;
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
        out.dedup(); // when one folder is in another
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_folders_are_used_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        for (file, text) in [("a/slides/ml/01.pdf", "a"), ("b/slides/01.pdf", "b"), ("b/slides/02.pdf", "b"), ("private.pdf", "x")] {
            fs::create_dir_all(at(file).parent().unwrap()).unwrap();
            fs::write(at(file), text).unwrap();
        }
        let (a, b) = (at("a/slides"), at("b/slides"));
        let read = |f: &Folder, path: &str| f.inside(path).map(|p| fs::read_to_string(p).unwrap());

        let both = Folder::open_all(&[a.clone(), at("gone"), b.clone()]).unwrap();
        assert_eq!(both.files("", "pdf").unwrap(), ["slides-2/01.pdf", "slides-2/02.pdf", "slides/ml/01.pdf"]);
        assert_eq!(both.all("").unwrap(), both.files("", "pdf").unwrap());
        assert_eq!(both.entries("").unwrap(), ["slides/", "slides-2/"]);
        assert_eq!(both.entries("slides-2").unwrap(), ["slides-2/01.pdf", "slides-2/02.pdf"]);
        for path in both.files("", "pdf").unwrap() {
            assert_eq!(both.relative(&both.inside(&path).unwrap()), path);
        }
        assert_eq!(read(&both, "slides-2/01.pdf").unwrap(), "b");
        // What was kept when there was one folder, and what was kept when there were two.
        assert_eq!(read(&both, "ml/01.pdf").unwrap(), "a");
        let one = Folder::open(&a).unwrap();
        assert_eq!(one.files("", "pdf").unwrap(), ["ml/01.pdf"]);
        assert_eq!(read(&one, "slides/ml/01.pdf").unwrap(), "a");
        for path in ["../private.pdf", "slides/../../../private.pdf", "slides-2/../../private.pdf"] {
            assert!(both.inside(path).is_err(), "{path}");
        }

        // One in another: each file once.
        let nested = Folder::open_all(&[a.clone(), a.join("ml")]).unwrap();
        assert_eq!(nested.files("", "pdf").unwrap(), ["ml/01.pdf"]);
        assert!(Folder::open_all(&[at("gone")]).is_err() && Folder::open_all(&[]).is_err());
    }
}
