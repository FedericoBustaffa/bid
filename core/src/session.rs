//! Sessions on disk, in the format that will be synced between devices.
//!
//! `sessions/<session>/<device>.jsonl` holds one record per line and only grows.
//! Each device writes only its own file. Every message names the one it follows,
//! so files from several devices merge by themselves into a tree.

use crate::{
    coding::{Attempt, Exercise, Workshop},
    config::Roles,
    exam::Exam,
    helper::Job,
    lesson::Plan,
    log,
    material::PageRef,
    provider::Provider,
    visual::Visual,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    /// How full the model's context was after its last request. The counts above add up
    /// every request of a reply that used tools, so they can't tell.
    #[serde(default)]
    pub context: u64,
    /// How large that context may be, where each reply says so.
    #[serde(default)]
    pub limit: u64,
    /// In US dollars, from the provider or worked out from its prices.
    #[serde(default)]
    pub cost: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub parent: Option<Uuid>,
    /// Milliseconds since 1970.
    pub time: u64,
    pub role: Role,
    pub text: String,
    /// Who wrote the reply. The last one decides what the chat goes on with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How hard the model was asked to think. None is the model's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Why the reply is incomplete, if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
    /// Set in lessons: the topic's id, empty until there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson: Option<String>,
    /// Set in note reviews: the note's path in the vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Course files the student linked to the session, as of this message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Set in exams: how it stands after this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exam: Option<Exam>,
    /// The coding exercise this reply gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exercise: Option<Exercise>,
    /// How the code in this message did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<Attempt>,
    /// The handwriting this message was read from, as data addresses. Never saved.
    #[serde(skip)]
    pub pictures: Vec<String>,
    /// What the app tells the model along with this message. Never saved. It comes after the
    /// chat rather than before it, so that the provider can reuse all that came earlier.
    #[serde(skip)]
    pub context: String,
    /// The models next to the tutor's, as chosen in this chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Roles>,
    /// What the helper did for this reply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<Job>,
    /// What this reply shows in the panel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visuals: Vec<Visual>,
    /// What this reply added to the learner memory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Recorded>,
    /// The concept the lesson is on, if the tutor said which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept: Option<String>,
    /// The plan this reply proposes. It is saved in the learner memory only once agreed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// Pages of the course files that this reply read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageRef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub label: String,
    pub entries: Vec<Uuid>,
}

impl Message {
    pub fn new(parent: Option<Uuid>, role: Role, text: String) -> Self {
        Self { id: Uuid::now_v7(), parent, time: now(), role, text, provider: None, model: None, effort: None, usage: None, incomplete: None, lesson: None, note: None, files: Vec::new(), exam: None, exercise: None, attempt: None, pictures: Vec::new(), context: String::new(), roles: None, jobs: Vec::new(), visuals: Vec::new(), records: Vec::new(), concept: None, plan: None, pages: Vec::new() }
    }

    /// `context` as the model reads it.
    pub(crate) fn aside(&self) -> Option<String> {
        (!self.context.is_empty()).then(|| format!("<context>\nThis part of your instructions comes from the app, which keeps it up to date. The student neither wrote it nor sees it.\n\n{}\n</context>", self.context))
    }

    /// The text with what goes along with it, for the services that take it whole.
    pub(crate) fn whole(&self) -> String {
        self.aside().map_or_else(|| self.text.clone(), |aside| format!("{}\n\n{aside}", self.text))
    }

    /// Exams go on from each answer, and sent code has its result, so those stay as they are.
    pub fn editable(&self) -> bool {
        self.role == Role::User && self.exam.is_none() && self.attempt.is_none()
    }

    /// Early replies didn't record the provider, but OpenRouter's ids have a slash.
    pub fn written_with(&self) -> Option<(Provider, &str)> {
        let model = self.model.as_deref()?;
        let guess = if model.contains('/') { Provider::OpenRouter } else { Provider::Google };
        Some((self.provider.unwrap_or(guess), model))
    }
}

/// Goes back to before the message being edited. Returns what is left behind, that message first.
pub fn rewind(messages: &mut Vec<Message>, edited: Uuid) -> Result<Vec<Message>, String> {
    let at = messages.iter().position(|m| m.id == edited).ok_or("This message is no longer in the chat.")?;
    if !messages[at].editable() {
        return Err("This message can't be edited.".into());
    }
    Ok(messages.split_off(at))
}

