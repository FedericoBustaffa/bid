//! Coding exercises. The tutor writes them, the app runs the code and counts what passes.

use crate::{
    provider::{read_arguments, tool, ToolResult},
    sandbox,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Exercise {
    pub id: Uuid,
    pub title: String,
    pub function: String,
    pub starter: String,
    /// Never shown to the student by the app.
    solution: String,
    cases: Vec<Case>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Case {
    /// As written in a call: `[1, 2], 3`.
    args: String,
    /// What the solution returned, not what the tutor said it would.
    expected: Value,
    shown: String,
    hidden: bool,
}

/// The student's code as it was sent, and how it did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub exercise: Uuid,
    pub passed: usize,
    pub total: usize,
    /// For the tutor, with the hidden tests too.
    failures: String,
}

/// What the student sees of an exercise.
#[derive(Clone, Debug, Serialize)]
pub struct Shown {
    pub id: Uuid,
    pub title: String,
    pub starter: String,
    pub examples: Vec<Example>,
    pub hidden: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Example {
    pub call: String,
    pub expected: String,
}

/// How some code did, test by test.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    /// The code didn't even load.
    pub error: Option<String>,
    pub printed: String,
    pub results: Vec<Checked>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    pub call: String,
    pub expected: String,
    /// What it returned, or the error.
    pub got: String,
    pub printed: String,
    pub passed: bool,
    pub hidden: bool,
}

/// What the harness says of one call.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Returned {
    value: Value,
    shown: String,
    error: Option<String>,
    printed: String,
}

/// Runs a function on each group of arguments. The first result is about loading the code.
fn call(code: &str, function: &str, args: &[&str]) -> Result<(Returned, Vec<Returned>), String> {
    let mark = Uuid::new_v4().to_string();
    let output = sandbox::run(&json!({ "code": code, "function": function, "args": args, "mark": mark }).to_string())?;
    let mut all = output.stdout.lines().filter_map(|l| serde_json::from_str::<Returned>(l.strip_prefix(&mark)?).ok());
    let why = if output.too_slow { "Too slow: stopped" } else { "The program stopped, perhaps for using too much memory" };
    let stopped = || Returned { error: Some(why.into()), ..Default::default() };
    let loaded = all.next().unwrap_or_else(stopped);
    let mut results: Vec<Returned> = all.take(args.len()).collect();
    results.resize_with(args.len(), stopped);
    Ok((loaded, results))
}

/// Equal, with some room for rounding between numbers.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x == y {
                return true;
            }
            if x.is_i64() && y.is_i64() {
                return false;
            }
            let (x, y) = (x.as_f64().unwrap_or(f64::NAN), y.as_f64().unwrap_or(f64::NAN));
            (x - y).abs() <= 1e-9 + 1e-6 * x.abs().max(y.abs())
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

impl Exercise {
    pub fn shown(&self) -> Shown {
        let examples = self.cases.iter().filter(|c| !c.hidden);
        Shown {
            id: self.id,
            title: self.title.clone(),
            starter: self.starter.clone(),
            hidden: self.cases.iter().filter(|c| c.hidden).count(),
            examples: examples.map(|c| Example { call: self.written(c), expected: c.shown.clone() }).collect(),
        }
    }

    fn written(&self, case: &Case) -> String {
        format!("{}({})", self.function, case.args)
    }

    /// Runs the student's code on the examples, or on every test.
    pub fn check(&self, code: &str, all: bool) -> Result<Report, String> {
        let cases: Vec<&Case> = self.cases.iter().filter(|c| all || !c.hidden).collect();
        let args: Vec<&str> = cases.iter().map(|c| c.args.as_str()).collect();
        let (loaded, results) = call(code, &self.function, &args)?;
        let check = |(case, r): (&&Case, Returned)| Checked {
            call: self.written(case),
            expected: case.shown.clone(),
            passed: loaded.error.is_none() && r.error.is_none() && same(&case.expected, &r.value),
            got: r.error.unwrap_or(r.shown),
            printed: r.printed,
            hidden: case.hidden,
        };
        let results = cases.iter().zip(results).map(check).collect();
        Ok(Report { error: loaded.error, printed: loaded.printed, results })
    }

