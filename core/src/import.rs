//! Reads the `Learning/` folder that the `teach` skill kept in the vault.
//!
//! The folder is only read. Entry ids come from their content, so importing
//! twice, or on two devices, adds nothing.

use crate::learner::{parse_day, Entry, Event, Level, Source};
use std::{collections::HashSet, fs, io, path::Path};
use uuid::Uuid;

const NAMESPACE: Uuid = Uuid::from_u128(0x6269_6400_1ea8_4000_8000_1ea8_1ea8_1ea8);

/// What was found, and lines that could not be placed.
pub struct Import {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}

pub fn read(folder: &Path) -> io::Result<Import> {
    let mut import = Import { entries: Vec::new(), warnings: Vec::new() };
    let mut topics: Vec<_> = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    topics.sort_by_key(|t| t.file_name());
    for topic in topics {
        if topic.path().join("Map.md").is_file() {
            import.topic(&topic.path())?;
        }
    }
    if import.entries.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "No topics here: expected folders with a Map.md inside"));
    }
    import.entries.sort_by_key(|e| e.time);
    Ok(import)
}

struct Node {
    key: String,
    name: String,
    class: String,
    requires: Vec<String>,
    level: Option<Level>,
    sources: String,
    sheet: Option<String>,
}

impl Import {
    fn add(&mut self, time: u64, event: Event) {
        let content = format!("{time}{}", serde_json::to_string(&event).expect("events are plain data"));
        self.entries.push(Entry { id: Uuid::new_v5(&NAMESPACE, content.as_bytes()), time, session: None, event });
    }

    fn topic(&mut self, dir: &Path) -> io::Result<()> {
        let topic = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
        let map = fs::read_to_string(dir.join("Map.md"))?;
        let progress = read_optional(&dir.join("Progress.md"))?;
        let sessions = files(&dir.join("sessions"))?;

        let modified = fs::metadata(dir.join("Map.md"))?.modified()?;
        let modified = modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let last = progress
            .lines()
            .find(|l| l.starts_with("**Last session**"))
            .and_then(first_day)
            .or_else(|| sessions.last().and_then(|(name, _)| first_day(name)))
            .unwrap_or(modified);
        let first = sessions.first().and_then(|(name, _)| first_day(name)).unwrap_or(last).min(last);

        let title = progress.lines().chain(map.lines()).find_map(|l| l.strip_prefix("# ")).unwrap_or(&topic);
        let title = title.trim_end_matches(" progress").trim_end_matches(" map").trim_end_matches(": dependency map");
        let goal = progress.lines().find_map(|l| l.strip_prefix("**Goal**:")).unwrap_or("").trim();
        self.add(first, Event::Topic { topic: topic.clone(), name: title.into(), goal: plain(goal) });

        let nodes = self.nodes(&topic, &map);
        let id = |name: &str| format!("{topic}/{}", slug(name));
        for node in &nodes {
            let requires = node.requires.iter().filter_map(|key| nodes.iter().find(|n| n.key == *key)).map(|n| id(&n.name)).collect();
            self.add(
                first,
                Event::Concept {
                    concept: id(&node.name),
                    topic: topic.clone(),
                    name: node.name.clone(),
                    requires,
                    root: node.class == "root",
                    goal: node.class == "goal",
                    sources: node.sources.clone(),
                    sheet: node.sheet.clone(),
                },
            );
        }

        // What each session says it covered gives the dates; the map has the last word.
        let mut latest: Vec<Option<(u64, Level)>> = vec![None; nodes.len()];
        for (name, text) in &sessions {
            let Some(time) = first_day(name) else { continue };
            for line in bullets(text, "Covered") {
                let Some((covered, level, note)) = split_level(&line) else { continue };
                let Some(at) = best_match(covered, &nodes) else { continue };
                latest[at] = Some((time, level));
                self.add(time, Event::Assessed { concept: id(&nodes[at].name), level, by: Source::Import, note: note.into() });
            }
            for line in bullets(text, "Questions") {
                let (question, result) = line.split_once(" -> ").unwrap_or((&line, ""));
                self.add(time, Event::Question { topic: topic.clone(), question: plain(question), result: plain(result) });
            }
        }
        for (node, latest) in nodes.iter().zip(latest) {
            let Some(level) = node.level else { continue };
            if latest.map(|(_, l)| l) != Some(level) {
                self.add(last, Event::Assessed { concept: id(&node.name), level, by: Source::Import, note: String::new() });
            }
        }

        for line in bullets(&progress, "Misconceptions") {
            let (state, text) = line.split_once(": ").unwrap_or(("open", &line));
            if text.trim_start().starts_with("none") {
                continue;
            }
            let resolved = state.starts_with("resolved");
            let time = first_day(state).unwrap_or(last);
            let misconception = Uuid::new_v5(&NAMESPACE, format!("{topic}{text}").as_bytes());
            self.add(time, Event::Misconception { topic: topic.clone(), misconception, text: plain(text), resolved });
        }
        for line in bullets(&progress, "To review") {
            self.add(last, Event::Review { topic: topic.clone(), text: plain(&line) });
        }
        for (name, text) in files(&dir.join("theory"))? {
            self.add(first, Event::Sheet { topic: topic.clone(), sheet: name, text });
        }
        Ok(())
    }

