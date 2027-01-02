//! What the tutor may write in the learner memory during a lesson.
//!
//! The model asks through tools, and the checks are here rather than in its
//! instructions. Nothing reaches the disk until the reply itself is saved.

use crate::{
    import::slug,
    learner::{self, Concept, Entry, Event, Level, Source, Status, Topic, Verdict},
    provider::{read_arguments, tool, ToolResult},
    session::{Message, Recorded},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};
use uuid::Uuid;

pub struct Lesson {
    session: Uuid,
    /// The topic's id, empty until there is one.
    pub topic: String,
    /// What was known before, then what this reply added.
    entries: Vec<Entry>,
    before: usize,
    pub records: Vec<Recorded>,
    /// The concept the tutor said it is on.
    pub concept: Option<String>,
    /// The plan the student was shown and hasn't agreed to yet.
    pub proposed: Option<Plan>,
    /// The plan this reply shows.
    pub plan: Option<Plan>,
    /// A new topic starts only from a plan the student has seen.
    pub must_propose: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    Start,
    Step,
    Goal,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Planned {
    name: String,
    #[serde(default)]
    requires: Vec<String>,
    part: Part,
    #[serde(default)]
    sources: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Plan {
    topic: String,
    goal: String,
    concepts: Vec<Planned>,
}

impl Plan {
    /// The concepts as a Markdown list.
    pub fn list(&self) -> String {
        let line = |c: &Planned| match c.requires.is_empty() {
            true => format!("- {}\n", c.name),
            false => format!("- {}; requires {}\n", c.name, c.requires.join(", ")),
        };
        format!("{}: {}\n\n{}", self.topic, self.goal, self.concepts.iter().map(line).collect::<String>())
    }
}

const PLANNED: &str = "Plan: ";

/// The last plan shown in a lesson, if none was saved since.
pub fn proposed(messages: &[Message]) -> Option<Plan> {
    let last = messages.iter().rev().find(|m| m.plan.is_some() || m.records.iter().any(|r| r.label.starts_with(PLANNED)))?;
    last.plan.clone()
}

#[derive(Deserialize)]
struct Answer {
    concept: String,
    question: String,
    answer: String,
    verdict: Verdict,
    #[serde(default)]
    hints: u32,
    #[serde(default)]
    note: String,
    #[serde(default)]
    wrapup: bool,
}

#[derive(Deserialize)]
struct Assessment {
    concept: String,
    level: Level,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct Mistake {
    text: String,
    #[serde(default)]
    resolved: bool,
}

#[derive(Deserialize)]
struct Sheet {
    concept: String,
    text: String,
}

#[derive(Deserialize)]
struct Open {
    topic: String,
}

#[derive(Deserialize)]
struct Start {
    concept: String,
}

/// The tools that write in the learner memory.
pub fn tools() -> Vec<Value> {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let one_of = |all: &[&str], about: &str| json!({ "type": "string", "enum": all, "description": about });
    let concept = text("The concept's name, exactly as in the plan");
    let plan = json!({
        "topic": text("A short name for the topic"),
        "goal": text("What the student wants from it, and whether it is an overview or a deep study"),
        "concepts": { "type": "array", "description": "In teaching order", "items": {
            "type": "object",
            "properties": {
                "name": text("A short name, at most about 40 characters"),
                "requires": { "type": "array", "items": { "type": "string" }, "description": "Names of the concepts it builds on directly, from this plan or already in the learner memory" },
                "part": one_of(&["start", "step", "goal"], "start: taken as already known; step: to be taught; goal: the single concept or skill everything leads to"),
                "sources": text("Where it is in the student's material, if known"),
            },
            "required": ["name", "requires", "part"],
        }},
    });
    vec![
        tool("propose_plan", "Show the student a plan as a graph, below your reply, before they agree to it. Nothing is saved.",
            plan.clone(), &["topic", "goal", "concepts"]),
        tool("save_proposed_plan", "Save the plan as you proposed it, once the student agrees.", json!({}), &[]),
        tool("open_topic", "Go on with a topic that is already in the learner memory. Returns its plan and evidence.",
            json!({ "topic": text("The topic's name") }), &["topic"]),
        tool("save_plan", "Save a plan, or extend the current one. Concepts already in the topic stay.",
            plan, &["topic", "goal", "concepts"]),
        tool("start_concept", "Say which concept you are teaching now, each time you move to one. The student sees it on the map.",
            json!({ "concept": concept }), &["concept"]),
        tool("record_answer", "Record how the student answered one of your questions.",
            json!({
                "concept": concept,
                "question": text("The question, understandable on its own"),
                "answer": text("What the student said, shortened"),
                "verdict": one_of(&["correct", "partial", "wrong"], "Judged on the reasoning"),
                "hints": { "type": "integer", "description": "Hints given before the answer" },
                "note": text("What the answer showed, if worth keeping"),
                "wrapup": { "type": "boolean", "description": "true if the student had to put the whole idea together, in their own words or as a chain of implications, and gave the reasoning" },
            }), &["concept", "question", "answer", "verdict", "hints", "wrapup"]),
        tool("set_level", "Set where the student stands on a concept.",
            json!({
                "concept": concept,
                "level": one_of(&["known", "learning", "overview", "shaky"], "known needs a correct wrap-up recorded first, and the goal two correct answers"),
                "note": text("What it is based on"),
            }), &["concept", "level", "note"]),
        tool("record_misconception", "Record a confirmed misconception, or mark an open one as resolved.",
            json!({
                "text": text("The misconception. To resolve one, repeat its text exactly"),
                "resolved": { "type": "boolean" },
            }), &["text", "resolved"]),
        tool("save_sheet", "Save a short theory text for a concept, replacing any earlier one.",
            json!({ "concept": concept, "text": text("Markdown with LaTeX math, theory only") }), &["concept", "text"]),
    ]
}

/// The concept a lesson is on: the one the tutor named, unless it is finished, else the
/// first one in the plan that isn't.
pub fn current<'a>(topic: &'a Topic, named: Option<&str>) -> Option<&'a Concept> {
    let open = |c: &&Concept| !c.root && !c.goal && !matches!(c.status, Status::Solid | Status::Overview);
    let named = named.and_then(|id| topic.concepts.iter().find(|c| c.id == id));
    named.or_else(|| topic.concepts.iter().find(open)).or_else(|| topic.concepts.iter().find(|c| c.goal))
}

/// Not covered yet, or found not to hold.
fn weak(c: &Concept) -> bool {
    matches!(c.status, Status::New | Status::Learning | Status::Shaky)
}

/// Every concept was covered, even if it has faded since, but not yet the whole of them.
fn review_due(topic: &Topic) -> bool {
    topic.concepts.iter().all(|c| c.goal == weak(c))
}

impl Lesson {
    pub fn new(session: Uuid, topic: String, concept: Option<String>, entries: Vec<Entry>) -> Self {
        Self { session, topic, before: entries.len(), entries, records: Vec::new(), concept, proposed: None, plan: None, must_propose: false }
    }