    /// Runs the code on every test, for good.
    pub fn attempt(&self, code: &str) -> Result<(Attempt, Report), String> {
        let report = self.check(code, true)?;
        let mut failures = report.error.clone().unwrap_or_default();
        for r in report.results.iter().filter(|r| !r.passed && report.error.is_none()) {
            let _ = writeln!(failures, "- {}{}: expected {}, got {}", r.call, if r.hidden { " (hidden from the student)" } else { "" }, r.expected, r.got);
        }
        let passed = report.results.iter().filter(|r| r.passed).count();
        Ok((Attempt { exercise: self.id, passed, total: report.results.len(), failures }, report))
    }
}

/// The message that carries the student's code.
pub fn message(comment: &str, code: &str, attempt: &Attempt, show_score: bool) -> String {
    let mut fence = String::from("```");
    while code.contains(&fence) {
        fence.push('`');
    }
    let mut out = format!("{comment}\n\n{fence}python\n{}\n{fence}", code.trim_end());
    if show_score {
        let _ = write!(out, "\n\nTests: {} of {} passed.", attempt.passed, attempt.total);
    }
    out.trim().into()
}

/// The coding side of a session.
#[derive(Default)]
pub struct Workshop {
    /// The last exercise, and the last time the student sent code for it.
    pub exercise: Option<Exercise>,
    pub attempt: Option<Attempt>,
    /// The exercise was set by this reply.
    pub new: bool,
}

#[derive(Deserialize)]
struct Script {
    code: String,
}

#[derive(Deserialize)]
struct Set {
    title: String,
    function: String,
    starter: String,
    solution: String,
    examples: Vec<String>,
    #[serde(default)]
    hidden: Vec<String>,
}

impl Workshop {
    pub fn new(exercise: Option<Exercise>, attempt: Option<Attempt>) -> Self {
        let attempt = attempt.filter(|a| exercise.as_ref().is_some_and(|e| e.id == a.exercise));
        Self { exercise, attempt, new: false }
    }

    pub fn solved(&self) -> bool {
        self.attempt.as_ref().is_some_and(|a| a.passed == a.total)
    }

    pub fn tools() -> Vec<Value> {
        let text = |about: &str| json!({ "type": "string", "description": about });
        let calls = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
        vec![
            tool("run_python", "Run Python yourself and see what it prints, to check a calculation or an answer before relying on it. The student doesn't see it. numpy may be available; there are no files and no network.",
                json!({ "code": text("A whole program that prints what you need") }), &["code"]),
            tool("set_exercise", "Give the student a coding exercise: an editor opens below your reply, and the app runs their code on the tests. Your solution is run to work out the expected results. Describe the task in your reply; the student never sees the solution.",
                json!({
                    "title": text("A short title"),
                    "function": text("The name of the function to write"),
                    "starter": text("What the editor starts with: imports, the signature, a docstring and a body of just `pass`. No part of the solution"),
                    "solution": text("A complete, correct solution. The function returns its result"),
                    "examples": calls("1 to 4 tests the student sees, each just the arguments of a call, such as `[3, 1, 2], 2`"),
                    "hidden": calls("3 to 12 tests the student doesn't see, written the same way: edge cases and larger inputs"),
                }), &["title", "function", "starter", "solution", "examples", "hidden"]),
        ]
    }

    /// Runs a tool and says what to tell the model. None if it isn't one of these.
    pub fn run(&mut self, tool: &str, arguments: &str) -> Option<ToolResult> {
        let result = match tool {
            "run_python" => read_arguments(arguments).and_then(|Script { code }| {
                let output = sandbox::run(&json!({ "code": code }).to_string())?;
                let mut out: String = output.stdout.chars().take(8000).collect();
                if !output.stderr.is_empty() {
                    let _ = write!(out, "\n{}", output.stderr.trim());
                }
                if output.too_slow {
                    out.push_str("\nToo slow: stopped");
                }
                if output.too_big {
                    out.push_str("\nStopped for using too much memory");
                }
                Ok(if out.trim().is_empty() { "It printed nothing.".into() } else { out })
            }),
            "set_exercise" => read_arguments(arguments).and_then(|a| self.set(a)),
            _ => return None,
        };
        Some(result.unwrap_or_else(|e| format!("Not done: {e}")).into())
    }

