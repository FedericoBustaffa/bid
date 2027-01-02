//! What the window shows of chats, lessons and topics: their text as HTML, and nothing that an
//! exam must keep to itself. It needs no window, whatever draws it.

use crate::{
    coding::{self, Exercise},
    config::Roles,
    exam::{Exam, Progress},
    helper::{Job, Kind},
    learner::{self, Entry, Event, Events, Topic},
    lesson::{self, Lesson},
    material::PageRef,
    provider::Provider,
    render::{render, Mode},
    session::{self, Message, Recorded, Role, Store, Usage},
    visual::Visual,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    io,
};
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct Shown {
    pub id: Uuid,
    pub role: Role,
    pub html: String,
    /// As written, to copy or edit.
    pub source: String,
    pub editable: bool,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub usage: Option<Usage>,
    pub incomplete: Option<String>,
    pub lesson: Option<String>,
    pub note: Option<String>,
    pub files: Vec<String>,
    pub exam: Option<Progress>,
    /// The exercise to work on, only on the last message.
    pub exercise: Option<coding::Shown>,
    pub visuals: Vec<Visual>,
    pub records: Vec<ShownRecord>,
    pub plan: Option<ShownPlan>,
    pub pages: Vec<PageRef>,
    pub roles: Option<Roles>,
    pub jobs: Vec<ShownJob>,
}

/// What the helper did for a reply.
#[derive(Clone, Serialize)]
pub struct ShownJob {
    pub kind: Kind,
    pub title: String,
    /// What it reported, empty when it isn't for the student.
    pub html: String,
    pub failed: bool,
    pub provider: Provider,
    pub model: String,
    pub usage: Option<Usage>,
    pub sight: Option<Usage>,
    pub seconds: u64,
    pub pages: Vec<PageRef>,
    pub files: Vec<String>,
}

/// During an exam the student learns only that something is being prepared.
pub fn show_job(job: &Job, secret: bool) -> ShownJob {
    let open = !secret && (job.failed || job.kind == Kind::Research);
    ShownJob {
        kind: job.kind,
        title: if secret { PREPARING.into() } else { job.title.clone() },
        html: if open { render(&job.report, Mode::Complete) } else { String::new() },
        failed: job.failed,
        provider: job.by.provider,
        model: job.by.model.clone(),
        usage: job.usage.clone(),
        sight: job.sight.clone(),
        seconds: job.seconds,
        pages: if secret { Vec::new() } else { job.pages.clone() },
        files: if secret { Vec::new() } else { job.files.clone() },
    }
}

/// What stands for the title of the helper's work.
pub const PREPARING: &str = "The exam";

/// The graph of a lesson's topic, under the reply that proposes it or opens it.
#[derive(Clone, Serialize)]
pub struct ShownPlan {
    pub topic: Topic,
    pub current: Option<String>,
    pub proposed: bool,
}

/// Something the reply added to the learner memory.
#[derive(Clone, Serialize)]
pub struct ShownRecord {
    pub html: String,
    pub entries: Vec<Uuid>,
    pub undone: bool,
}

/// The messages of a chat, with their text as HTML.
pub fn show(events: &Events, messages: &[Message]) -> io::Result<Vec<Shown>> {
    let entries = match messages.iter().any(|m| !m.records.is_empty() || m.lesson.is_some()) {
        true => events.load()?,
        false => Vec::new(),
    };
    let undone = learner::retracted(&entries);
    let mut plans = plans(messages, &entries);
    let last = messages.last();
    let exercise = session::open_exercise(messages);
    // During an exam, what is recorded would say how it is going.
    let secret = last.and_then(|m| m.exam.as_ref()).is_some_and(|e| !e.finished);
    let record = |r: &Recorded| ShownRecord {
        html: inline(&r.label),
        entries: r.entries.clone(),
        undone: r.entries.iter().all(|e| undone.contains(e)),
    };
    Ok(messages
        .iter()
        .map(|m| Shown {
            id: m.id,
            role: m.role,
            source: m.text.clone(),
            editable: m.editable(),
            html: render(&m.text, if m.role == Role::User { Mode::Typed } else { Mode::Complete }),
            provider: m.written_with().map(|(provider, _)| provider),
            model: m.model.clone(),
            effort: m.effort.clone(),
            usage: m.usage.clone(),
            incomplete: m.incomplete.clone(),
            lesson: m.lesson.clone(),
            note: m.note.clone(),
            files: m.files.clone(),
            exam: m.exam.as_ref().map(Exam::progress),
            exercise: exercise.as_ref().filter(|_| last.is_some_and(|l| l.id == m.id)).map(Exercise::shown),
            visuals: m.visuals.clone(),
            records: if secret { Vec::new() } else { m.records.iter().map(record).collect() },
            plan: plans.remove(&m.id),
            pages: m.pages.clone(),
            roles: m.roles.clone(),
            jobs: m.jobs.iter().map(|j| show_job(j, secret)).collect(),
        })
        .collect())
}