    /// The topic as it would be with this plan. Fails if the plan makes no sense.
    pub fn preview(&self, plan: &Plan) -> Result<Topic, String> {
        let mut trial = Self::new(self.session, self.topic.clone(), None, self.entries.clone());
        trial.plan(plan.clone())?;
        trial.state().into_iter().find(|t| t.id == trial.topic).ok_or("the plan is empty".into())
    }

    /// What this reply added, to save with it.
    pub fn added(&self) -> &[Entry] {
        &self.entries[self.before..]
    }

    /// Runs a tool and says what to tell the model.
    pub fn run(&mut self, tool: &str, arguments: &str) -> ToolResult {
        let result = match tool {
            "open_topic" => read_arguments(arguments).and_then(|a| self.open(a)),
            "propose_plan" => read_arguments(arguments).and_then(|a| self.propose(a)),
            "save_proposed_plan" => self.agree(),
            "save_plan" => read_arguments(arguments).and_then(|a| self.save(a)),
            "record_answer" => read_arguments(arguments).and_then(|a| self.answer(a)),
            "set_level" => read_arguments(arguments).and_then(|a| self.assess(a)),
            "record_misconception" => read_arguments(arguments).and_then(|a| self.mistake(a)),
            "save_sheet" => read_arguments(arguments).and_then(|a| self.sheet(a)),
            "start_concept" => read_arguments(arguments).and_then(|a| self.start(a)),
            _ => Err(format!("There is no tool called {tool}")),
        };
        result.unwrap_or_else(|e| format!("Not done: {e}")).into()
    }