    fn set(&mut self, set: Set) -> Result<String, String> {
        if set.examples.is_empty() || set.examples.len() + set.hidden.len() < 3 {
            return Err("give at least one example and three tests in all".into());
        }
        if set.examples.len() + set.hidden.len() > 20 {
            return Err("at most 20 tests in all".into());
        }
        // Some models write the whole call.
        let bare = |args: &String| {
            let inside = args.trim().strip_prefix(&set.function).and_then(|a| a.trim_start().strip_prefix('(')?.strip_suffix(')'));
            inside.unwrap_or(args.trim()).to_string()
        };
        let args: Vec<String> = set.examples.iter().chain(&set.hidden).map(bare).collect();
        let written: Vec<&str> = args.iter().map(String::as_str).collect();
        let (loaded, results) = call(&set.solution, &set.function, &written)?;
        if let Some(error) = loaded.error {
            return Err(format!("your solution doesn't run:\n{error}"));
        }
        let mut cases: Vec<Case> = Vec::new();
        for (i, (args, r)) in args.iter().zip(results).enumerate() {
            if let Some(error) = r.error {
                return Err(format!("your solution fails on `{args}`:\n{error}"));
            }
            if r.value.is_null() {
                return Err(format!("your solution returns None on `{args}`. The function must return its result"));
            }
            cases.push(Case { args: args.clone(), expected: r.value, shown: r.shown, hidden: i >= set.examples.len() });
        }
        if cases.iter().all(|c| same(&c.expected, &cases[0].expected)) {
            return Err("every test expects the same result, so a constant would pass. Vary them".into());
        }
        let exercise = Exercise { id: Uuid::now_v7(), title: set.title, function: set.function, starter: set.starter, solution: set.solution, cases };
        let start = exercise.check(&exercise.starter, true)?;
        if let Some(error) = start.error {
            return Err(format!("the starter code doesn't run:\n{error}"));
        }
        if start.results.iter().all(|r| r.passed) {
            return Err("the starter code already passes every test, so it gives the solution away".into());
        }
        let expected: Vec<String> = exercise.cases.iter().map(|c| format!("- {} = {}", exercise.written(c), c.shown)).collect();
        (self.exercise, self.attempt, self.new) = (Some(exercise), None, true);
        Ok(format!("The editor will open below your reply. Expected results, from your solution:\n{}", expected.join("\n")))
    }