/// The coding side of a session, from its messages.
pub fn workshop(messages: &[Message]) -> Workshop {
    let last = |test: fn(&Message) -> bool| messages.iter().rev().find(|m| test(m));
    Workshop::new(last(|m| m.exercise.is_some()).and_then(|m| m.exercise.clone()), last(|m| m.attempt.is_some()).and_then(|m| m.attempt.clone()))
}

/// The reply where a concept was started: the first one on it, if the tutor said so, or else the
/// first that recorded something about it, which `about` tells from the record's id.
pub fn started(messages: &[Message], concept: &str, about: impl Fn(&Uuid) -> bool) -> Option<Uuid> {
    let on = messages.iter().find(|m| m.concept.as_deref() == Some(concept));
    on.or_else(|| messages.iter().find(|m| m.records.iter().flat_map(|r| &r.entries).any(&about))).map(|m| m.id)
}

/// The exercise the student can work on now, if any.
pub fn open_exercise(messages: &[Message]) -> Option<Exercise> {
    let workshop = workshop(messages);
    let done = workshop.solved();
    let exam = messages.last().and_then(|m| m.exam.as_ref());
    workshop.exercise.filter(|e| !done && exam.map_or(true, |exam| exam.waits_for(e.id)))
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Record {
    Message(Message),
    Renamed { title: String, time: u64 },
    /// The chat is gone on every device. It takes the place of what was in the file.
    Deleted,
    /// Written by a newer version of the app.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Chat,
    Lesson,
    Review,
    Exam,
}

/// A chat that has all the words searched for.
#[derive(Debug, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub chat: Summary,
    /// Where they are, unless they are in the title.
    pub message: Option<Uuid>,
    pub around: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub id: Uuid,
    pub title: String,
    pub updated: u64,
    pub kind: Kind,
}

/// The files of a chat, with their size and time: the same while nothing was written.
type Files = Vec<(PathBuf, u64, Option<SystemTime>)>;

pub struct Store {
    root: PathBuf,
    device: String,
    /// The chats as last listed, so that only those that changed are read again.
    listed: Mutex<HashMap<Uuid, (Files, Option<Summary>)>>,
}

impl Store {
    pub fn new(data: &Path, device: String) -> Self {
        Self { root: data.join("sessions"), device, listed: Mutex::default() }
    }

    pub fn append(&self, session: Uuid, message: &Message) -> io::Result<()> {
        self.add(session, Record::Message(message.clone()))
    }

    pub fn rename(&self, session: Uuid, title: &str) -> io::Result<()> {
        self.add(session, Record::Renamed { title: self::title(title), time: now() })
    }

    /// Removes what this device wrote and leaves a mark. The other devices do the same when
    /// they see it: each writes only its own file, so this never conflicts when syncing.
    pub fn delete(&self, session: Uuid) -> io::Result<()> {
        let mut mark = serde_json::to_vec(&Record::Deleted)?;
        mark.push(b'\n');
        crate::config::write(&self.file(session), &mark)
    }

    /// Clears this device's part of the chats deleted on others.
    pub fn clear_deleted(&self) -> io::Result<()> {
        for id in self.ids()? {
            let file = self.file(id);
            // The mark alone is shorter than any message.
            if fs::metadata(&file).is_ok_and(|m| m.len() > 64) && self.read(id)?.deleted {
                self.delete(id)?;
            }
        }
        Ok(())
    }

    fn file(&self, session: Uuid) -> PathBuf {
        self.root.join(session.to_string()).join(format!("{}.jsonl", self.device))
    }

    fn add(&self, session: Uuid, record: Record) -> io::Result<()> {
        if self.root.join(session.to_string()).exists() && self.read(session)?.deleted {
            return Err(gone());
        }
        log::append(&self.file(session), [&record])
    }

    /// The conversation that ends at the most recent message.
    pub fn load(&self, session: Uuid) -> io::Result<Vec<Message>> {
        let found = self.read(session)?;
        if found.deleted { Err(gone()) } else { Ok(latest_branch(found.messages)) }
    }