    /// The topic as it stands, for the tutor's instructions.
    pub fn context(&self) -> String {
        let topics = self.state();
        let Some(topic) = topics.iter().find(|t| t.id == self.topic) else {
            return format!("No topic is open in this lesson yet.{}", self.waiting());
        };
        let mut out = format!("The topic of this lesson: {}\nGoal: {}\n\nConcepts:\n", topic.name, topic.goal);
        let name = |id: &String| topics.iter().flat_map(|t| &t.concepts).find(|c| c.id == *id).map(|c| c.name.as_str());
        for c in &topic.concepts {
            let _ = write!(out, "- {}: {}", c.name, match (c.goal, c.status) {
                (true, Status::New) => "the goal".into(),
                (true, status) => format!("the goal, {}", format!("{status:?}").to_lowercase()),
                (false, status) => format!("{status:?}").to_lowercase(),
            });
            let requires: Vec<&str> = c.requires.iter().filter_map(name).collect();
            if !requires.is_empty() {
                let _ = write!(out, "; requires {}", requires.join(", "));
            }
            if !c.sources.is_empty() {
                let _ = write!(out, "; in {}", c.sources);
            }
            out.push_str(if c.sheet.is_some() { "; has a sheet\n" } else { "\n" });
        }
        let open: Vec<&str> = topic.misconceptions.iter().filter(|m| !m.resolved).map(|m| m.text.as_str()).collect();
        for (title, lines) in [("Open misconceptions", open), ("To review", topic.review.iter().map(String::as_str).collect())] {
            if !lines.is_empty() {
                let _ = write!(out, "\n{title}:\n- {}\n", lines.join("\n- "));
            }
        }

        if let Some(c) = current(topic, self.concept.as_deref()) {
            let _ = write!(out, "\nThe map shows the student that you are on: {}\n", c.name);
        }

        if review_due(topic) {
            out.push_str("\nEvery concept is covered. The closing review is still due.\n");
        }

        let mut evidence: Vec<_> = topic.concepts.iter().flat_map(|c| c.history.iter().map(move |m| (m, c))).collect();
        evidence.sort_by_key(|(m, _)| m.time);
        let (here, earlier): (Vec<_>, Vec<_>) = evidence.into_iter().partition(|(m, _)| m.session == Some(self.session));
        let recent = &earlier[earlier.len().saturating_sub(12)..];
        for (title, moments) in [("Latest evidence from earlier", recent), ("Already recorded in this lesson", &here[..])] {
            if !moments.is_empty() {
                let _ = write!(out, "\n{title}:\n");
                for (m, c) in moments {
                    let _ = writeln!(out, "- {} {}: {}", learner::day(m.time), c.name, m.text.replace("\n\n", " | "));
                }
            }
        }
        out + &self.waiting()
    }