    /// The map's graph, completed with its table.
    fn nodes(&mut self, topic: &str, map: &str) -> Vec<Node> {
        let mut nodes: Vec<Node> = Vec::new();
        let mut links: Vec<(String, String)> = Vec::new();
        let graph = map.split("```mermaid").nth(1).and_then(|rest| rest.split("```").next()).unwrap_or("");
        for line in graph.lines().map(str::trim) {
            if line.is_empty() || line.starts_with("graph") || line.starts_with("classDef") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("class ") {
                if let Some((keys, class)) = rest.trim_end_matches(';').rsplit_once(' ') {
                    for key in keys.split(',').map(str::trim) {
                        if let Some(node) = nodes.iter_mut().find(|n| n.key == key) {
                            node.class = class.into();
                        }
                    }
                }
                continue;
            }
            let mut previous: Option<String> = None;
            for part in line.split("-->") {
                let (key, label) = match part.trim().split_once('[') {
                    Some((key, label)) => (key.trim(), Some(label.trim_end_matches(']').trim_matches('"'))),
                    None => (part.trim(), None),
                };
                match nodes.iter_mut().find(|n| n.key == key) {
                    Some(node) => {
                        if let Some(label) = label {
                            node.name = label.into();
                        }
                    }
                    None => nodes.push(Node {
                        key: key.into(),
                        name: label.unwrap_or(key).into(),
                        class: String::new(),
                        requires: Vec::new(),
                        level: None,
                        sources: String::new(),
                        sheet: None,
                    }),
                }
                if let Some(from) = previous.replace(key.into()) {
                    links.push((from, key.into()));
                }
            }
        }
        for (from, to) in links {
            if let Some(node) = nodes.iter_mut().find(|n| n.key == to) {
                node.requires.push(from);
            }
        }
        for node in &mut nodes {
            node.level = level(&node.class);
        }

        for line in map.lines().filter(|l| l.starts_with('|')).skip(2) {
            let line = line.replace("\\|", "\u{1}");
            let cells: Vec<String> = line.trim_matches('|').split('|').map(|c| c.trim().replace('\u{1}', "|")).collect();
            let [name, status, place] = cells.as_slice() else { continue };
            let Some(at) = best_match(name, &nodes) else {
                self.warnings.push(format!("{topic}: \"{name}\" is in the table but not in the graph"));
                continue;
            };
            let node = &mut nodes[at];
            node.name = plain(without_code(name, &node.key).trim_end_matches("(root)"));
            node.level = level(status).or(node.level);
            (node.sources, node.sheet) = sources(place);
        }
        nodes
    }
}

fn level(word: &str) -> Option<Level> {
    match word {
        "known" => Some(Level::Known),
        "learning" => Some(Level::Learning),
        "overview" => Some(Level::Overview),
        "shaky" => Some(Level::Shaky),
        _ => None,
    }
}

/// `Elias delta: known, needed a hint` into its name, level and note.
fn split_level(line: &str) -> Option<(&str, Level, &str)> {
    ["known", "learning", "overview", "shaky"].iter().find_map(|word| {
        let at = line.rfind(&format!(": {word}"))?;
        let note = line[at + 2 + word.len()..].trim_start_matches([',', ';', ' ']);
        let note = note.strip_prefix('(').and_then(|n| n.strip_suffix(')')).unwrap_or(note);
        Some((&line[..at], level(word)?, note))
    })
}

/// The node a line talks about: by its code (`N5`), else by the words they share.
fn best_match(name: &str, nodes: &[Node]) -> Option<usize> {
    if let Some(at) = nodes.iter().position(|n| without_code(name, &n.key).len() < name.len()) {
        return Some(at);
    }
    let wanted = words(name);
    let score = |node: &Node| {
        let have = words(&node.name);
        let shared = wanted.intersection(&have).count() as f64;
        let smaller = wanted.len().min(have.len()).max(1) as f64;
        (shared / smaller, shared / wanted.union(&have).count().max(1) as f64)
    };
    (0..nodes.len())
        .map(|at| (score(&nodes[at]), at))
        .filter(|((contained, _), _)| *contained >= 0.6)
        .max_by(|(a, _), (b, _)| (a.0 + a.1).total_cmp(&(b.0 + b.1)))
        .map(|(_, at)| at)
}