/// The graphs to show in a lesson: every plan proposed, or else the topic when it is opened.
fn plans(messages: &[Message], entries: &[Entry]) -> HashMap<Uuid, ShownPlan> {
    let mut out = HashMap::new();
    for m in messages.iter().filter(|m| m.role == Role::Assistant) {
        let Some(id) = &m.lesson else { continue };
        let (topic, proposed) = match &m.plan {
            Some(plan) => (Lesson::new(m.id, id.clone(), None, entries.to_vec()).preview(plan).ok(), true),
            None if out.is_empty() && !id.is_empty() => (learner::state(entries, learner::now()).into_iter().find(|t| t.id == *id), false),
            None => continue,
        };
        let Some(mut topic) = topic else { continue };
        let current = lesson::current(&topic, m.concept.as_deref()).filter(|_| !proposed).map(|c| c.id.clone());
        topic.concepts.iter_mut().for_each(|c| c.history.clear());
        (topic.misconceptions, topic.questions, topic.review) = Default::default();
        present(&mut topic);
        out.insert(m.id, ShownPlan { topic, current, proposed });
    }
    out
}

/// Rendered without the paragraph around it.
fn inline(s: &str) -> String {
    render(s, Mode::Complete).trim().trim_start_matches("<p>").trim_end_matches("</p>").into()
}

#[derive(Serialize)]
pub struct LessonMap {
    pub topic: Topic,
    /// The id of the concept being taught.
    pub current: Option<String>,
    /// Where each concept was started, by its id.
    pub starts: HashMap<String, ConceptStart>,
}

/// A reply in a chat.
#[derive(Clone, Serialize)]
pub struct ConceptStart {
    pub session: Uuid,
    pub message: Uuid,
}

/// Where the concepts were started: in the chat that is open, if they were there, or else in the
/// first lesson that has something on them.
pub fn starts(store: &Store, topic: &Topic, entries: &[Entry], open: Option<Uuid>) -> HashMap<String, ConceptStart> {
    let gone = learner::retracted(entries);
    let mut about: HashMap<&str, HashSet<Uuid>> = HashMap::new();
    for entry in entries.iter().filter(|e| !gone.contains(&e.id)) {
        if let Event::Answered { concept, .. } | Event::Assessed { concept, .. } = &entry.event {
            about.entry(concept).or_default().insert(entry.id);
        }
    }
    let mut lessons: Vec<(u64, Uuid)> = topic.concepts.iter().flat_map(|c| &c.history).filter_map(|m| Some((m.time, m.session?))).collect();
    lessons.sort();
    let mut chats: Vec<(Uuid, Vec<Message>)> = Vec::new();
    for session in open.into_iter().chain(lessons.into_iter().map(|(_, session)| session)) {
        if chats.iter().any(|(known, _)| *known == session) {
            continue;
        }
        // One that was deleted has no messages. Exams test, they don't teach.
        let messages = store.load(session).unwrap_or_default();
        let exam = messages.last().is_some_and(|m| m.exam.is_some());
        chats.push((session, if exam { Vec::new() } else { messages }));
    }
    let find = |id: &str| chats.iter().find_map(|(session, messages)| {
        let message = session::started(messages, id, |entry| about.get(id).is_some_and(|all| all.contains(entry)))?;
        Some(ConceptStart { session: *session, message })
    });
    topic.concepts.iter().filter_map(|c| Some((c.id.clone(), find(&c.id)?))).collect()
}

/// The map of a lesson's topic, once it has one.
pub fn lesson_map(store: &Store, events: &Events, session: Uuid) -> io::Result<Option<LessonMap>> {
    let messages = store.load(session)?;
    let Some(last) = messages.last() else { return Ok(None) };
    let entries = events.load()?;
    let topics = learner::state(&entries, learner::now());
    let Some(mut topic) = topics.into_iter().find(|t| Some(&t.id) == last.lesson.as_ref()) else { return Ok(None) };
    let current = lesson::current(&topic, named(&messages).as_deref()).map(|c| c.id.clone());
    let starts = starts(store, &topic, &entries, Some(session));
    present(&mut topic);
    Ok(Some(LessonMap { topic, current, starts }))
}

/// The concept the tutor's last reply was on.
pub fn named(messages: &[Message]) -> Option<String> {
    messages.iter().rev().find(|m| m.role == Role::Assistant)?.concept.clone()
}

/// Turns a topic's text into HTML.
pub fn present(topic: &mut Topic) {
    let html = |s: &mut String| *s = render(s, Mode::Complete);
    let short = |s: &mut String| *s = inline(s);
    topic.sheets.clear();
    short(&mut topic.goal);
    topic.review.iter_mut().for_each(short);
    topic.misconceptions.iter_mut().for_each(|m| short(&mut m.text));
    topic.questions.iter_mut().for_each(|q| html(&mut q.text));
    for concept in &mut topic.concepts {
        short(&mut concept.name);
        short(&mut concept.sources);
        concept.history.iter_mut().for_each(|h| html(&mut h.text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    #[test]
    fn an_exam_does_not_say_what_the_helper_did() {
        let by = Settings { provider: Provider::OpenRouter, model: "m".into(), effort: None };
        let page = PageRef { file: "a.pdf".into(), page: 1 };
        let mut job = Job { kind: Kind::Research, title: "The ANSWER".into(), report: "ANSWER".into(), failed: false, by, usage: None, sight: None, seconds: 1, pages: vec![page], files: vec!["ANSWER.md".into()] };
        let shown = |job: &Job, secret| serde_json::to_string(&show_job(job, secret)).unwrap();
        assert!(shown(&job, false).contains("ANSWER") && !shown(&job, true).contains("ANSWER") && !shown(&job, true).contains("a.pdf"));
        // What a visual's maker says isn't for the student, unless it is why there is none.
        job.kind = Kind::Visual;
        assert!(show_job(&job, false).html.is_empty());
        job.failed = true;
        assert!(show_job(&job, false).html.contains("ANSWER") && !shown(&job, true).contains("ANSWER"));
    }
}