    fn waiting(&self) -> String {
        let about = |plan: &Plan| format!("\n\nYou showed the student this plan, and it isn't saved yet:\n\n{}", plan.list());
        self.proposed.as_ref().map(about).unwrap_or_default()
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// A hard question went well. Enough of them make the concept known.
    pub(crate) fn passed(&mut self, concept: &str) {
        let known = self.state().iter().flat_map(|t| &t.concepts).any(|c| c.id == concept && c.status == Status::Solid);
        if !known {
            // Refused while there is too little evidence, which is fine.
            let _ = self.assess(Assessment { concept: concept.into(), level: Level::Known, note: "Exam".into() });
        }
    }

    pub(crate) fn state(&self) -> Vec<Topic> {
        // Another device's clock may be ahead.
        let latest = self.entries.iter().map(|e| e.time).max().unwrap_or(0);
        learner::state(&self.entries, learner::now().max(latest))
    }

    pub(crate) fn add(&mut self, label: String, events: Vec<Event>) {
        let new: Vec<Entry> = events.into_iter().map(|e| Entry { session: Some(self.session), ..Entry::new(e) }).collect();
        self.records.push(Recorded { label, entries: new.iter().map(|e| e.id).collect() });
        self.entries.extend(new);
    }

    /// The concept with this name, in this topic first.
    pub(crate) fn find(&self, topics: &[Topic], name: &str) -> Result<(String, Concept), String> {
        let wanted = slug(name);
        let mut all: Vec<(&Topic, &Concept)> = topics
            .iter()
            .flat_map(|t| t.concepts.iter().map(move |c| (t, c)))
            .filter(|(_, c)| c.id == name || slug(&c.name) == wanted)
            .collect();
        all.sort_by_key(|(t, _)| t.id != self.topic);
        if let Some((t, c)) = all.first() {
            return Ok((t.id.clone(), (*c).clone()));
        }
        let here = topics.iter().find(|t| t.id == self.topic);
        let names: Vec<&str> = here.iter().flat_map(|t| &t.concepts).map(|c| c.name.as_str()).collect();
        Err(match names.is_empty() {
            true => format!("no concept called \"{name}\", and no plan is saved yet"),
            false => format!("no concept called \"{name}\". This topic has: {}", names.join("; ")),
        })
    }

    fn start(&mut self, Start { concept }: Start) -> Result<String, String> {
        let (topic, c) = self.find(&self.state(), &concept)?;
        if topic != self.topic {
            return Err("this concept is in another topic, so it isn't on this lesson's map".into());
        }
        self.concept = Some(c.id);
        Ok("Done.".into())
    }

    fn open(&mut self, Open { topic }: Open) -> Result<String, String> {
        let topics = self.state();
        let found = topics.iter().find(|t| t.id == topic || slug(&t.name) == slug(&topic));
        self.topic = found.ok_or_else(|| {
            let names: Vec<&str> = topics.iter().map(|t| t.name.as_str()).collect();
            format!("there is no such topic. The memory has: {}", if names.is_empty() { "none".into() } else { names.join("; ") })
        })?.id.clone();
        self.concept = None;
        Ok(self.context())
    }

    fn propose(&mut self, plan: Plan) -> Result<String, String> {
        self.preview(&plan)?;
        self.plan = Some(plan);
        Ok("The student sees it as a graph below your reply. Present it in a few sentences and wait for their agreement.".into())
    }

    fn agree(&mut self) -> Result<String, String> {
        if self.plan.is_some() {
            return Err("the student hasn't seen this plan yet. Finish your reply and wait for their agreement".into());
        }
        let plan = self.proposed.clone().ok_or("there is no plan waiting. Show one with propose_plan first")?;
        let saved = self.plan(plan)?;
        self.proposed = None;
        Ok(saved)
    }

    fn save(&mut self, plan: Plan) -> Result<String, String> {
        if self.must_propose && !self.state().iter().any(|t| t.id == self.topic) {
            return Err("this is a new topic. Show the plan with propose_plan, and once the student agrees call save_proposed_plan".into());
        }
        self.plan(plan)
    }

    fn plan(&mut self, plan: Plan) -> Result<String, String> {
        let topics = self.state();
        // The plan of a lesson that has a topic changes that one, whatever its name.
        let current = topics.iter().find(|t| t.id == self.topic).or_else(|| topics.iter().find(|t| slug(&t.name) == slug(&plan.topic)));
        let topic = current.map_or_else(|| slug(&plan.topic), |t| t.id.clone());
        if topic.is_empty() || plan.concepts.is_empty() {
            return Err("a plan needs a name and concepts".into());
        }

        let mut ids: HashMap<String, String> = HashMap::new();
        for c in &plan.concepts {
            let key = slug(&c.name);
            if key.is_empty() {
                return Err("every concept needs a name".into());
            }
            let old = current.and_then(|t| t.concepts.iter().find(|o| slug(&o.name) == key)).map(|o| o.id.clone());
            if ids.insert(key.clone(), old.unwrap_or_else(|| format!("{topic}/{key}"))).is_some() {
                return Err(format!("\"{}\" is in the plan twice", c.name));
            }
        }
        let had_goal = current.is_some_and(|t| t.concepts.iter().any(|c| c.goal));
        let goals = plan.concepts.iter().filter(|c| c.part == Part::Goal).count();
        if goals > 1 || (goals == 0 && !had_goal) {
            return Err("the plan needs exactly one concept with part \"goal\"".into());
        }

        let mut links: HashMap<String, Vec<String>> =
            topics.iter().flat_map(|t| &t.concepts).map(|c| (c.id.clone(), c.requires.clone())).collect();
        let (title, goal) = (plan.topic.trim(), plan.goal.trim());
        let mut events = Vec::new();
        if !current.is_some_and(|t| t.name == title && t.goal == goal) {
            events.push(Event::Topic { topic: topic.clone(), name: title.into(), goal: goal.into() });
        }
        for c in &plan.concepts {
            let id = &ids[&slug(&c.name)];
            let old = current.and_then(|t| t.concepts.iter().find(|o| o.id == *id));
            let mut requires = Vec::new();
            for name in &c.requires {
                let found = match ids.get(&slug(name)) {
                    Some(id) => id.clone(),
                    None => self.find(&topics, name).map_err(|_| format!("\"{}\" requires \"{name}\", which is neither in the plan nor in the memory", c.name))?.1.id,
                };
                if !requires.contains(&found) {
                    requires.push(found);
                }
            }
            links.insert(id.clone(), requires.clone());
            let (root, goal) = (c.part == Part::Start, c.part == Part::Goal);
            if old.is_some_and(|o| o.requires == requires && (o.root, o.goal) == (root, goal) && (c.sources.is_empty() || c.sources == o.sources)) {
                continue;
            }
            events.push(Event::Concept {
                concept: id.clone(),
                topic: topic.clone(),
                name: c.name.trim().into(),
                requires,
                root,
                goal,
                sources: if c.sources.is_empty() { old.map(|o| o.sources.clone()).unwrap_or_default() } else { c.sources.clone() },
                sheet: old.and_then(|o| o.sheet.clone()),
            });
        }
        if let Some(c) = plan.concepts.iter().find(|c| in_a_circle(&ids[&slug(&c.name)], &links)) {
            return Err(format!("\"{}\" ends up requiring itself", c.name));
        }

        self.topic = topic;
        if events.is_empty() {
            return Ok("Nothing changed, this plan was already saved.".into());
        }
        self.add(format!("{PLANNED}{title}, {} concepts", plan.concepts.len()), events);
        Ok("Saved.".into())
    }

    fn answer(&mut self, a: Answer) -> Result<String, String> {
        let (_, concept) = self.find(&self.state(), &a.concept)?;
        let repeated = self.entries.iter().any(|e| {
            e.session == Some(self.session)
                && matches!(&e.event, Event::Answered { concept: c, question, .. } if *c == concept.id && slug(question) == slug(&a.question))
        });
        if repeated {
            return Err("this question is already recorded".into());
        }
        let verdict = format!("{:?}", a.verdict).to_lowercase();
        let help = match a.hints {
            0 => String::new(),
            1 => " with a hint".into(),
            n => format!(" with {n} hints"),
        };
        self.add(
            format!("{}: {verdict}{help}", concept.name),
            vec![Event::Answered { concept: concept.id, question: a.question, answer: a.answer, verdict: a.verdict, hints: a.hints, note: a.note, exam: false, wrapup: a.wrapup }],
        );
        Ok("Recorded.".into())
    }

    fn assess(&mut self, a: Assessment) -> Result<String, String> {
        let topics = self.state();
        let (topic, concept) = self.find(&topics, &a.concept)?;
        let gone = learner::retracted(&self.entries);
        let shown = |e: &Entry| {
            !gone.contains(&e.id) && matches!(&e.event, Event::Answered { concept: c, verdict: Verdict::Correct, .. } if *c == concept.id)
        };
        // Small steps answered right don't show that the pieces hold together.
        let together = |e: &Entry| shown(e) && matches!(e.event, Event::Answered { wrapup: true, .. } | Event::Answered { exam: true, .. });
        if a.level == Level::Known && !self.entries.iter().any(together) {
            return Err("known needs a correct wrap-up: ask the student to put the idea together in their own words or as a chain of implications, then record it with wrapup".into());
        }
        if a.level == Level::Known && concept.goal {
            if self.entries.iter().filter(|e| shown(e)).count() < 2 {
                return Err("the goal needs two correct answers recorded on it. Go on with the closing review".into());
            }
            // The whole can't hold while a part of it doesn't.
            let left: Vec<&str> = topics.iter().filter(|t| t.id == topic).flat_map(|t| &t.concepts).filter(|c| !c.goal && weak(c)).map(|c| c.name.as_str()).collect();
            if !left.is_empty() {
                return Err(format!("the goal is known only once every concept holds. Go on with: {}", left.join("; ")));
            }
        }
        // It is finished, so the map moves on.
        if matches!(a.level, Level::Known | Level::Overview) && self.concept.as_ref() == Some(&concept.id) {
            self.concept = None;
        }
        let level = format!("{:?}", a.level).to_lowercase();
        self.add(format!("{} is now {level}", concept.name), vec![Event::Assessed { concept: concept.id, level: a.level, by: Source::Tutor, note: a.note }]);
        Ok("Recorded.".into())
    }

    fn mistake(&mut self, m: Mistake) -> Result<String, String> {
        if self.topic.is_empty() {
            return Err("save a plan or open a topic first".into());
        }
        let gone = learner::retracted(&self.entries);
        let known = self.entries.iter().rev().find_map(|e| match &e.event {
            Event::Misconception { topic, misconception, text, .. }
                if *topic == self.topic && !gone.contains(&e.id) && slug(text) == slug(&m.text) => Some((*misconception, text.clone())),
            _ => None,
        });
        if m.resolved && known.is_none() {
            return Err("no open misconception has this text".into());
        }
        let (misconception, text) = known.unwrap_or_else(|| (Uuid::now_v7(), m.text));
        let label = if m.resolved { "Misconception resolved" } else { "Misconception" };
        self.add(format!("{label}: {text}"), vec![Event::Misconception { topic: self.topic.clone(), misconception, text, resolved: m.resolved }]);
        Ok("Recorded.".into())
    }

    fn sheet(&mut self, s: Sheet) -> Result<String, String> {
        let (topic, c) = self.find(&self.state(), &s.concept)?;
        let sheet = slug(&c.name);
        let link = Event::Concept {
            concept: c.id, topic: topic.clone(), name: c.name.clone(), requires: c.requires, root: c.root, goal: c.goal, sources: c.sources, sheet: Some(sheet.clone()),
        };
        self.add(format!("Sheet: {}", c.name), vec![Event::Sheet { topic, sheet, text: s.text }, link]);
        Ok("Saved.".into())
    }
}

fn in_a_circle(start: &str, links: &HashMap<String, Vec<String>>) -> bool {
    let mut seen = HashSet::new();
    let mut next: Vec<&String> = links.get(start).into_iter().flatten().collect();
    while let Some(id) = next.pop() {
        if id == start {
            return true;
        }
        if seen.insert(id) {
            next.extend(links.get(id).into_iter().flatten());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = r#"{"topic":"Binary Search","goal":"deep study","concepts":[
        {"name":"Sorted arrays","requires":[],"part":"start"},
        {"name":"Halving","requires":["Sorted arrays"],"part":"step"},
        {"name":"Search from scratch","requires":["halving"],"part":"goal"}]}"#;

    /// Shadows the real one, to compare only the text.
    impl PartialEq<&str> for ToolResult {
        fn eq(&self, other: &&str) -> bool {
            self.text == *other
        }
    }
    impl std::ops::Deref for ToolResult {
        type Target = str;
        fn deref(&self) -> &str {
            &self.text
        }
    }

    #[test]
    fn the_current_concept_moves_with_the_lesson() {
        let mut l = lesson();
        let now = |l: &Lesson| current(&l.state()[0], l.concept.as_deref()).unwrap().name.clone();
        assert_eq!(now(&l), "Halving");
        assert_eq!(l.run("start_concept", r#"{"concept":"sorted arrays"}"#), "Done.");
        assert_eq!(now(&l), "Sorted arrays");
        l.run("start_concept", r#"{"concept":"halving"}"#);
        l.run("record_answer", &wrapup("q1"));
        l.run("set_level", r#"{"concept":"Halving","level":"known"}"#);
        assert_eq!(now(&l), "Search from scratch");
        assert!(l.run("start_concept", r#"{"concept":"Heaps"}"#).starts_with("Not done"));
        assert!(l.context().contains("you are on: Search from scratch"));
    }

    fn lesson() -> Lesson {
        let mut lesson = Lesson::new(Uuid::now_v7(), String::new(), None, Vec::new());
        assert_eq!(lesson.run("save_plan", PLAN), "Saved.");
        lesson
    }
    fn answer(question: &str, verdict: &str) -> String {
        json!({ "concept": "halving", "question": question, "answer": "a", "verdict": verdict, "hints": 0 }).to_string()
    }
    fn wrapup(question: &str) -> String {
        answer(question, "correct").replace('{', r#"{"wrapup":true,"#)
    }
    fn halving(lesson: &Lesson) -> Concept {
        lesson.find(&lesson.state(), "Halving").unwrap().1
    }

    #[test]
    fn a_lesson_from_plan_to_known() {
        let mut l = lesson();
        assert_eq!(l.topic, "binary-search");
        assert_eq!(halving(&l).requires, ["binary-search/sorted-arrays"]);
        let known = r#"{"concept":"Halving","level":"known","note":"n"}"#;
        assert!(l.run("set_level", known).starts_with("Not done"));
        assert_eq!(l.run("record_answer", &answer("Why?", "correct")), "Recorded.");
        assert!(l.run("record_answer", &answer("why", "correct")).contains("already"));
        assert!(l.run("set_level", known).starts_with("Not done"));
        l.run("record_answer", &answer("What if there are two?", "correct"));
        assert!(l.run("set_level", known).contains("wrap-up"));
        l.run("record_answer", &wrapup("Explain it all"));
        assert_eq!(l.run("set_level", known), "Recorded.");
        assert_eq!(halving(&l).status, Status::Solid);
        assert_eq!(l.records.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Plan: Binary Search, 3 concepts", "Halving: correct", "Halving: correct", "Halving: correct", "Halving is now known"]);
        assert_eq!(l.added().len(), 8);
        let context = l.context();
        assert!(context.contains("Halving: solid; requires Sorted arrays") && context.contains("Already recorded in this lesson"), "{context}");
    }

    #[test]
    fn a_topic_closes_with_a_review_of_the_whole() {
        let mut l = lesson();
        let due = |l: &Lesson| l.context().contains("closing review is still due");
        let on = |concept: &str, question: &str, verdict: &str| wrapup(question).replace("halving", concept).replace("correct", verdict);
        let known = |concept: &str| json!({ "concept": concept, "level": "known", "note": "n" }).to_string();
        l.run("record_answer", &on("Search from scratch", "whole 1", "correct"));
        assert!(l.run("set_level", &known("Search from scratch")).contains("two correct answers"));
        l.run("record_answer", &on("Search from scratch", "whole 2", "correct"));
        assert!(!due(&l));
        assert!(l.run("set_level", &known("Search from scratch")).contains("Go on with: Halving"));

        l.run("record_answer", &on("halving", "q1", "correct"));
        l.run("record_answer", &on("halving", "q2", "correct"));
        assert_eq!(l.run("set_level", &known("halving")), "Recorded.");
        assert!(due(&l));
        // A gap found by the review opens the lesson again.
        l.run("record_answer", &on("halving", "whole 3", "wrong"));
        assert!(!due(&l));
        assert!(l.run("set_level", &known("Search from scratch")).starts_with("Not done"));
        l.run("record_answer", &on("halving", "q3", "correct"));
        assert!(due(&l));
        assert_eq!(l.run("set_level", &known("Search from scratch")), "Recorded.");
        assert!(!due(&l) && l.context().contains("Search from scratch: the goal, solid"), "{}", l.context());
    }

    #[test]
    fn a_plan_is_shown_before_it_is_saved() {
        let fresh = || Lesson { must_propose: true, ..Lesson::new(Uuid::now_v7(), String::new(), None, Vec::new()) };
        let mut l = fresh();
        assert!(l.run("save_plan", PLAN).contains("propose_plan"));
        assert!(l.run("save_proposed_plan", "{}").starts_with("Not done"));
        assert!(l.run("propose_plan", &PLAN.replace(r#"["halving"]"#, r#"["Trees"]"#)).starts_with("Not done"));
        assert!(l.plan.is_none());
        assert!(l.run("propose_plan", PLAN).contains("graph"));
        assert!(l.run("save_proposed_plan", "{}").contains("hasn't seen"));
        assert!(l.added().is_empty() && l.records.is_empty() && l.topic.is_empty(), "nothing is recorded yet");
        let shown = l.preview(l.plan.as_ref().unwrap()).unwrap();
        assert_eq!((shown.id.as_str(), shown.concepts.len()), ("binary-search", 3));

        let mut reply = Message::new(None, crate::session::Role::Assistant, "ok?".into());
        reply.plan = l.plan.clone();
        let mut l = fresh();
        l.proposed = proposed(&[reply.clone(), Message::new(None, crate::session::Role::User, "yes".into())]);
        assert!(l.context().contains("- Halving; requires Sorted arrays"), "{}", l.context());
        assert_eq!(l.run("save_proposed_plan", ""), "Saved.");
        assert_eq!((l.topic.as_str(), l.state()[0].concepts.len()), ("binary-search", 3));
        assert!(!l.context().contains("isn't saved yet"));
        let mut saved = Message::new(None, crate::session::Role::Assistant, "go".into());
        saved.records = l.records.clone();
        assert!(proposed(&[reply, saved]).is_none());
    }

    #[test]
    fn plans_that_make_no_sense_are_refused() {
        let mut l = lesson();
        for (from, to) in [
            (r#""requires":[],"part":"start""#, r#""requires":["Halving"],"part":"start""#),
            (r#"["halving"]"#, r#"["Trees"]"#),
            (r#""part":"goal""#, r#""part":"step""#),
            (r#""Halving""#, r#""Sorted arrays""#),
        ] {
            let mut fresh = Lesson::new(Uuid::now_v7(), String::new(), None, Vec::new());
            assert!(fresh.run("save_plan", &PLAN.replace(from, to)).starts_with("Not done"), "{to}");
            assert!(fresh.added().is_empty());
        }
        assert!(l.run("save_plan", "{").starts_with("Not done"));
        assert!(l.run("record_answer", &answer("q", "correct").replace("halving", "Heaps")).contains("Search from scratch"));
        assert!(l.run("delete_everything", "{}").starts_with("Not done"));
    }

    #[test]
    fn a_longer_plan_keeps_the_evidence() {
        let mut l = lesson();
        l.run("record_answer", &answer("q", "wrong"));
        l.run("save_sheet", r#"{"concept":"Halving","text":"Half."}"#);
        let more = r#"{"topic":"Binary search","goal":"g","concepts":[{"name":"Halving","requires":["Sorted arrays"],"part":"step"},{"name":"Bounds","requires":["Halving"],"part":"step"}]}"#;
        assert_eq!(l.run("save_plan", more), "Saved.");
        assert!(l.run("save_plan", more).starts_with("Nothing changed"));
        let topics = l.state();
        assert_eq!((topics.len(), topics[0].concepts.len()), (1, 4));
        let c = halving(&l);
        assert_eq!((c.status, c.sheet.as_deref()), (Status::Shaky, Some("halving")));
        assert_eq!(topics[0].sheets["halving"], "Half.");
    }

    #[test]
    fn topics_build_on_each_other() {
        let first = lesson();
        let mut l = Lesson::new(Uuid::now_v7(), String::new(), None, first.entries.clone());
        let plan = r#"{"topic":"Trees","goal":"g","concepts":[{"name":"Search trees","requires":["Halving"],"part":"goal"}]}"#;
        assert_eq!(l.run("save_plan", plan), "Saved.");
        assert_eq!(l.find(&l.state(), "Search trees").unwrap().1.requires, ["binary-search/halving"]);
        assert!(l.context().contains("requires Halving"));
        assert!(l.run("open_topic", r#"{"topic":"binary search"}"#).contains("Sorted arrays"));
        assert_eq!(l.topic, "binary-search");
        assert!(l.run("open_topic", r#"{"topic":"cooking"}"#).contains("Trees"));
    }

    #[test]
    fn misconceptions_open_and_close() {
        let mut l = lesson();
        assert!(l.run("record_misconception", r#"{"text":"It halves the values","resolved":true}"#).starts_with("Not done"));
        l.run("record_misconception", r#"{"text":"It halves the values","resolved":false}"#);
        l.run("record_misconception", r#"{"text":"it halves the values.","resolved":true}"#);
        let all = &l.state()[0].misconceptions;
        assert_eq!((all.len(), all[0].resolved), (1, true));
    }
}
