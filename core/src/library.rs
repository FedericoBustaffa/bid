//! The folders the student lets the app's helper search: course files, notes, and others added
//! in Settings. They are only read, and nothing outside them is.

use crate::{
    folder::Folder,
    material::{contains, plain, shorten, snippet, stem, Material, PageRef},
    provider::{read_arguments, tool, ToolResult},
};
use base64::{prelude::BASE64_STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
};

/// Files whose text is read as it is.
const TEXT: [&str; 44] = [
    "md", "txt", "tex", "bib", "rst", "org", "typ", "csv", "tsv", "json", "yaml", "yml", "toml", "xml", "html", "css", "py", "ipynb", "r", "jl", "m", "rs", "c", "h", "cc",
    "cpp", "hpp", "cu", "java", "kt", "scala", "js", "ts", "tsx", "jsx", "go", "rb", "php", "sh", "sql", "hs", "ml", "lua", "tikz",
];
const PICTURES: [(&str, &str); 4] = [("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("webp", "image/webp")];
/// Larger files are data rather than something to read.
const LONGEST: u64 = 1_000_000;
const LARGEST_PICTURE: u64 = 5_000_000;
const LINES_AT_ONCE: usize = 300;
const LETTERS_AT_ONCE: usize = 24_000;
const FOUND: usize = 12;
const LISTED: usize = 200;

struct Shelf {
    /// The first part of the paths the helper sees.
    name: String,
    folder: Folder,
    pdfs: Material,
}

#[derive(Default)]
pub struct Library {
    shelves: Vec<Shelf>,
    /// The course folder's name here, if it is one of them.
    course: Option<String>,
}

/// What the helper opened.
#[derive(Debug, Default, PartialEq)]
pub struct Opened {
    /// Pages of course files, which the student can open too.
    pub pages: Vec<PageRef>,
    pub files: Vec<String>,
}

/// Pictures for the model that can see.
pub struct Look {
    pub pictures: Vec<String>,
    pub question: String,
}

/// What a tool call comes to.
pub enum Answer {
    Text(String),
    Look(Look),
}

#[derive(Deserialize)]
struct Search {
    query: String,
    #[serde(default)]
    place: String,
}

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct Read {
    path: String,
    #[serde(default)]
    part: String,
}

#[derive(Deserialize)]
struct See {
    path: String,
    #[serde(default)]
    pages: String,
    question: String,
}

fn extension(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Hidden files and folders often hold settings and secrets.
fn hidden(path: &str) -> bool {
    path.split('/').any(|part| part.starts_with('.'))
}

impl Library {
    /// Folders that are missing are left out: Settings shows what is wrong with them.
    pub fn open(course: Vec<PathBuf>, vault: Vec<PathBuf>, others: Vec<PathBuf>, cache: &Path) -> Self {
        let mut library = Self::default();
        let all = [("course", course), ("notes", vault)].into_iter().chain(others.into_iter().map(|f| ("", vec![f])));
        for (name, paths) in all.filter(|(_, paths)| !paths.is_empty()) {
            let own = paths[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "files".into());
            let wanted = if name.is_empty() { own } else { name.to_string() };
            let taken = |n: &str| library.shelves.iter().any(|s| s.name == n);
            let free = std::iter::once(wanted.clone()).chain((2..).map(|i| format!("{wanted}-{i}"))).find(|n| !taken(n)).expect("endless");
            let opened: io::Result<Shelf> = (|| Ok(Shelf { name: free, folder: Folder::open_all(&paths)?, pdfs: Material::open_all(&paths, cache.to_path_buf())? }))();
            if let Ok(shelf) = opened {
                if name == "course" {
                    library.course = Some(shelf.name.clone());
                }
                library.shelves.push(shelf);
            }
        }
        library
    }

    pub fn is_empty(&self) -> bool {
        self.shelves.is_empty()
    }

    /// The folders by name, for the helper.
    pub fn names(&self) -> String {
        self.shelves.iter().map(|s| format!("{}/", s.name)).collect::<Vec<_>>().join(", ")
    }

    /// `sight` is whether some model can look at pictures.
    pub fn tools(&self, sight: bool) -> Vec<Value> {
        let text = |about: &str| json!({ "type": "string", "description": about });
        let mut all = vec![
            tool("search_files", "Search the student's folders for the PDF pages and the lines of text files that best match some words. File names count too.",
                json!({ "query": text("A few distinctive words"), "place": text("A folder or a file to search in; empty for everywhere") }), &["query"]),
            tool("list_files", "List what is in a folder, or the page titles of a PDF. [look] marks pages with figures, little text or many formulas, whose text may miss something.",
                json!({ "path": text("A folder or a PDF; empty for the folders there are") }), &["path"]),
            tool("read_file", "Read the text of a file, or of a part of it.",
                json!({ "path": text("The file's path"), "part": text("Pages of a PDF, at most 10, like 3-5, 8; or lines of a text file, like 1-200") }), &["path", "part"]),
        ];
        if sight {
            all.push(tool("look_at", "Have pages of a PDF, at most 4, or an image file looked at, and get an answer in words. For figures, plots, scans, and formulas whose text is garbled.",
                json!({ "path": text("The file's path"), "pages": text("Pages of a PDF, like 3-4; empty for an image"), "question": text("What to find out, precisely") }), &["path", "pages", "question"]));
        }
        all
    }

    /// What the student reads while a tool runs.
    pub fn step(tool: &str, arguments: &str) -> String {
        let given: Value = serde_json::from_str(arguments).unwrap_or_default();
        let word = |name: &str| shorten(given[name].as_str().unwrap_or_default().trim(), 60);
        let file = || shorten(given["path"].as_str().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or_default(), 60);
        match tool {
            "search_files" => format!("Searching for “{}”", word("query")),
            "list_files" if file().is_empty() => "Looking through the folders".into(),
            "list_files" => format!("Looking through {}", file()),
            "read_file" if extension(&file()) == "pdf" => format!("Reading {}, p. {}", file(), word("part")),
            "read_file" => format!("Reading {}", file()),
            "look_at" => format!("Looking at {}", file()),
            _ => "Working".into(),
        }
    }

    pub fn run(&self, tool: &str, arguments: &str, opened: &mut Opened) -> Answer {
        let result = match tool {
            "search_files" => read_arguments(arguments).and_then(|a: Search| self.search(&a.query, &a.place)).map(Answer::Text),
            "list_files" => read_arguments(arguments).and_then(|a: List| self.list(&a.path)).map(Answer::Text),
            "read_file" => read_arguments(arguments).and_then(|a: Read| self.read(&a.path, &a.part, opened)).map(Answer::Text),
            "look_at" => read_arguments(arguments).and_then(|a: See| self.look(a, opened)).map(Answer::Look),
            _ => Err(format!("there is no tool called {tool}")),
        };
        result.unwrap_or_else(|e| Answer::Text(format!("Not done: {e}")))
    }

    /// The folder a path is in, and the rest of the path.
    fn shelf<'p>(&self, path: &'p str) -> Result<(&Shelf, &'p str), String> {
        let path = path.trim().trim_start_matches("./").trim_matches('/');
        if hidden(path) {
            return Err("hidden files can't be read".into());
        }
        let (name, rest) = path.split_once('/').unwrap_or((path, ""));
        let shelf = self.shelves.iter().find(|s| s.name == name);
        shelf.map(|s| (s, rest)).ok_or_else(|| format!("paths start with one of these folders: {}", self.names()))
    }

    fn list(&self, path: &str) -> Result<String, String> {
        if path.trim().trim_matches('/').is_empty() {
            return Ok(self.names());
        }
        let (shelf, rest) = self.shelf(path)?;
        if extension(rest) == "pdf" {
            return Ok(format!("In {}/: {}", shelf.name, shelf.pdfs.list(rest)?));
        }
        let mut all = shelf.folder.entries(rest)?;
        let more = all.len().saturating_sub(LISTED);
        all.truncate(LISTED);
        if all.is_empty() {
            return Err("this folder is empty".into());
        }
        let mut out = all.iter().map(|e| format!("{}/{e}", shelf.name)).collect::<Vec<_>>().join("\n");
        if more > 0 {
            let _ = write!(out, "\n(and {more} more)");
        }
        Ok(out)
    }

    fn search(&self, query: &str, place: &str) -> Result<String, String> {
        let mut words: Vec<String> = plain(query).split_whitespace().filter(|w| w.len() > 1).map(stem).collect();
        words.sort();
        words.dedup();
        if words.is_empty() {
            return Err("there is nothing to look for".into());
        }
        let everywhere = place.trim().trim_matches('/').is_empty();
        let places: Vec<(&Shelf, &str)> = if everywhere { self.shelves.iter().map(|s| (s, "")).collect() } else { vec![self.shelf(place)?] };
        let mut out = String::new();
        let mut lines: Vec<(usize, String)> = Vec::new();
        for (shelf, rest) in places {
            // Finding nothing in one folder isn't a problem.
            for line in shelf.pdfs.find(query, &[rest.to_string()]).unwrap_or_default().lines() {
                let _ = writeln!(out, "{}/{line}", shelf.name);
            }
            for file in shelf.folder.all(rest)?.into_iter().filter(|f| TEXT.contains(&extension(f).as_str())) {
                let name = plain(&file);
                let text = shelf.text(&file).unwrap_or_default();
                let body = plain(&text);
                let has = words.iter().filter(|w| contains(&body, w) || contains(&name, w)).count();
                if has > 0 {
                    let named = words.iter().filter(|w| contains(&name, w)).count();
                    let line = snippet(&text, &words);
                    let at = text.lines().position(|l| l.trim() == line).map(|n| format!(", line {}", n + 1)).unwrap_or_default();
                    lines.push((has * 2 + named, format!("{}/{file}{at}: {line}", shelf.name)));
                }
            }
        }
        lines.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (_, line) in lines.iter().take(FOUND) {
            let _ = writeln!(out, "{line}");
        }
        if out.is_empty() { Err("nothing mentions this".into()) } else { Ok(out) }
    }

    fn read(&self, path: &str, part: &str, opened: &mut Opened) -> Result<String, String> {
        let (shelf, rest) = self.shelf(path)?;
        if extension(rest) == "pdf" {
            let (text, pages) = shelf.pdfs.read(rest, part)?;
            self.note(shelf, rest, pages, opened);
            return Ok(text);
        }
        let text = shelf.text(rest)?;
        self.note(shelf, rest, Vec::new(), opened);
        let all: Vec<&str> = text.lines().collect();
        let number = |s: &str| s.trim().parse::<usize>().ok();
        let (from, to) = match part.trim().split_once('-') {
            Some((a, b)) => (number(a).unwrap_or(1), number(b).unwrap_or(usize::MAX)),
            None => (number(part).unwrap_or(1), usize::MAX),
        };
        let from = from.max(1);
        let to = to.min(all.len()).min(from.saturating_add(LINES_AT_ONCE - 1));
        if from > to {
            return Err(format!("it has {} lines", all.len()));
        }
        let mut out = format!("--- {path}, lines {from}-{to} of {} ---\n{}", all.len(), all[from - 1..to].join("\n"));
        if out.chars().count() > LETTERS_AT_ONCE {
            out = out.chars().take(LETTERS_AT_ONCE).collect::<String>() + "\n(cut here: ask for fewer lines)";
        }
        Ok(out)
    }

    fn look(&self, See { path, pages, question }: See, opened: &mut Opened) -> Result<Look, String> {
        let (shelf, rest) = self.shelf(&path)?;
        let kind = extension(rest);
        if kind == "pdf" {
            let (pictures, pages) = shelf.pdfs.look(rest, &pages)?;
            self.note(shelf, rest, pages, opened);
            return Ok(Look { pictures, question });
        }
        let (_, mime) = PICTURES.iter().find(|(e, _)| *e == kind).ok_or("only PDFs and PNG, JPEG or WebP images can be looked at")?;
        let full = shelf.folder.inside(rest)?;
        if fs::metadata(&full).map_err(|e| e.to_string())?.len() > LARGEST_PICTURE {
            return Err("this image is too large".into());
        }
        let data = fs::read(full).map_err(|e| e.to_string())?;
        self.note(shelf, rest, Vec::new(), opened);
        Ok(Look { pictures: vec![format!("data:{mime};base64,{}", BASE64_STANDARD.encode(data))], question })
    }

    fn note(&self, shelf: &Shelf, rest: &str, pages: Vec<PageRef>, opened: &mut Opened) {
        if !pages.is_empty() && self.course.as_ref() == Some(&shelf.name) {
            for page in pages.into_iter().filter(|p| !opened.pages.contains(p)).collect::<Vec<_>>() {
                opened.pages.push(page);
            }
            return;
        }
        let file = format!("{}/{rest}", shelf.name);
        if !opened.files.contains(&file) {
            opened.files.push(file);
        }
    }
}

impl Shelf {
    fn text(&self, file: &str) -> Result<String, String> {
        if !TEXT.contains(&extension(file).as_str()) {
            return Err(format!("\"{file}\" isn't a PDF or a text file"));
        }
        let full = self.folder.inside(file)?;
        if fs::metadata(&full).map_err(|e| e.to_string())?.len() > LONGEST {
            return Err(format!("\"{file}\" is too large"));
        }
        Ok(String::from_utf8_lossy(&fs::read(full).map_err(|e| e.to_string())?).into_owned())
    }
}

/// How many files in a folder the helper can read.
pub fn readable(folder: &Path) -> io::Result<usize> {
    let all = Folder::open(folder)?.all("").map_err(io::Error::other)?;
    Ok(all.iter().map(|f| extension(f)).filter(|e| e == "pdf" || TEXT.contains(&e.as_str()) || PICTURES.iter().any(|(p, _)| p == e)).count())
}

impl From<Answer> for ToolResult {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Text(text) => text.into(),
            Answer::Look(look) => ToolResult { text: look.question, images: look.pictures },
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::material::tests::pdf;

    pub(crate) fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        for folder in ["course/ir", "vault/Notes/.secret", "vault/.obsidian", "code/node_modules", "x/code"] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        fs::write(at("course/ir/08-codes.pdf"), pdf(&[&["Elias codes", "Gamma writes the length in unary"], &["Golomb", "Another code"]])).unwrap();
        fs::write(at("vault/Notes/EliasGamma.md"), "# Gamma\n\nThe unary part gives the length.\n").unwrap();
        fs::write(at("vault/Notes/.secret/k.md"), "unary password").unwrap();
        fs::write(at("vault/.env"), "unary KEY=1").unwrap();
        fs::write(at("vault/pic.png"), [1, 2, 3]).unwrap();
        fs::write(at("code/unary.py"), "def unary(n):\n    return '1' * n\n").unwrap();
        fs::write(at("code/node_modules/x.js"), "unary").unwrap();
        fs::write(at("private.txt"), "unary private").unwrap();
        let others = vec![at("code"), at("x/code"), at("gone")];
        let library = Library::open(vec![at("course")], vec![at("vault")], others, &at("cache"));
        (dir, library)
    }

    fn say(library: &Library, tool: &str, arguments: Value, opened: &mut Opened) -> String {
        ToolResult::from(library.run(tool, &arguments.to_string(), opened)).text
    }

    #[test]
    fn everything_allowed_is_searched_and_nothing_else() {
        let (_dir, l) = library();
        let mut o = Opened::default();
        assert_eq!(l.names(), "course/, notes/, code/, code-2/");
        let found = say(&l, "search_files", json!({ "query": "unary" }), &mut o);
        for wanted in ["course/ir/08-codes.pdf, p. 1", "notes/Notes/EliasGamma.md, line 3: The unary part", "code/unary.py, line 1"] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
        for other in ["password", "KEY", "private", "node_modules"] {
            assert!(!found.contains(other), "{other}: {found}");
        }
        assert!(!say(&l, "search_files", json!({ "query": "unary", "place": "notes" }), &mut o).contains("08-codes"));
        assert!(say(&l, "search_files", json!({ "query": "zebra" }), &mut o).starts_with("Not done"));
        for path in ["notes/.env", "notes/Notes/.secret/k.md", "notes/../private.txt", "/etc/passwd", "../private.txt", "private.txt"] {
            let said = say(&l, "read_file", json!({ "path": path, "part": "" }), &mut o);
            assert!(said.starts_with("Not done"), "{path}: {said}");
        }
        assert_eq!(o, Opened::default());
    }

    #[test]
    fn files_are_listed_and_read() {
        let (_dir, l) = library();
        let mut o = Opened::default();
        assert_eq!(say(&l, "list_files", json!({ "path": "notes" }), &mut o), "notes/Notes/\nnotes/pic.png");
        assert!(say(&l, "list_files", json!({ "path": "course/ir/08-codes.pdf" }), &mut o).contains("2. Golomb [look]"));
        assert!(say(&l, "read_file", json!({ "path": "course/ir/08-codes.pdf", "part": "1" }), &mut o).contains("length in unary"));
        let lines = say(&l, "read_file", json!({ "path": "code/unary.py", "part": "2-90" }), &mut o);
        assert!(lines.contains("lines 2-2 of 2") && lines.contains("return") && !lines.contains("def"), "{lines}");
        assert!(say(&l, "read_file", json!({ "path": "code/unary.py", "part": "7-9" }), &mut o).contains("2 lines"));
        assert_eq!(o, Opened { pages: vec![PageRef { file: "ir/08-codes.pdf".into(), page: 1 }], files: vec!["code/unary.py".into()] });
        let Answer::Look(look) = l.run("look_at", r#"{"path":"notes/pic.png","pages":"","question":"q"}"#, &mut o) else { panic!() };
        assert_eq!(look.pictures, ["data:image/png;base64,AQID"]);
        assert!(say(&l, "look_at", json!({ "path": "code/unary.py", "pages": "", "question": "q" }), &mut o).starts_with("Not done"));
        assert_eq!((l.tools(true).len(), l.tools(false).len()), (4, 3));
    }

    #[test]
    fn steps_are_said_plainly() {
        assert_eq!(Library::step("search_files", r#"{"query":"elias fano"}"#), "Searching for “elias fano”");
        assert_eq!(Library::step("read_file", r#"{"path":"course/ir/08.pdf","part":"3-5"}"#), "Reading 08.pdf, p. 3-5");
        assert_eq!(Library::step("list_files", "{}"), "Looking through the folders");
    }
}