    /// The exercise as it stands, for the tutor's instructions.
    pub fn context(&self) -> String {
        let Some(e) = &self.exercise else { return "No coding exercise has been set in this session.".into() };
        let mut out = format!("The last coding exercise: {}. Your solution, which the student hasn't seen:\n\n{}\n\n", e.title, e.solution);
        match &self.attempt {
            None => out.push_str("The student hasn't sent any code for it yet."),
            Some(a) => {
                let _ = write!(out, "The app ran the student's last code: {} of {} tests passed.\n{}", a.passed, a.total, a.failures);
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SET: &str = r#"{"title":"Gaps","function":"gaps","starter":"def gaps(xs):\n    pass","solution":"def gaps(xs):\n    return [b - a for a, b in zip(xs, xs[1:])]",
        "examples":["[1, 4, 6]"],"hidden":["[5]","gaps([2, 2])","[0, 10**20]"]}"#;
    pub(crate) const RIGHT: &str = "def gaps(xs):\n    return tuple(xs[i+1]-xs[i] for i in range(len(xs)-1))";

    fn python(code: &str) -> String {
        let task = json!({ "code": code }).to_string();
        Workshop::default().run("run_python", &task).unwrap().text
    }

    #[test]
    fn code_reaches_nothing_outside() {
        assert_eq!(python("print(6 * 7)").trim(), "42");
        // WSL sees the disks of Windows under `/mnt`.
        let inside = |path: &std::path::Path| match path.to_str().unwrap().split_once(":\\") {
            Some((disk, rest)) => format!("/mnt/{}/{}", disk.to_lowercase(), rest.replace('\\', "/")),
            None => path.to_str().unwrap().to_string(),
        };
        let home = inside(std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap().as_ref());
        let secret = tempfile::NamedTempFile::new().unwrap();
        let (etc, shared) = if cfg!(target_os = "macos") { ("/etc/master.passwd", "/private/tmp/x") } else { ("/etc/passwd", "/dev/shm/x") };
        let out = python(&format!(
            r#"
import os, socket
def tries(name, f):
    try: f(); print(name, "OPEN")
    except OSError: print(name, "closed")
tries("home", lambda: os.listdir({home:?}))
tries("file", lambda: open({:?}))
tries("etc", lambda: open({etc:?}))
tries("write", lambda: open("/usr/x", "w"))
tries("shared", lambda: open({shared:?}, "w"))
tries("network", lambda: socket.create_connection(("1.1.1.1", 53), 2))
tries("tmp", lambda: open(os.environ["HOME"] + "/x", "w"))
print(sorted(os.environ))
if os.path.exists("/proc"): print("processes", len([p for p in os.listdir("/proc") if p.isdigit()]))
"#,
            inside(secret.path())
        ));
        assert_eq!(out.matches("closed").count(), 6, "{out}");
        assert!(out.contains("tmp OPEN") && !out.contains("KEY"), "{out}");
        let processes = out.lines().find_map(|l| l.strip_prefix("processes ")?.parse::<usize>().ok());
        assert!(processes.is_some_and(|n| n < 5) || cfg!(target_os = "macos"), "{out}");
    }

    #[test]
    fn code_can_not_take_over_the_computer() {
        std::thread::scope(|s| {
            s.spawn(|| assert!(python("while True: pass").contains("slow")));
            s.spawn(|| assert!(python("while True: print('x' * 1000)").len() < 9000));
            s.spawn(|| assert!(python("x = b'x' * 10**10").to_lowercase().contains("memory")));
            s.spawn(|| {
                let out = python("import os\nn = 0\ntry:\n  while n < 100:\n    if os.fork() == 0: import time; time.sleep(1); os._exit(0)\n    n += 1\nexcept OSError: pass\nprint('made', n)");
                let made: usize = out.trim().strip_prefix("made ").unwrap().parse().unwrap();
                assert!(made < 10, "{out}");
            });
        });
    }

    #[test]
    fn the_app_counts_what_passes() {
        let mut w = Workshop::default();
        let said = w.run("set_exercise", SET).unwrap().text;
        assert!(said.contains("gaps([1, 4, 6]) = [3, 2]") && said.contains("gaps([2, 2]) = [0]"), "{said}");
        let e = w.exercise.clone().unwrap();
        let shown = serde_json::to_string(&e.shown()).unwrap();
        assert!(!shown.contains("zip") && !shown.contains("[5]") && e.shown().hidden == 3, "{shown}");

        let (attempt, _) = e.attempt(RIGHT).unwrap();
        assert_eq!((attempt.passed, attempt.total), (4, 4), "{}", attempt.failures);
        // Printing, even something like a result, changes nothing.
        let (attempt, report) = e.attempt("def gaps(xs):\n    print('{\"value\": [3, 2]}')\n    return [3, 2] if len(xs) == 3 else xs[9]").unwrap();
        assert_eq!((attempt.passed, attempt.total), (1, 4));
        assert!(report.results[1].got.contains("line 3") && report.results[1].got.contains("IndexError"), "{:?}", report.results[1]);
        assert!(attempt.failures.contains("hidden from the student"));
        assert!(!message("", "x", &attempt, true).contains("expected"));

        let report = e.check("def gaps(xs)\n  pass", false).unwrap();
        assert!(report.error.unwrap().contains("SyntaxError") && report.results.len() == 1 && !report.results[0].passed);
        let (attempt, _) = e.attempt("def gaps(xs):\n    while len(xs) == 1: pass\n    return [b-a for a,b in zip(xs,xs[1:])]").unwrap();
        assert_eq!(attempt.passed, 3, "one slow test doesn't stop the others");
        assert_eq!(e.attempt("import os\ndef gaps(xs): os._exit(0)").unwrap().0.passed, 0);
    }

    #[test]
    fn a_bad_exercise_is_refused() {
        for (from, to, why) in [
            ("zip(xs, xs[1:])", "zip(xs, ys)", "fails on"),
            ("return [b", "[b", "returns None"),
            ("def gaps(xs):\\n    pass", "def gaps(xs):", "starter code doesn't run"),
            ("def gaps(xs):\\n    pass", "def gaps(xs):\\n    return [b - a for a, b in zip(xs, xs[1:])]", "gives the solution away"),
            ("[1, 4, 6]", "[7]", ""),
            ("\"[5]\",\"gaps([2, 2])\",\"[0, 10**20]\"", "", "at least"),
        ] {
            let mut w = Workshop::default();
            let changed = SET.replace(from, to);
            assert_ne!(changed, SET, "{from}");
            let said = w.run("set_exercise", &changed).unwrap().text;
            assert_eq!(said.starts_with("Not done") && said.contains(why), !why.is_empty(), "{why}: {said}");
        }
    }

    #[test]
    fn numbers_may_differ_by_rounding() {
        assert!(same(&json!([0.1 + 0.2, 1]), &json!([0.3, 1.0])));
        assert!(!same(&json!(1000001), &json!(1000000)));
        assert!(!same(&json!(true), &json!(1)));
        assert!(!same(&json!([1]), &json!([1, 2])));
    }
}