fn without_code<'a>(name: &'a str, key: &str) -> &'a str {
    match name.strip_prefix(key) {
        Some(rest) if rest.starts_with(": ") => &rest[2..],
        Some(rest) if rest.starts_with(" (") => rest[2..].trim_end_matches(')'),
        _ => name,
    }
}

fn words(text: &str) -> HashSet<String> {
    const SMALL: [&str; 9] = ["the", "and", "of", "a", "in", "on", "to", "for", "is"];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !SMALL.contains(w))
        .map(Into::into)
        .collect()
}

pub(crate) fn slug(text: &str) -> String {
    let mapped: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    mapped.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Splits a "Where" cell into readable sources and the theory sheet it names.
fn sources(cell: &str) -> (String, Option<String>) {
    let mut sheet = None;
    let mut out = String::new();
    let mut rest = cell;
    while let Some((before, after)) = rest.split_once("[[") {
        out.push_str(before);
        let Some((link, tail)) = after.split_once("]]") else { break };
        let target = link.split('|').next().unwrap_or(link);
        let file = target.rsplit('/').next().unwrap_or(target);
        if target.contains("/theory/") || file.starts_with(|c: char| c.is_ascii_digit()) {
            sheet = Some(file.to_string());
        } else {
            out.push_str(link.rsplit('|').next().unwrap_or(link));
        }
        rest = tail;
    }
    out.push_str(rest);
    let parts: Vec<&str> = out.split(',').map(str::trim).filter(|p| !p.is_empty() && *p != "-").collect();
    (parts.join(", "), sheet)
}

/// Replaces wikilinks with the text they show.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("[[") {
        let Some((link, tail)) = after.split_once("]]") else { break };
        out.push_str(before);
        out.push_str(link.rsplit(['|', '/']).next().unwrap_or(link));
        rest = tail;
    }
    out.push_str(rest);
    out.trim().into()
}

/// A theory sheet as ordinary Markdown: no wikilinks, callouts as titled quotes.
pub fn sheet_markdown(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let Some((kind, title)) = line.strip_prefix("> [!").and_then(|rest| rest.split_once(']')) else {
            return plain_line(line);
        };
        let title = title.trim_start_matches(['+', '-']).trim();
        let title = if title.is_empty() { kind } else { title };
        format!("> **{}**\n>", plain(title))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Like `plain`, but keeps the indentation that Markdown needs.
fn plain_line(line: &str) -> String {
    let body = line.trim_start();
    format!("{}{}", &line[..line.len() - body.len()], plain(body))
}

/// The list items under a `## heading`.
fn bullets(text: &str, heading: &str) -> Vec<String> {
    text.lines()
        .skip_while(|l| l.strip_prefix("## ").map(str::trim) != Some(heading))
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| l.strip_prefix("- "))
        .map(|l| l.trim().to_string())
        .collect()
}

fn first_day(text: &str) -> Option<u64> {
    text.char_indices().filter(|(_, c)| c.is_ascii_digit()).find_map(|(i, _)| parse_day(text.get(i..i + 10)?))
}

