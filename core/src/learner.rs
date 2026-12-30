//! What the tutor knows about you.
//!
//! `events/<device>/<year-month>.jsonl` holds what happened and only grows.
//! Everything else (levels, fading, the map) is worked out from it, for any
//! moment, so the rules here can change without losing anything.

use crate::log;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const DAY: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Reasoning and exercise passed.
    Known,
    Learning,
    /// Seen in a shallow pass.
    Overview,
    Shaky,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Correct,
    Partial,
    Wrong,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Import,
    Tutor,
    /// Your own correction.
    You,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Topic { topic: String, name: String, goal: String },
    Concept {
        concept: String,
        topic: String,
        name: String,
        requires: Vec<String>,
        /// Taken for granted when the topic was planned.
        #[serde(default)]
        root: bool,
        /// What the topic leads to.
        #[serde(default)]
        goal: bool,
        #[serde(default)]
        sources: String,
        #[serde(default)]
        sheet: Option<String>,
    },
    Assessed { concept: String, level: Level, by: Source, #[serde(default)] note: String },
    Answered { concept: String, question: String, answer: String, verdict: Verdict, #[serde(default)] hints: u32, #[serde(default)] note: String, /** Asked in an exam. */ #[serde(default)] exam: bool, /** The student had to put the whole idea together. */ #[serde(default)] wrapup: bool },
    /// A question from an earlier session that isn't tied to one concept.
    Question { topic: String, question: String, result: String },
    Misconception { topic: String, misconception: Uuid, text: String, resolved: bool },
    Review { topic: String, text: String },
    Sheet { topic: String, sheet: String, text: String },
    /// Takes an entry back, as if it had never been recorded.
    Retracted { entry: Uuid },
    /// Written by a newer version of the app.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: Uuid,
    /// Milliseconds since 1970.
    pub time: u64,
    /// The lesson it comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<Uuid>,
    #[serde(flatten)]
    pub event: Event,
}

impl Entry {
    pub fn new(event: Event) -> Self {
        Self { id: Uuid::now_v7(), time: now(), session: None, event }
    }
}

pub fn retracted(entries: &[Entry]) -> HashSet<Uuid> {
    entries.iter().filter_map(|e| if let Event::Retracted { entry } = e.event { Some(entry) } else { None }).collect()
}

pub struct Events {
    root: PathBuf,
    device: String,
}

impl Events {
    pub fn new(data: &Path, device: String) -> Self {
        Self { root: data.join("events"), device }
    }

    /// All entries, oldest first, each once.
    pub fn load(&self) -> io::Result<Vec<Entry>> {
        let devices = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut all: Vec<Entry> = Vec::new();
        for device in devices {
            let path = device?.path();
            if path.is_dir() {
                all.extend(log::read_folder(&path)?);
            }
        }
        all.sort_by_key(|e| (e.time, e.id));
        let mut seen = HashSet::new();
        all.retain(|e| seen.insert(e.id));
        Ok(all)
    }

    /// Adds the entries that aren't there yet. Returns how many were new.
    pub fn append(&self, entries: &[Entry], now: u64) -> io::Result<usize> {
        let known: HashSet<Uuid> = self.load()?.iter().map(|e| e.id).collect();
        let new: Vec<&Entry> = entries.iter().filter(|e| !known.contains(&e.id)).collect();
        if !new.is_empty() {
            let (year, month, _) = date(now);
            log::append(&self.root.join(&self.device).join(format!("{year}-{month:02}.jsonl")), &new)?;
        }
        Ok(new.len())
    }
}

/// How well something is remembered, after FSRS-5 with its default weights.
///
/// FSRS was fitted on flashcards, so for whole concepts these are starting
/// values, not measured ones.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Memory {
    /// Days until the chance of recall drops to 90%.
    stability: f64,
    /// From 1 (easy) to 10.
    difficulty: f64,
    time: u64,
}

const W: [f64; 19] = [
    0.40255, 1.18385, 3.173, 15.69105, 7.1949, 0.5345, 1.4604, 0.0046, 1.54575, 0.1192, 1.01925, 1.9395, 0.11, 0.29605,
    2.2698, 0.2315, 2.9898, 0.51655, 0.6621,
];

