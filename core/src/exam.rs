//! An exam: which concepts, one question at a time, and how each one went.
//!
//! The tutor's solutions and choices are kept with the session, since it wouldn't
//! remember them, but the app never shows them to the student.

use crate::{
    coding::Workshop,
    import::slug,
    learner::{Event, Status, Topic, Verdict},
    lesson::{self, Lesson},
    provider::{read_arguments, tool, ToolResult},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use uuid::Uuid;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Exam {
    /// The topic's id, empty until there is one.
    #[serde(default)]
    pub topic: String,
    /// Ids of the concepts it is about, empty until it starts.
    #[serde(default)]
    concepts: Vec<String>,
    /// No hints and no comments until the end.
    #[serde(default)]
    pub mock: bool,
    /// The student asked for code, and whether there was any yet.
    #[serde(default)]
    code: bool,
    #[serde(default)]
    coded: bool,
    /// The question waiting for an answer.
    #[serde(default)]
    open: Option<Question>,
    #[serde(default)]
    results: Vec<Outcome>,
    #[serde(default)]
    pub finished: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Question {
    concept: String,
    level: u8,
    question: String,
    solution: String,
    /// The coding exercise that belongs to it.
    #[serde(default)]
    exercise: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Outcome {
    concept: String,
    level: u8,
    verdict: Verdict,
}

/// How far the exam is, as the student sees it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Progress {
    /// The concept reached, from 1, and how many there are. Both 0 before it starts.
    pub reached: usize,
    pub total: usize,
    pub finished: bool,
}

impl Exam {
    fn reached(&self) -> usize {
        let mut seen: Vec<&str> = self.results.iter().map(|r| r.concept.as_str()).collect();
        seen.extend(self.open.iter().map(|q| q.concept.as_str()));
        seen.sort();
        seen.dedup();
        seen.len()
    }

    pub fn progress(&self) -> Progress {
        Progress { reached: self.reached(), total: self.concepts.len(), finished: self.finished }
    }

    /// Whether the student can still send code for this exercise.
    pub fn waits_for(&self, exercise: Uuid) -> bool {
        self.open.as_ref().is_some_and(|q| q.exercise == Some(exercise))
    }
}

#[derive(Deserialize)]
struct Start {
    concepts: Vec<String>,
    #[serde(default)]
    mock: bool,
    #[serde(default)]
    code: bool,
}

#[derive(Deserialize)]
struct Ask {
    concept: String,
    level: u8,
    question: String,
    solution: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Reasoning {
    Sound,
    Flawed,
    Missing,
}

#[derive(Deserialize)]
struct Record {
    answer: String,
    verdict: Verdict,
    reasoning: Reasoning,
    #[serde(default)]
    hints: u32,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct Finish {
    #[serde(default)]
    stopped: bool,
}

/// The tutor's side of an exam during one reply.
pub struct Examiner {
    pub exam: Exam,
    pub lesson: Lesson,
    pub workshop: Workshop,
    /// The open question was asked by this reply, so nobody has answered it yet.
    just_asked: bool,
}

impl Examiner {
    pub fn new(exam: Exam, lesson: Lesson, workshop: Workshop) -> Self {
        Self { exam, lesson, workshop, just_asked: false }
    }

    pub fn tools() -> Vec<Value> {
        let text = |about: &str| json!({ "type": "string", "description": about });
        let one_of = |all: &[&str], about: &str| json!({ "type": "string", "enum": all, "description": about });
        let shared = ["open_topic", "save_plan", "record_misconception"];
        let mut all: Vec<Value> = lesson::tools().into_iter().filter(|t| shared.iter().any(|s| t["function"]["name"] == *s)).collect();
        all.extend([
            tool("start_exam", "Start the exam on concepts of the open topic, one per question. The student isn't told which.",
                json!({
                    "concepts": { "type": "array", "items": { "type": "string" }, "description": "Names of the concepts, as in the topic, in the order to ask about them" },
                    "mock": { "type": "boolean", "description": "true only if the student asked for a mock exam: no hints and no comments until the end" },
                    "code": { "type": "boolean", "description": "true if the student asked to write code in this exam" },
                }), &["concepts", "mock", "code"]),
            tool("ask_question", "Call this right before you write a question to the student, each time. It keeps the question and your solution for when the answer comes.",
                json!({
                    "concept": text("The concept's name, one of those the exam started with"),
                    "level": { "type": "integer", "description": "1 general, 2 technical, 3 applied to a case, 4 multi-step work: a derivation, a calculation by hand, code" },
                    "question": text("The question, complete with its data"),
                    "solution": text("The correct answer with its steps, which you have checked. The student never sees it"),
                }), &["concept", "level", "question", "solution"]),
            tool("record_result", "Close the open question, once the student has solved it, can't get further with hints, or gives up.",
                json!({
                    "answer": text("What the student said, shortened"),
                    "verdict": one_of(&["correct", "partial", "wrong"], "wrong also when they gave up"),
                    "reasoning": one_of(&["sound", "flawed", "missing"], "How they got there. For code that passes its tests: sound"),
                    "hints": { "type": "integer", "description": "Hints given on this question" },
                    "note": text("The mistake or gap it showed, if any"),
                }), &["answer", "verdict", "reasoning", "hints"]),
            tool("finish_exam", "End the exam, after the last result. Then write the debrief.",
                json!({ "stopped": { "type": "boolean", "description": "true if the student asked to stop before the end" } }), &["stopped"]),
        ]);
        all.extend(Workshop::tools());
        all
    }

    /// Runs a tool and says what to tell the model.
    pub fn run(&mut self, tool: &str, arguments: &str) -> ToolResult {
        let result = match tool {
            "start_exam" => read_arguments(arguments).and_then(|a| self.start(a)),
            "ask_question" => read_arguments(arguments).and_then(|a| self.ask(a)),
            "record_result" => read_arguments(arguments).and_then(|a| self.record(a)),
            "finish_exam" => read_arguments(arguments).and_then(|a| self.finish(a)),
            "set_exercise" if !self.just_asked => Err("call ask_question for it first, in this same reply".into()),
            "run_python" | "set_exercise" => {
                let said = self.workshop.run(tool, arguments).expect("one of its tools");
                if let (true, Some(question), Some(exercise)) = (self.workshop.new, &mut self.exam.open, &self.workshop.exercise) {
                    question.exercise = Some(exercise.id);
                    self.exam.coded = true;
                }
                return said;
            }
            "open_topic" | "save_plan" if !self.exam.concepts.is_empty() => Err("the exam has already started".into()),
            "open_topic" => {
                let said = self.lesson.run(tool, arguments);
                return if said.text.starts_with("Not done") { said } else { self.coverage().into() };
            }
            "save_plan" | "record_misconception" => return self.lesson.run(tool, arguments),
            _ => Err(format!("There is no tool called {tool}")),
        };
        self.exam.topic = self.lesson.topic.clone();
        result.unwrap_or_else(|e| format!("Not done: {e}")).into()
    }

    /// What the exam is about, for saving it with the reply.
    pub fn state(&self) -> Exam {
        Exam { topic: self.lesson.topic.clone(), ..self.exam.clone() }
    }

    fn start(&mut self, Start { concepts, mock, code }: Start) -> Result<String, String> {
        if !self.exam.concepts.is_empty() {
            return Err("the exam has already started".into());
        }
        if !(1..=8).contains(&concepts.len()) {
            return Err("an exam has 1 to 8 concepts, usually 3".into());
        }
        let topics = self.lesson.state();
        let mut ids: Vec<String> = Vec::new();
        for name in &concepts {
            let (topic, concept) = self.lesson.find(&topics, name)?;
            if topic != self.lesson.topic {
                return Err(format!("\"{name}\" is in another topic"));
            }
            if ids.contains(&concept.id) {
                return Err(format!("\"{name}\" is there twice"));
            }
            ids.push(concept.id);
        }
        (self.exam.concepts, self.exam.mock, self.exam.code) = (ids, mock, code);
        Ok(format!("Started, with {} concepts. Now ask the first question.", concepts.len()))
    }

    fn ask(&mut self, a: Ask) -> Result<String, String> {
        if self.exam.finished {
            return Err("the exam is over".into());
        }
        if self.exam.concepts.is_empty() {
            return Err("start the exam first".into());
        }
        if self.exam.open.is_some() {
            return Err("a question is still open: record its result first. To hint or narrow it down, just write to the student".into());
        }
        if !(1..=4).contains(&a.level) {
            return Err("the level goes from 1 to 4".into());
        }
        let (_, concept) = self.lesson.find(&self.lesson.state(), &a.concept)?;
        if !self.exam.concepts.contains(&concept.id) {
            return Err(format!("\"{}\" isn't one of this exam's concepts: {}", a.concept, self.names(&self.exam.concepts)));
        }
        let last = self.exam.results.last().map(|r| &r.concept);
        if last != Some(&concept.id) && self.exam.results.iter().any(|r| r.concept == concept.id) {
            return Err(format!("\"{}\" is closed: the exam has moved on from it", a.concept));
        }
        let wanted = slug(&a.question);
        if self.asked().any(|q| slug(q) == wanted) {
            return Err("this question was already asked. Change the case, the numbers and the angle".into());
        }
        self.exam.open = Some(Question { concept: concept.id, level: a.level, question: a.question, solution: a.solution, exercise: None });
        self.just_asked = true;
        Ok("Kept. Now write the question to the student, with nothing of the solution.".into())
    }

    fn record(&mut self, r: Record) -> Result<String, String> {
        let Some(question) = self.exam.open.clone() else { return Err("no question is open".into()) };
        if self.just_asked {
            return Err("the student hasn't answered this question yet".into());
        }
        if r.verdict == Verdict::Correct && question.exercise.is_some() && !self.workshop.solved() {
            return Err("the student's code hasn't passed every test, so it isn't correct yet".into());
        }
        // A right result reached by luck shows nothing.
        let lucky = r.verdict == Verdict::Correct && r.reasoning != Reasoning::Sound;
        let verdict = if lucky { Verdict::Wrong } else { r.verdict };
        let note = match lucky {
            true => format!("Right result without sound reasoning. {}", r.note).trim().to_string(),
            false => r.note,
        };
        let name = self.names(std::slice::from_ref(&question.concept));
        let how = format!("{verdict:?}").to_lowercase();
        let help = if r.hints == 0 { String::new() } else { format!(", hints: {}", r.hints) };
        self.lesson.add(format!("{name}, level {}: {how}{help}", question.level), vec![Event::Answered {
            concept: question.concept.clone(), question: question.question, answer: r.answer, verdict, hints: r.hints, note, exam: true, wrapup: false,
        }]);
        if verdict == Verdict::Correct && question.level >= 3 {
            self.lesson.passed(&question.concept);
        }
        self.exam.results.push(Outcome { concept: question.concept, level: question.level, verdict });
        self.exam.open = None;
        let left = self.exam.concepts.len() - self.exam.reached();
        Ok(format!("Recorded as {how}. Concepts not asked about yet: {left}."))
    }

    fn finish(&mut self, Finish { stopped }: Finish) -> Result<String, String> {
        if self.exam.concepts.is_empty() || self.exam.finished {
            return Err("no exam is going on".into());
        }
        if !stopped {
            if self.exam.open.is_some() {
                return Err("a question is still open: record its result first".into());
            }
            let left: Vec<String> = self.exam.concepts.iter().filter(|c| !self.exam.results.iter().any(|r| r.concept == **c)).cloned().collect();
            if !left.is_empty() {
                return Err(format!("not asked about yet: {}", self.names(&left)));
            }
            if self.exam.code && !self.exam.coded {
                return Err("the student asked for code, and there was none. Ask a level 4 question on the last concept, with set_exercise".into());
            }
            // No use in going higher after a wrong answer.
            let went_well = self.exam.results.last().is_some_and(|r| r.verdict == Verdict::Correct);
            if went_well && self.exam.results.iter().all(|r| r.level < 4) {
                return Err("no question was at level 4 yet. Ask one on the last concept".into());
            }
        }
        (self.exam.open, self.exam.finished) = (None, true);
        Ok(format!("The exam is over. Results:\n{}\nNow write the debrief.", self.results()))
    }

    fn names(&self, ids: &[String]) -> String {
        let topics = self.lesson.state();
        let name = |id: &String| topics.iter().flat_map(|t| &t.concepts).find(|c| c.id == *id).map_or(id.clone(), |c| c.name.clone());
        ids.iter().map(name).collect::<Vec<_>>().join("; ")
    }

    fn results(&self) -> String {
        let line = |r: &Outcome| format!("- {}, level {}: {}\n", self.names(std::slice::from_ref(&r.concept)), r.level, format!("{:?}", r.verdict).to_lowercase());
        self.exam.results.iter().map(line).collect()
    }

    /// Every question already asked on this topic, the oldest first.
    fn asked(&self) -> impl Iterator<Item = &str> {
        let topic = format!("{}/", self.lesson.topic);
        self.lesson.entries().iter().filter_map(move |e| match &e.event {
            Event::Answered { concept, question, .. } if concept.starts_with(&topic) => Some(question.as_str()),
            Event::Question { topic, question, .. } if *topic == self.lesson.topic => Some(question.as_str()),
            _ => None,
        })
    }

    /// The topic's concepts, the ones to prefer first, and what was already asked.
    fn coverage(&self) -> String {
        let topics = self.lesson.state();
        let Some(topic) = topics.iter().find(|t| t.id == self.lesson.topic) else {
            return "No topic is open in this exam yet.".into();
        };
        let mut out = format!("Topic: {}\n\nConcepts, those this exam should prefer first:\n", topic.name);
        for c in order(topic) {
            let _ = write!(out, "- {}: {}, ", c.name, format!("{:?}", c.status).to_lowercase());
            let _ = match c.examined {
                0 => write!(out, "never examined"),
                n => write!(out, "examined {n} times"),
            };
            let _ = writeln!(out, "{}", if c.sources.is_empty() { String::new() } else { format!("; in {}", c.sources) });
        }
        let open: Vec<&str> = topic.misconceptions.iter().filter(|m| !m.resolved).map(|m| m.text.as_str()).collect();
        if !open.is_empty() {
            let _ = write!(out, "\nOpen misconceptions:\n- {}\n", open.join("\n- "));
        }
        let asked: Vec<&str> = self.asked().collect();
        if !asked.is_empty() {
            let latest = &asked[asked.len().saturating_sub(40)..];
            let _ = write!(out, "\nAlready asked, not to be reused, nor their cases and numbers:\n- {}\n", latest.join("\n- "));
        }
        out
    }

    /// The exam as it stands, for the tutor's instructions.
    pub fn context(&self) -> String {
        let exam = &self.exam;
        if exam.concepts.is_empty() {
            return format!("The exam hasn't started yet.\n\n{}", self.coverage());
        }
        if exam.finished {
            return format!("The exam is over: you may explain now, if the student asks. Results:\n{}\n{}", self.results(), self.workshop.context());
        }
        let mut out = format!(
            "The exam is going on. Never reveal anything of this section to the student.\n{}Concepts, in order: {}\n",
            if exam.mock { "It is a mock exam: no hints and no word on whether an answer is right, until the end.\n" } else { "" },
            self.names(&exam.concepts),
        );
        if !exam.results.is_empty() {
            let _ = write!(out, "Results so far:\n{}", self.results());
        }
        match &exam.open {
            None => out.push_str("No question is open.\n"),
            Some(q) => {
                let _ = write!(
                    out,
                    "\nThe open question, on {}, level {}:\n{}\n\nYour solution:\n{}\n",
                    self.names(std::slice::from_ref(&q.concept)), q.level, q.question, q.solution
                );
                if q.exercise.is_some() {
                    let _ = write!(out, "\n{}\n", self.workshop.context());
                }
            }
        }
        let _ = write!(out, "\n{}", self.coverage());
        out
    }
}

/// Weak first, then studied but never examined, then never examined, then the oldest.
fn order(topic: &Topic) -> Vec<&crate::learner::Concept> {
    let mut all: Vec<_> = topic.concepts.iter().filter(|c| !c.goal && !c.root).collect();
    all.sort_by_key(|c| {
        let group = match (c.status, c.examined) {
            (Status::Shaky, _) => 0,
            (Status::New, 0) => 2,
            (_, 0) => 1,
            _ => 3,
        };
        (group, if group == 3 { c.checked } else { None })
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::tests::{RIGHT, SET};

    const PLAN: &str = r#"{"topic":"Codes","goal":"Exam","concepts":[
        {"name":"Unary","part":"step","requires":[]},{"name":"Gamma","part":"step","requires":[]},{"name":"Gaps","part":"step","requires":[]},
        {"name":"Codes exam","part":"goal","requires":["Unary","Gamma","Gaps"]}]}"#;

    fn next(old: Examiner) -> Examiner {
        // As if saved with the reply, and opened again for the next one.
        let exam: Exam = serde_json::from_str(&serde_json::to_string(&old.state()).unwrap()).unwrap();
        let lesson = Lesson::new(Uuid::nil(), exam.topic.clone(), None, old.lesson.entries().to_vec());
        Examiner::new(exam, lesson, Workshop::new(old.workshop.exercise, old.workshop.attempt))
    }
    fn begin() -> Examiner {
        let mut e = Examiner::new(Exam::default(), Lesson::new(Uuid::nil(), String::new(), None, Vec::new()), Workshop::default());
        assert_eq!(e.run("save_plan", PLAN).text, "Saved.");
        e
    }
    fn ask(e: &mut Examiner, concept: &str, level: u8, question: &str) -> String {
        e.run("ask_question", &json!({ "concept": concept, "level": level, "question": question, "solution": "SECRET" }).to_string()).text
    }
    fn record(e: &mut Examiner, verdict: &str, reasoning: &str) -> String {
        e.run("record_result", &json!({ "answer": "a", "verdict": verdict, "reasoning": reasoning, "hints": 0 }).to_string()).text
    }

    #[test]
    fn one_question_at_a_time_until_all_are_done() {
        let mut e = begin();
        assert!(ask(&mut e, "Unary", 1, "q").contains("start the exam"));
        assert!(e.run("start_exam", r#"{"concepts":["Unary","Nope"]}"#).text.starts_with("Not done"));
        assert!(e.run("start_exam", r#"{"concepts":["Unary","unary"]}"#).text.contains("twice"));
        assert!(e.run("start_exam", r#"{"concepts":["Unary","Gamma"],"mock":false}"#).text.starts_with("Started"));
        assert!(ask(&mut e, "Gaps", 1, "q").contains("isn't one of"));
        assert!(ask(&mut e, "Unary", 2, "Write 5 in unary.").starts_with("Kept"));
        assert!(record(&mut e, "correct", "sound").contains("hasn't answered"));
        assert!(e.run("save_plan", PLAN).text.contains("already started"));

        let mut e = next(e);
        assert!(e.context().contains("SECRET") && e.context().contains("Write 5 in unary."));
        assert_eq!(e.exam.progress(), Progress { reached: 1, total: 2, finished: false });
        assert!(ask(&mut e, "Gamma", 1, "other").contains("still open"));
        assert!(e.run("finish_exam", r#"{"stopped":false}"#).text.contains("still open"));
        assert!(record(&mut e, "correct", "missing").contains("as wrong"), "a lucky result doesn't count");
        assert!(ask(&mut e, "Unary", 2, "write 5 in unary").contains("already asked"));
        assert!(e.run("finish_exam", r#"{"stopped":false}"#).text.contains("Gamma"));
        ask(&mut e, "Gamma", 3, "Decode 00101.");

        let mut e = next(e);
        record(&mut e, "correct", "sound");
        assert!(ask(&mut e, "Unary", 3, "back again").contains("closed"));
        assert!(e.run("finish_exam", r#"{"stopped":false}"#).text.contains("level 4"));
        ask(&mut e, "Gamma", 4, "Prove its length.");
        let mut e = next(e);
        record(&mut e, "correct", "sound");
        assert!(e.run("finish_exam", r#"{"stopped":false}"#).text.contains("Gamma, level 4: correct"));
        assert!(e.exam.finished && ask(&mut e, "Gamma", 4, "more").contains("over"));

        let topics = e.lesson.state();
        let of = |name: &str| topics[0].concepts.iter().find(|c| c.name == name).unwrap();
        assert_eq!((of("Unary").status, of("Gamma").status, of("Gamma").examined), (Status::Shaky, Status::Solid, 2));
        let names: Vec<&str> = order(&topics[0]).iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Unary", "Gaps", "Gamma"], "weak, never examined, solid");
    }

    #[test]
    fn code_counts_only_when_its_tests_pass() {
        let mut e = begin();
        e.run("start_exam", r#"{"concepts":["Gaps"],"code":true}"#);
        ask(&mut e, "Gaps", 4, "Work out the gaps by hand.");
        let mut e = next(e);
        record(&mut e, "wrong", "flawed");
        assert!(e.run("finish_exam", r#"{"stopped":false}"#).text.contains("asked for code"));
        assert!(e.run("set_exercise", SET).text.contains("ask_question"));
        ask(&mut e, "Gaps", 4, "Write gaps.");
        assert!(e.run("set_exercise", SET).text.starts_with("The editor"));
        let exercise = e.workshop.exercise.clone().unwrap();
        assert!(e.exam.waits_for(exercise.id));

        let mut e = next(e);
        e.workshop.attempt = Some(exercise.attempt("def gaps(xs): return [3, 2]").unwrap().0);
        assert!(e.context().contains("1 of 4 tests passed"), "{}", e.context());
        assert!(record(&mut e, "correct", "sound").contains("hasn't passed"));
        e.workshop.attempt = Some(exercise.attempt(RIGHT).unwrap().0);
        assert!(record(&mut e, "correct", "sound").contains("as correct"));
        assert!(!e.exam.waits_for(exercise.id));
    }

    #[test]
    fn the_student_can_stop() {
        let mut e = begin();
        e.run("start_exam", r#"{"concepts":["Unary","Gaps"]}"#);
        ask(&mut e, "Unary", 1, "q");
        let mut e = next(e);
        assert!(e.run("finish_exam", r#"{"stopped":true}"#).text.starts_with("The exam is over"));
        assert!(e.exam.finished && e.lesson.state()[0].concepts.iter().all(|c| c.examined == 0));
    }
}