fn read_optional(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

/// A folder's Markdown files by name, without the extension.
fn files(dir: &Path) -> io::Result<Vec<(String, String)>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "md") {
            out.push((path.file_stem().unwrap_or_default().to_string_lossy().into(), fs::read_to_string(&path)?));
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learner::{state, summary, Events, Status, Topic};

    const MAP: &str = r#"# Trees: dependency map

```mermaid
graph TD
    R1["Means"]
    R1 --> N1["Splits"]
    N1 --> N2["Leaf values"]
    N2 --> Goal["Whole tree"]
  class R1 root
  class N1 known
  class N2 shaky
  class Goal goal
  classDef root stroke:#64748b
```

| Node | Status | Where |
|---|---|---|
| N1: Splits that minimize $|x|$ | known | [[Learning/trees/theory/01-splits\|01-splits]], `a.pdf`, p. 3 |
| N2: Leaf values $\gamma$ | shaky | [[RegressionTrees]], `a.pdf`, pp. 4–5 |
"#;

    fn vault() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("trees");
        fs::create_dir_all(t.join("sessions")).unwrap();
        fs::create_dir_all(t.join("theory")).unwrap();
        // Pipes inside table cells are escaped in real files.
        fs::write(t.join("Map.md"), MAP.replace("$|x|$", "$\\|x\\|$")).unwrap();
        fs::write(t.join("Progress.md"), "# Trees progress\n\n**Goal**: finish [[Trees]]\n**Last session**: [[Learning/trees/sessions/2026-12-20]]\n\n## Misconceptions\n- open: thinks leaves are medians\n- resolved (2026-12-18): old one\n- open: none\n\n## To review\n- signs\n").unwrap();
        fs::write(t.join("sessions/2026-12-18.md"), "## Covered\n- N1 (Splits: how): shaky (sign slip)\n- Something else: known\n\n## Questions\n- Why split? -> correct: lower error\n").unwrap();
        fs::write(t.join("sessions/2026-12-20.md"), "## Covered\n- Splits: known\n").unwrap();
        fs::write(t.join("theory/01-splits.md"), "# Splits").unwrap();
        fs::write(dir.path().join("Dashboard.md"), "x").unwrap();
        dir
    }
    fn on(entries: &[Entry], day: &str) -> Topic {
        state(entries, parse_day(day).unwrap()).remove(0)
    }

    #[test]
    fn a_topic_with_its_history() {
        let dir = vault();
        let import = read(dir.path()).unwrap();
        assert!(import.warnings.is_empty(), "{:?}", import.warnings);
        let t = on(&import.entries, "2026-12-20");
        assert_eq!((t.name.as_str(), t.goal.as_str()), ("Trees", "finish Trees"));
        let names: Vec<_> = t.concepts.iter().map(|c| (c.name.as_str(), c.status)).collect();
        assert_eq!(names, [("Means", Status::Assumed), ("Splits that minimize $|x|$", Status::Solid), (r"Leaf values $\gamma$", Status::Shaky), ("Whole tree", Status::New)]);
        assert_eq!(t.concepts[2].requires, [t.concepts[1].id.clone()]);
        assert_eq!((t.concepts[1].sources.as_str(), t.concepts[1].sheet.as_deref()), ("`a.pdf`, p. 3", Some("01-splits")));
        assert_eq!(t.concepts[2].sources, "RegressionTrees, `a.pdf`, pp. 4–5");
        assert_eq!(t.misconceptions.iter().map(|m| m.resolved).collect::<Vec<_>>(), [true, false]);
        assert_eq!((t.review.len(), t.questions.len(), t.sheets.len()), (1, 1, 1));
        assert_eq!(on(&import.entries, "2026-12-18").concepts[1].status, Status::Shaky);
        assert!(summary(&[t]).contains("shaky: Leaf values"));
    }

    #[test]
    fn importing_twice_adds_nothing() {
        let (vault, data) = (vault(), tempfile::tempdir().unwrap());
        let events = Events::new(data.path(), "a".into());
        let import = || read(vault.path()).unwrap().entries;
        assert_eq!(events.append(&import(), 0).unwrap(), import().len());
        assert_eq!(Events::new(data.path(), "b".into()).append(&import(), 0).unwrap(), 0);
    }

    #[test]
    fn sheets_become_ordinary_markdown() {
        let text = "See [[a/b|the note]]\n  - [[X]]\n> [!example]\n> $x$\n> [!def] Title";
        assert_eq!(sheet_markdown(text), "See the note\n  - X\n> **example**\n>\n> $x$\n> **Title**\n>");
    }

    #[test]
    fn a_wrong_folder_is_refused() {
        assert!(read(tempfile::tempdir().unwrap().path()).is_err());
    }

    /// `LEARNING_DIR=... cargo test -p bid-core real_folder -- --ignored --nocapture`
    #[test]
    #[ignore = "reads a real folder"]
    fn the_real_folder() {
        let import = read(Path::new(&std::env::var("LEARNING_DIR").unwrap())).unwrap();
        println!("{} entries, warnings: {:#?}", import.entries.len(), import.warnings);
        for day in ["2026-12-29", "2027-06-29"] {
            let topics = state(&import.entries, parse_day(day).unwrap());
            println!("=== {day}\n{}", summary(&topics));
            for t in topics.iter().filter(|_| day == "2026-12-29") {
                println!("{}: {} concepts, {} questions, {} sheets, {} review", t.name, t.concepts.len(), t.questions.len(), t.sheets.len(), t.review.len());
                for c in &t.concepts {
                    println!("  {:?} {:.2} {} <- {} | {} | {:?} | {:?}", c.status, c.chance.unwrap_or(0.0), c.name, c.requires.len(), c.sources, c.sheet, c.history.iter().map(|h| crate::learner::day(h.time)).collect::<Vec<_>>());
                }
            }
        }
    }
}
