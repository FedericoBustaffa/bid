//! Sessions on disk, in the format that will be synced between devices.
//!
//! `sessions/<session>/<device>.jsonl` holds one record per line and only grows.
//! Each device writes only its own file. Every message names the one it follows,
//! so files from several devices merge by themselves into a tree.

use crate::{
    coding::{Attempt, Exercise, Workshop},
    exam::Exam,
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
    /// In US dollars, as reported by OpenRouter.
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
    /// What this reply shows in the panel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visuals: Vec<Visual>,
    /// What this reply added to the learner memory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<Recorded>,
    /// The concept the lesson is on, if the tutor said which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept: Option<String>,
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
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Self { id: Uuid::now_v7(), parent, time, role, text, provider: None, model: None, effort: None, usage: None, incomplete: None, lesson: None, note: None, files: Vec::new(), exam: None, exercise: None, attempt: None, pictures: Vec::new(), visuals: Vec::new(), records: Vec::new(), concept: None, pages: Vec::new() }
    }

    /// Early replies didn't record the provider, but OpenRouter's ids have a slash.
    pub fn written_with(&self) -> Option<(Provider, &str)> {
        let model = self.model.as_deref()?;
        let guess = if model.contains('/') { Provider::OpenRouter } else { Provider::Google };
        Some((self.provider.unwrap_or(guess), model))
    }
}

/// The coding side of a session, from its messages.
pub fn workshop(messages: &[Message]) -> Workshop {
    let last = |test: fn(&Message) -> bool| messages.iter().rev().find(|m| test(m));
    Workshop::new(last(|m| m.exercise.is_some()).and_then(|m| m.exercise.clone()), last(|m| m.attempt.is_some()).and_then(|m| m.attempt.clone()))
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

#[derive(Debug, Serialize)]
pub struct Summary {
    pub id: Uuid,
    pub title: String,
    pub updated: u64,
    pub kind: Kind,
}

pub struct Store {
    root: PathBuf,
    device: String,
}

impl Store {
    pub fn new(data: &Path, device: String) -> Self {
        Self { root: data.join("sessions"), device }
    }

    pub fn append(&self, session: Uuid, message: &Message) -> io::Result<()> {
        let file = self.root.join(session.to_string()).join(format!("{}.jsonl", self.device));
        log::append(&file, [&Record::Message(message.clone())])
    }

    /// The conversation that ends at the most recent message.
    pub fn load(&self, session: Uuid) -> io::Result<Vec<Message>> {
        Ok(latest_branch(self.read_all(&self.root.join(session.to_string()))?))
    }

    pub fn list(&self) -> io::Result<Vec<Summary>> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(id) = entry.file_name().to_str().and_then(|n| Uuid::parse_str(n).ok()) else { continue };
            let messages = latest_branch(self.read_all(&entry.path())?);
            let (Some(first), Some(last)) = (messages.first(), messages.last()) else { continue };
            let (kind, name) = match &first.note {
                Some(note) => (Kind::Review, crate::notes::name(note).to_string()),
                None if first.exam.is_some() => (Kind::Exam, title(&first.text)),
                None if first.lesson.is_some() => (Kind::Lesson, title(&first.text)),
                None => (Kind::Chat, title(&first.text)),
            };
            out.push(Summary { id, title: name, updated: last.time, kind });
        }
        out.sort_by_key(|s| std::cmp::Reverse(s.updated));
        Ok(out)
    }

    fn read_all(&self, dir: &Path) -> io::Result<Vec<Message>> {
        Ok(log::read_folder(dir)?
            .into_iter()
            .filter_map(|record| match record {
                Record::Message(message) => Some(message),
                Record::Unknown => None,
            })
            .collect())
    }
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
    fn texts(store: &Store, session: Uuid) -> Vec<String> {
        store.load(session).unwrap().into_iter().map(|m| m.text).collect()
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
        assert_eq!(a.read_all(&dir.path().join("sessions").join(id.to_string())).unwrap().len(), 3);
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
        fs::write(path, "{\"type\":\"rename\",\"title\":\"x\"}\n").unwrap();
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
    fn no_sessions_yet() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Store::new(dir.path(), "a".into()).list().unwrap().is_empty());
    }
}