#[derive(Clone, Copy, PartialEq)]
enum Grade {
    Again = 1,
    Hard = 2,
    Good = 3,
    Easy = 4,
}

impl Memory {
    fn first(grade: Grade, time: u64) -> Self {
        Self { stability: W[grade as usize - 1], difficulty: Self::first_difficulty(grade), time }
    }

    fn first_difficulty(grade: Grade) -> f64 {
        (W[4] - (W[5] * (grade as u8 as f64 - 1.0)).exp() + 1.0).clamp(1.0, 10.0)
    }

    fn chance(&self, now: u64) -> f64 {
        let days = now.saturating_sub(self.time) as f64 / DAY as f64;
        (1.0 + 19.0 / 81.0 * days / self.stability).powf(-0.5)
    }

    fn recalled(self, grade: Grade, time: u64) -> Self {
        let g = grade as u8 as f64;
        let (s, d, r) = (self.stability, self.difficulty, self.chance(time));
        let stability = if time.saturating_sub(self.time) < DAY {
            s * (W[17] * (g - 3.0 + W[18])).exp()
        } else if grade == Grade::Again {
            (W[11] * d.powf(-W[12]) * ((s + 1.0).powf(W[13]) - 1.0) * (W[14] * (1.0 - r)).exp()).min(s)
        } else {
            let bonus = match grade {
                Grade::Hard => W[15],
                Grade::Easy => W[16],
                _ => 1.0,
            };
            s * (1.0 + W[8].exp() * (11.0 - d) * s.powf(-W[9]) * ((W[10] * (1.0 - r)).exp() - 1.0) * bonus)
        };
        let moved = d - W[6] * (g - 3.0) * (10.0 - d) / 9.0;
        let difficulty = (W[7] * Self::first_difficulty(Grade::Easy) + (1.0 - W[7]) * moved).clamp(1.0, 10.0);
        Self { stability: stability.max(0.1), difficulty, time }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Never covered.
    New,
    /// A starting point nobody has checked.
    Assumed,
    Learning,
    Overview,
    Shaky,
    Solid,
    Fading,
    Faded,
}

#[derive(Clone, Debug, Serialize)]
pub struct Moment {
    pub time: u64,
    pub text: String,
    pub session: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Concept {
    pub id: String,
    pub name: String,
    pub requires: Vec<String>,
    pub root: bool,
    pub goal: bool,
    pub sources: String,
    pub sheet: Option<String>,
    pub status: Status,
    /// Estimated chance that it would be recalled now, from 0 to 1.
    pub chance: Option<f64>,
    pub checked: Option<u64>,
    /// How many exam questions there were on it.
    pub examined: u32,
    /// The evidence, oldest first.
    pub history: Vec<Moment>,
    #[serde(skip)]
    memory: Option<Memory>,
    #[serde(skip)]
    level: Option<Level>,
    /// It was judged known at least once.
    #[serde(skip)]
    mastered: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Misconception {
    pub text: String,
    pub resolved: bool,
    pub time: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Topic {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub concepts: Vec<Concept>,
    pub misconceptions: Vec<Misconception>,
    pub review: Vec<String>,
    pub questions: Vec<Moment>,
    pub sheets: BTreeMap<String, String>,
    /// The last time anything happened.
    pub last: u64,
}

/// The state at a moment, from the entries up to then.
pub fn state(entries: &[Entry], now: u64) -> Vec<Topic> {
    let mut topics: BTreeMap<&str, Topic> = BTreeMap::new();
    let mut place: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    let mut mistakes: BTreeMap<Uuid, (&str, usize)> = BTreeMap::new();
    let gone = retracted(entries);
    let past = || entries.iter().filter(|e| e.time <= now && !gone.contains(&e.id));

    for entry in past() {
        if let Event::Topic { topic, name, goal } = &entry.event {
            let t = topics.entry(topic).or_default();
            (t.id, t.name, t.goal) = (topic.clone(), name.clone(), goal.clone());
        }
    }
    for entry in past() {
        let Event::Concept { concept, topic, name, requires, root, goal, sources, sheet } = &entry.event else { continue };
        let Some(t) = topics.get_mut(topic.as_str()) else { continue };
        let new = Concept {
            id: concept.clone(),
            name: name.clone(),
            requires: requires.clone(),
            root: *root,
            goal: *goal,
            sources: sources.clone(),
            sheet: sheet.clone(),
            status: Status::New,
            chance: None,
            checked: None,
            examined: 0,
            history: Vec::new(),
            memory: None,
            level: None,
            mastered: false,
        };
        match place.get(concept.as_str()) {
            Some((owner, at)) if *owner == topic.as_str() => t.concepts[*at] = new,
            Some(_) => {}
            None => {
                place.insert(concept, (topic, t.concepts.len()));
                t.concepts.push(new);
            }
        }
    }

    for Entry { time, event, session, .. } in past() {
        let session = *session;
        match event {
            Event::Assessed { concept, level, by, note } => {
                let Some((topic, at)) = place.get(concept.as_str()) else { continue };
                let t = topics.get_mut(topic).unwrap();
                t.last = t.last.max(*time);
                let c = &mut t.concepts[*at];
                // Passing a whole study of a concept is worth more than one right answer.
                let first = *level == Level::Known && !c.mastered;
                c.remember(
                    match level {
                        Level::Known if first => Grade::Easy,
                        Level::Known => Grade::Good,
                        Level::Learning | Level::Overview => Grade::Hard,
                        Level::Shaky => Grade::Again,
                    },
                    *time,
                );
                if let Some(memory) = c.memory.as_mut().filter(|_| first) {
                    memory.stability = memory.stability.max(W[3]);
                    c.mastered = true;
                }
                c.level = Some(*level);
                let who = match by {
                    Source::Import => "Study record",
                    Source::Tutor => "Tutor",
                    Source::You => "You",
                };
                let level = format!("{level:?}").to_lowercase();
                let note = if note.is_empty() { String::new() } else { format!(" ({note})") };
                c.history.push(Moment { time: *time, text: format!("{who}: {level}{note}"), session });
            }
            Event::Answered { concept, question, answer, verdict, hints, note, exam, .. } => {
                let Some((topic, at)) = place.get(concept.as_str()) else { continue };
                let t = topics.get_mut(topic).unwrap();
                t.last = t.last.max(*time);
                let c = &mut t.concepts[*at];
                let grade = match verdict {
                    Verdict::Correct if *hints == 0 => Grade::Good,
                    Verdict::Correct | Verdict::Partial => Grade::Hard,
                    Verdict::Wrong => Grade::Again,
                };
                c.remember(grade, *time);
                c.examined += *exam as u32;
                c.level = Some(match (verdict, c.level) {
                    (Verdict::Wrong, _) => Level::Shaky,
                    (Verdict::Correct, Some(Level::Shaky)) if *hints == 0 => Level::Known,
                    (_, Some(level)) => level,
                    (_, None) => Level::Learning,
                });
                let verdict = format!("{verdict:?}").to_lowercase();
                let hints = if *hints == 0 { String::new() } else { format!(", {hints} hints") };
                let note = if note.is_empty() { String::new() } else { format!("\n\n{note}") };
                c.history.push(Moment { time: *time, text: format!("**{question}**\n\n{answer}\n\n{verdict}{hints}{}{note}", if *exam { ", in an exam" } else { "" }), session });
            }
            Event::Question { topic, question, result } => {
                if let Some(t) = topics.get_mut(topic.as_str()) {
                    t.last = t.last.max(*time);
                    t.questions.push(Moment { time: *time, text: format!("**{question}**\n\n{result}"), session });
                }
            }
            Event::Misconception { topic, misconception, text, resolved } => {
                let Some(t) = topics.get_mut(topic.as_str()) else { continue };
                let new = Misconception { text: text.clone(), resolved: *resolved, time: *time };
                match mistakes.get(misconception) {
                    Some((_, at)) => t.misconceptions[*at] = new,
                    None => {
                        mistakes.insert(*misconception, (topic, t.misconceptions.len()));
                        t.misconceptions.push(new);
                    }
                }
            }
            Event::Review { topic, text } => {
                if let Some(t) = topics.get_mut(topic.as_str()) {
                    t.review.push(text.clone());
                }
            }
            Event::Sheet { topic, sheet, text } => {
                if let Some(t) = topics.get_mut(topic.as_str()) {
                    t.sheets.insert(sheet.clone(), text.clone());
                }
            }
            Event::Topic { .. } | Event::Concept { .. } | Event::Retracted { .. } | Event::Unknown => {}
        }
    }

    let mut out: Vec<Topic> = topics.into_values().collect();
    for concept in out.iter_mut().flat_map(|t| &mut t.concepts) {
        concept.settle(now);
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| a.name.cmp(&b.name)));
    out
}

impl Concept {
    fn remember(&mut self, grade: Grade, time: u64) {
        self.memory = Some(match self.memory {
            Some(memory) => memory.recalled(grade, time),
            None => Memory::first(grade, time),
        });
        self.checked = Some(time);
    }

    fn settle(&mut self, now: u64) {
        self.chance = self.memory.map(|m| m.chance(now));
        self.status = match (self.level, self.chance) {
            (Some(Level::Shaky), _) => Status::Shaky,
            (Some(Level::Learning), _) => Status::Learning,
            (Some(Level::Overview), _) => Status::Overview,
            (Some(Level::Known), Some(c)) if c < 0.6 => Status::Faded,
            (Some(Level::Known), Some(c)) if c < 0.85 => Status::Fading,
            (Some(Level::Known), _) => Status::Solid,
            (None, _) if self.root => Status::Assumed,
            (None, _) => Status::New,
        };
    }
}

/// The learner in a few lines, for the tutor's instructions.
pub fn summary(topics: &[Topic]) -> String {
    if topics.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "What the student has studied, from recorded evidence. Status is an estimate that fades with time: \
         check faded or shaky concepts before building on them, and don't mention this list unless asked.\n",
    );
    for topic in topics {
        let _ = writeln!(out, "\n{} (last studied {})", topic.name, day(topic.last));
        for (status, label) in [
            (Status::Solid, "solid"),
            (Status::Fading, "fading"),
            (Status::Faded, "faded"),
            (Status::Shaky, "shaky"),
            (Status::Learning, "in progress"),
            (Status::Overview, "seen only as an overview"),
            (Status::New, "not studied"),
        ] {
            let names: Vec<&str> =
                topic.concepts.iter().filter(|c| c.status == status && !c.goal).map(|c| c.name.as_str()).collect();
            if !names.is_empty() {
                let _ = writeln!(out, "- {label}: {}", names.join("; "));
            }
        }
        for m in topic.misconceptions.iter().filter(|m| !m.resolved) {
            let _ = writeln!(out, "- open misconception: {}", m.text);
        }
    }
    out
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn day(time: u64) -> String {
    let (year, month, day) = date(time);
    format!("{year}-{month:02}-{day:02}")
}

/// Year, month and day in UTC, after Howard Hinnant's `civil_from_days`.
fn date(time: u64) -> (i64, u32, u32) {
    let z = (time / DAY) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Noon UTC on a `2026-12-29` date.
pub fn parse_day(text: &str) -> Option<u64> {
    let mut parts = text.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days as u64 * DAY + DAY / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u64, event: Event) -> Entry {
        Entry { id: Uuid::new_v4(), time: 1_000 * DAY + day * DAY, session: None, event }
    }
    fn setup() -> Vec<Entry> {
        let concept = |id: &str, requires: &[&str]| Event::Concept {
            concept: id.into(),
            topic: "t".into(),
            name: id.to_uppercase(),
            requires: requires.iter().map(|r| r.to_string()).collect(),
            root: false,
            goal: false,
            sources: String::new(),
            sheet: None,
        };
        vec![
            at(0, Event::Topic { topic: "t".into(), name: "Topic".into(), goal: "exam".into() }),
            at(0, concept("a", &[])),
            at(0, concept("b", &["a"])),
        ]
    }
    fn assessed(day: u64, level: Level) -> Entry {
        at(day, Event::Assessed { concept: "a".into(), level, by: Source::Import, note: String::new() })
    }
    fn answered(day: u64, verdict: Verdict, hints: u32) -> Entry {
        at(day, Event::Answered { concept: "a".into(), question: "q".into(), answer: "x".into(), verdict, hints, note: String::new(), exam: false, wrapup: false })
    }
    fn a_on(day: u64, events: Vec<Entry>) -> Concept {
        let mut all = setup();
        all.extend(events);
        state(&all, (1_000 + day) * DAY)[0].concepts[0].clone()
    }

    #[test]
    fn knowledge_fades() {
        let status = |day| a_on(day, vec![assessed(0, Level::Known)]).status;
        assert_eq!([status(0), status(10), status(45), status(180)], [Status::Solid, Status::Solid, Status::Fading, Status::Faded]);
    }

    #[test]
    fn spaced_recalls_keep_it_longer_than_crammed_ones() {
        let chance = |days: [u64; 3]| {
            let mut events = vec![assessed(0, Level::Known)];
            events.extend(days.map(|d| answered(d, Verdict::Correct, 0)));
            a_on(days[2] + 120, events).chance.unwrap()
        };
        assert!(chance([20, 60, 120]) > chance([1, 2, 3]) + 0.1, "{} {}", chance([20, 60, 120]), chance([1, 2, 3]));
    }

    #[test]
    fn help_counts_for_less_and_mistakes_show() {
        let after = |verdict, hints| a_on(60, vec![assessed(0, Level::Known), answered(20, verdict, hints)]);
        assert!(after(Verdict::Correct, 0).chance > after(Verdict::Correct, 2).chance);
        assert!(after(Verdict::Correct, 2).chance > after(Verdict::Wrong, 0).chance);
        assert_eq!(after(Verdict::Wrong, 0).status, Status::Shaky);
        assert_eq!(a_on(22, vec![assessed(0, Level::Known), answered(20, Verdict::Wrong, 0), answered(21, Verdict::Correct, 0)]).status, Status::Solid);
    }

    #[test]
    fn a_study_counts_the_same_with_its_answers_recorded() {
        let status = |day, events| a_on(day, events).status;
        let lesson = || vec![answered(0, Verdict::Correct, 0), answered(0, Verdict::Correct, 0), assessed(0, Level::Known)];
        assert_eq!(status(10, lesson()), Status::Solid);
        assert_eq!(status(45, lesson()), Status::Fading);
    }

    #[test]
    fn a_retracted_entry_never_happened() {
        let wrong = answered(20, Verdict::Wrong, 0);
        let undo = at(21, Event::Retracted { entry: wrong.id });
        assert_eq!(a_on(22, vec![assessed(0, Level::Known), wrong.clone(), undo.clone()]).status, Status::Solid);
        assert_eq!(a_on(20, vec![assessed(0, Level::Known), wrong, undo]).history.len(), 1);
    }

    #[test]
    fn the_past_can_be_replayed() {
        let events = || vec![assessed(5, Level::Shaky), assessed(9, Level::Known)];
        assert_eq!(a_on(1, events()).status, Status::New);
        assert_eq!(a_on(6, events()).status, Status::Shaky);
        assert_eq!(a_on(9, events()).status, Status::Solid);
        assert_eq!(a_on(9, events()).history.len(), 2);
        assert!(state(&setup(), 5).is_empty());
    }

    #[test]
    fn devices_merge_and_nothing_counts_twice() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Events::new(dir.path(), "a".into()), Events::new(dir.path(), "b".into()));
        let entries = setup();
        assert_eq!(a.append(&entries, 1_000 * DAY).unwrap(), 3);
        assert_eq!(b.append(&entries, 1_000 * DAY).unwrap(), 0);
        b.append(&[assessed(1, Level::Known)], 1_000 * DAY).unwrap();
        assert_eq!(a.load().unwrap().len(), 4);
        fs::write(dir.path().join("events/b/x.jsonl"), "{\"id\":\"01a2c1df-0000-7000-8000-000000000001\",\"time\":1,\"type\":\"future\",\"x\":1}\n").unwrap();
        assert!(matches!(a.load().unwrap()[0].event, Event::Unknown));
    }

    #[test]
    fn dates() {
        for text in ["1970-01-01", "2024-02-29", "2026-12-29", "2027-01-01"] {
            assert_eq!(day(parse_day(text).unwrap()), text);
        }
        assert_eq!(parse_day("2026-13-01"), None);
        assert_eq!(parse_day("soon"), None);
    }

    #[test]
    fn replaying_years_of_study_is_quick() {
        let mut all = setup();
        all.extend((0..20_000).map(|i| answered(i / 10, Verdict::Correct, 0)));
        let start = std::time::Instant::now();
        state(&all, 5_000 * DAY);
        println!("20,000 answers replayed in {:?}", start.elapsed());
        assert!(start.elapsed().as_millis() < 1_000);
    }
}