    fn ids(&self) -> io::Result<Vec<Uuid>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in entries {
            ids.extend(entry?.file_name().to_str().and_then(|n| Uuid::parse_str(n).ok()));
        }
        Ok(ids)
    }

    pub fn list(&self) -> io::Result<Vec<Summary>> {
        let mut listed = self.listed.lock().unwrap();
        let mut now = HashMap::new();
        for id in self.ids()? {
            // Looked at before reading: what is written meanwhile is read the next time.
            let files = self.files(id)?;
            let chat = match listed.remove(&id) {
                Some((before, chat)) if before == files => chat,
                _ => self.open(id)?.map(|(chat, _)| chat),
            };
            now.insert(id, (files, chat));
        }
        *listed = now;
        let mut out: Vec<Summary> = listed.values().filter_map(|(_, chat)| chat.clone()).collect();
        out.sort_by_key(|s| std::cmp::Reverse((s.updated, s.id)));
        Ok(out)
    }

    fn files(&self, session: Uuid) -> io::Result<Files> {
        let mut files = Files::new();
        for entry in fs::read_dir(self.root.join(session.to_string()))? {
            let entry = entry?;
            let about = entry.metadata()?;
            files.push((entry.path(), about.len(), about.modified().ok()));
        }
        files.sort();
        Ok(files)
    }

    /// A session and its messages, or nothing if it is deleted or empty.
    pub fn open(&self, id: Uuid) -> io::Result<Option<(Summary, Vec<Message>)>> {
        let found = self.read(id)?;
        if found.deleted {
            return Ok(None);
        }
        let messages = latest_branch(found.messages);
        let (Some(first), Some(last)) = (messages.first(), messages.last()) else { return Ok(None) };
        let (kind, name) = match &first.note {
            Some(note) => (Kind::Review, crate::notes::name(note).to_string()),
            None if first.exam.is_some() => (Kind::Exam, title(&first.text)),
            None if first.lesson.is_some() => (Kind::Lesson, title(&first.text)),
            None => (Kind::Chat, title(&first.text)),
        };
        let chat = Summary { id, title: found.title.unwrap_or(name), updated: last.time, kind };
        Ok(Some((chat, messages)))
    }

    /// Chats with all the words in the title or in one message, the most recent first.
    pub fn search(&self, query: &str) -> io::Result<Vec<Hit>> {
        let words: Vec<Vec<char>> = query.split_whitespace().map(|w| w.chars().map(lower).collect()).collect();
        let mut out = Vec::new();
        if words.is_empty() {
            return Ok(out);
        }
        for id in self.ids()? {
            let Some((chat, messages)) = self.open(id)? else { continue };
            if find(&chat.title, &words).is_some() {
                out.push(Hit { chat, message: None, around: String::new() });
            } else if let Some((message, around)) = messages.iter().rev().find_map(|m| Some((m.id, find(&m.text, &words)?))) {
                out.push(Hit { chat, message: Some(message), around });
            }
        }
        out.sort_by_key(|hit| std::cmp::Reverse(hit.chat.updated));
        Ok(out)
    }

    fn read(&self, session: Uuid) -> io::Result<Found> {
        let mut found = Found::default();
        let mut named = 0;
        for record in log::read_folder(&self.root.join(session.to_string()))? {
            match record {
                Record::Message(message) => found.messages.push(message),
                Record::Renamed { title, time } if time >= named => (found.title, named) = (Some(title), time),
                Record::Deleted => found.deleted = true,
                Record::Renamed { .. } | Record::Unknown => {}
            }
        }
        Ok(found)
    }
}

/// All that the devices wrote about a session.
#[derive(Default)]
struct Found {
    messages: Vec<Message>,
    title: Option<String>,
    deleted: bool,
}

fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "This chat was deleted.")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn latest_branch(messages: Vec<Message>) -> Vec<Message> {
    let parents: HashSet<Uuid> = messages.iter().filter_map(|m| m.parent).collect();
    let mut next = messages.iter().filter(|m| !parents.contains(&m.id)).max_by_key(|m| (m.time, m.id)).map(|m| m.id);
    let mut by_id: HashMap<Uuid, Message> = messages.into_iter().map(|m| (m.id, m)).collect();
    let mut branch = Vec::new();
    while let Some(message) = next.and_then(|id| by_id.remove(&id)) {
        next = message.parent;
        branch.push(message);
    }
    branch.reverse();
    branch
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The text around the first of the words, if all of them are there.
fn find(text: &str, words: &[Vec<char>]) -> Option<String> {
    let low: Vec<char> = text.chars().map(lower).collect();
    let mut first = usize::MAX;
    for word in words {
        first = first.min(low.windows(word.len()).position(|part| part == word)?);
    }
    let (from, to) = (first.saturating_sub(30), low.len().min(first + 90));
    let part: String = text.chars().skip(from).take(to - from).collect();
    let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{}{part}{}", if from > 0 { "…" } else { "" }, if to < low.len() { "…" } else { "" }))
}

fn title(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Untitled");
    if line.chars().count() <= 60 {
        return line.into();
    }
    line.chars().take(59).collect::<String>().trim_end().to_string() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::OpenOptions, io::Write};

    fn say(store: &Store, session: Uuid, parent: Option<&Message>, role: Role, text: &str, time: u64) -> Message {
        let mut message = Message::new(parent.map(|p| p.id), role, text.into());
        message.time = time;
        store.append(session, &message).unwrap();
        message
    }
    #[test]
    fn the_list_follows_what_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (here, there) = (Store::new(dir.path(), "a".into()), Store::new(dir.path(), "b".into()));
        let (one, two) = (Uuid::now_v7(), Uuid::now_v7());
        let titles = || here.list().unwrap().into_iter().map(|c| c.title).collect::<Vec<_>>();
        let first = say(&here, one, None, Role::User, "one", 1);
        say(&here, two, None, Role::User, "two", 2);
        assert_eq!(titles(), ["two", "one"]);
        assert_eq!(titles(), ["two", "one"]);
        // From another device too, as when syncing.
        say(&there, one, Some(&first), Role::Assistant, "reply", 3);
        assert_eq!(titles(), ["one", "two"]);
        there.rename(two, "other").unwrap();
        assert_eq!(titles(), ["one", "other"]);
        here.delete(one).unwrap();
        assert_eq!(titles(), ["other"]);
        fs::remove_dir_all(dir.path().join("sessions").join(two.to_string())).unwrap();
        assert!(titles().is_empty());
    }

    fn texts(store: &Store, session: Uuid) -> Vec<String> {
        store.load(session).unwrap().into_iter().map(|m| m.text).collect()
    }

    #[test]
    fn a_concept_starts_where_the_tutor_says_or_where_it_was_first_recorded() {
        let entry = Uuid::now_v7();
        let mut all: Vec<Message> = (0..4).map(|_| Message::new(None, Role::Assistant, "x".into())).collect();
        all[0].records = vec![Recorded { label: "answer".into(), entries: vec![entry] }];
        all[2].concept = Some("a".into());
        all[3].concept = Some("a".into());
        assert_eq!(started(&all, "a", |e| *e == entry), Some(all[2].id));
        assert_eq!(started(&all, "b", |e| *e == entry), Some(all[0].id));
        assert_eq!(started(&all, "b", |_| false), None);
    }

    #[test]
    fn a_session_continues_on_another_device() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Store::new(dir.path(), "a".into()), Store::new(dir.path(), "b".into()));
        let id = Uuid::now_v7();
        let one = say(&a, id, None, Role::User, "one", 1);
        let two = say(&a, id, Some(&one), Role::Assistant, "two", 2);
        say(&b, id, Some(&two), Role::User, "three", 3);
        assert_eq!(texts(&a, id), ["one", "two", "three"]);
        assert_eq!(a.list().unwrap()[0].title, "one");
    }

    #[test]
    fn a_fork_loses_nothing_and_opens_the_latest_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Store::new(dir.path(), "a".into()), Store::new(dir.path(), "b".into()));
        let id = Uuid::now_v7();
        let one = say(&a, id, None, Role::User, "one", 1);
        say(&a, id, Some(&one), Role::User, "from a", 5);
        say(&b, id, Some(&one), Role::User, "from b", 4);
        assert_eq!(texts(&a, id), ["one", "from a"]);
        assert_eq!(a.read(id).unwrap().messages.len(), 3);
    }

    #[test]
    fn a_cut_record_does_not_damage_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path(), "a".into());
        let id = Uuid::now_v7();
        let one = say(&store, id, None, Role::User, "one", 1);
        let path = dir.path().join("sessions").join(id.to_string()).join("a.jsonl");
        OpenOptions::new().append(true).open(path).unwrap().write_all(b"{\"type\":\"mess").unwrap();
        say(&store, id, Some(&one), Role::Assistant, "two", 2);
        assert_eq!(texts(&store, id), ["one", "two"]);
    }

    #[test]
    fn records_from_newer_versions_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path(), "a".into());
        let id = Uuid::now_v7();
        say(&store, id, None, Role::User, "one", 1);
        let path = dir.path().join("sessions").join(id.to_string()).join("b.jsonl");
        fs::write(path, "{\"type\":\"later\",\"title\":\"x\"}\n").unwrap();
        assert_eq!(texts(&store, id), ["one"]);
    }

    #[test]
    fn a_reply_knows_its_provider() {
        let old = r#"{"id":"01a2c1df-0000-7000-8000-000000000001","parent":null,"time":1,"role":"assistant","text":"x","model":"MODEL"}"#;
        let read = |model: &str| serde_json::from_str::<Message>(&old.replace("MODEL", model)).unwrap();
        assert_eq!(read("a/b").written_with(), Some((Provider::OpenRouter, "a/b")));
        assert_eq!(read("gemini").written_with(), Some((Provider::Google, "gemini")));
        let mut new = read("a/b");
        new.provider = Some(Provider::Google);
        assert_eq!(new.written_with(), Some((Provider::Google, "a/b")));
        assert!(serde_json::to_string(&new).unwrap().contains(r#""provider":"google""#));
    }

    #[test]
    fn searching_titles_and_messages() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path(), "a".into());
        let (old, new, gone) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let one = say(&store, old, None, Role::User, "Entropy È", 1);
        let two = say(&store, old, Some(&one), Role::Assistant, &format!("{}\nHuffman  codes are\noptimal. {}", "x ".repeat(50), "y ".repeat(90)), 2);
        say(&store, new, None, Role::User, "About HUFFMAN codes", 3);
        say(&store, gone, None, Role::User, "Huffman codes", 4);
        store.delete(gone).unwrap();
        let hits = store.search(" codes huffman ").unwrap();
        assert_eq!(hits.iter().map(|h| (h.chat.id, h.message)).collect::<Vec<_>>(), [(new, None), (old, Some(two.id))]);
        assert!(hits[1].around.starts_with('…') && hits[1].around.contains("Huffman codes are optimal.") && hits[1].around.ends_with('…'), "{}", hits[1].around);
        assert_eq!(store.search("è").unwrap().len(), 1);
        assert!(store.search("entropy huffman").unwrap().is_empty(), "the words must be together");
        assert!(store.search("  ").unwrap().is_empty());
    }

    #[test]
    fn an_edited_message_starts_a_new_branch() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path(), "a".into());
        let id = Uuid::now_v7();
        let one = say(&store, id, None, Role::User, "one", 1);
        let two = say(&store, id, Some(&one), Role::Assistant, "two", 2);
        let three = say(&store, id, Some(&two), Role::User, "thre", 3);
        say(&store, id, Some(&three), Role::Assistant, "what?", 4);
        let mut history = store.load(id).unwrap();
        assert!(rewind(&mut history, two.id).is_err(), "not the tutor's");
        assert_eq!(rewind(&mut history, three.id).unwrap().len(), 2);
        say(&store, id, history.last(), Role::User, "three", 5);
        assert_eq!(texts(&store, id), ["one", "two", "three"]);
        assert!(rewind(&mut store.load(id).unwrap(), three.id).is_err(), "it was replaced");
        let mut first = store.load(id).unwrap();
        rewind(&mut first, one.id).unwrap();
        assert!(first.is_empty());
        say(&store, id, None, Role::User, "ONE", 6);
        assert_eq!(texts(&store, id), ["ONE"]);

        let mut answer = Message::new(None, Role::User, "answer".into());
        answer.exam = Some(Exam::default());
        assert!(rewind(&mut vec![answer.clone()], answer.id).is_err(), "not in exams");
    }

    #[test]
    fn the_last_name_given_wins() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Store::new(dir.path(), "a".into()), Store::new(dir.path(), "b".into()));
        let id = Uuid::now_v7();
        say(&a, id, None, Role::User, "one", 1);
        b.rename(id, "From b").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        a.rename(id, " From a \n").unwrap();
        assert_eq!(b.list().unwrap()[0].title, "From a");
        assert_eq!(texts(&b, id), ["one"]);
    }

    #[test]
    fn a_deleted_chat_stays_deleted_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Store::new(dir.path(), "a".into()), Store::new(dir.path(), "b".into()));
        let (id, other) = (Uuid::now_v7(), Uuid::now_v7());
        let one = say(&a, id, None, Role::User, "SECRET from a", 1);
        say(&b, id, Some(&one), Role::User, "SECRET from b", 2);
        say(&a, other, None, Role::User, "kept", 3);
        a.delete(id).unwrap();
        for store in [&a, &b] {
            assert_eq!(store.list().unwrap().len(), 1);
            assert!(store.load(id).unwrap_err().to_string().contains("deleted"));
            assert!(store.append(id, &one).is_err(), "it can't come back");
        }
        let written = |device: &str| fs::read_to_string(dir.path().join(format!("sessions/{id}/{device}.jsonl"))).unwrap();
        assert!(!written("a").contains("SECRET") && written("b").contains("SECRET"), "each clears its own");
        b.clear_deleted().unwrap();
        assert!(!written("b").contains("SECRET"));
        assert_eq!(texts(&b, other), ["kept"]);
    }

    #[test]
    fn no_sessions_yet() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Store::new(dir.path(), "a".into()).list().unwrap().is_empty());
    }
}
