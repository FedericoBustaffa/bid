//! Figures, animations and small demos: pages the tutor writes, tried out before the student sees them.

use crate::provider::{read_arguments, tool, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use uuid::Uuid;

const RULES: &str = include_str!("visual.md");
/// Kept in the session and synced, so it must stay small.
const LONGEST: usize = 60_000;
/// How many broken visuals one reply may try, so that enough rounds are left to answer in words.
const TRIES: usize = 4;
/// Where the window finds the empty page that visuals run in.
pub const SCHEME: &str = "visual";

/// The page visuals are written into, by the window, once it says it is ready. It can run its
/// own scripts but load nothing, and as a sandboxed page it can't reach the app around it.
pub const FRAME: &str = "<!doctype html><script>\
    addEventListener('message', (e) => { if (e.source !== parent) return; document.open(); document.write(e.data); document.close(); }, { once: true });\
    parent.postMessage({ visual: 'ready' }, '*');\
    </script>";
pub const FRAME_POLICY: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visual {
    pub id: Uuid,
    pub title: String,
    /// SVG, or HTML with its styles and scripts.
    pub code: String,
}

/// What went wrong when the window tried a visual out.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Trial {
    /// It doesn't work.
    pub errors: Vec<String>,
    /// It works, but doesn't look right.
    pub flaws: Vec<String>,
}

#[derive(Deserialize)]
struct Show {
    title: String,
    code: String,
}

/// The visuals of one reply.
pub struct Easel<'a> {
    pub made: Vec<Visual>,
    /// The last one the student has.
    last: Option<Visual>,
    /// Tries one out in the window. None if it couldn't.
    test: Box<dyn FnMut(&Visual) -> Option<Trial> + Send + 'a>,
    /// It was already sent back for its looks once.
    sent_back: bool,
    broken: usize,
}

impl<'a> Easel<'a> {
    pub fn new(last: Option<Visual>, test: impl FnMut(&Visual) -> Option<Trial> + Send + 'a) -> Self {
        Self { made: Vec::new(), last, test: Box::new(test), sent_back: false, broken: 0 }
    }

    /// Another job, with as many tries as the first.
    pub fn start_again(&mut self) {
        (self.broken, self.sent_back) = (0, false);
    }

    pub fn tools() -> Vec<Value> {
        vec![tool(
            "show_visual",
            "Show a figure, an animation or an interactive demo, in a panel next to the chat.",
            json!({
                "title": { "type": "string", "description": "A short title" },
                "code": { "type": "string", "description": "Either one <svg> element, or HTML with inline <style> and <script>. Complete, without external files" },
            }),
            &["title", "code"],
        )]
    }

    /// Runs the tool and says what to tell the model. None if it isn't this one.
    pub fn run(&mut self, tool: &str, arguments: &str) -> Option<ToolResult> {
        (tool == "show_visual").then(|| read_arguments(arguments).and_then(|a| self.show(a)).unwrap_or_else(|e| format!("Not shown: {e}")).into())
    }

    fn show(&mut self, Show { title, code }: Show) -> Result<String, String> {
        if self.broken >= TRIES {
            return Err("too many tries didn't work. Don't try again in this reply: explain it in words, and say that the visual didn't work".into());
        }
        // Some models wrap it like code in a message.
        let code = code.trim();
        let code = code.strip_prefix("```").and_then(|c| c.split_once('\n')?.1.strip_suffix("```")).unwrap_or(code).trim();
        if code.is_empty() {
            return Err("there is no code".into());
        }
        if code.len() > LONGEST {
            return Err(format!("the code is too long: at most {LONGEST} bytes. Make it simpler"));
        }
        let visual = Visual { id: Uuid::now_v7(), title: title.trim().into(), code: code.into() };
        let Some(trial) = (self.test)(&visual) else {
            self.made.push(visual);
            return Ok("Shown, but it couldn't be tried out first.".into());
        };
        let list = |all: &[String]| all.iter().take(8).map(|p| format!("\n- {p}")).collect::<String>();
        if !trial.errors.is_empty() {
            self.broken += 1;
            return Err(format!("it was tried out and doesn't work. Fix it and call the tool again:{}", list(&trial.errors)));
        }
        if !trial.flaws.is_empty() && !std::mem::replace(&mut self.sent_back, true) {
            return Err(format!("it works but doesn't look right. Fix it and call the tool again:{}", list(&trial.flaws)));
        }
        self.sent_back = false;
        self.made.push(visual);
        Ok("Shown in the panel. In your reply, say in a sentence what to look at or try.".into())
    }

    /// How to make visuals, and the last one, for the tutor's instructions.
    pub fn context(&self) -> String {
        let mut out = RULES.to_string();
        if let Some(Visual { title, code, .. }) = self.made.last().or(self.last.as_ref()) {
            let _ = write!(out, "\nThe last visual the student has, \"{title}\". To change it, call the tool with the whole new code:\n\n{code}\n");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(easel: &mut Easel, code: &str) -> String {
        easel.run("show_visual", &json!({ "title": "T", "code": code }).to_string()).unwrap().text
    }

    #[test]
    fn a_visual_must_work_to_be_shown() {
        let mut easel = Easel::new(None, |v: &Visual| {
            let has = |what: &str| if v.code.contains(what) { vec![what.to_string()] } else { Vec::new() };
            Some(Trial { errors: has("broken"), flaws: has("ugly") })
        });
        assert!(easel.run("other", "{}").is_none());
        for _ in 0..3 {
            assert!(show(&mut easel, "broken").contains("doesn't work"));
        }
        assert!(show(&mut easel, "ugly").contains("doesn't look right"));
        assert!(easel.made.is_empty());
        assert!(show(&mut easel, "ugly").starts_with("Shown"), "looks are sent back only once");
        assert!(show(&mut easel, "```html\n<b>x</b>\n```").starts_with("Shown"));
        assert_eq!(easel.made[1].code, "<b>x</b>");
        assert!(show(&mut easel, &"x".repeat(LONGEST + 1)).contains("too long"));
        assert!(show(&mut easel, " ").contains("no code"));
        assert!(show(&mut easel, "broken").contains("doesn't work"));
        assert!(show(&mut easel, "fine").contains("in words"), "gives up in time to answer");
    }

    #[test]
    fn the_last_one_can_be_changed() {
        let last = Visual { id: Uuid::nil(), title: "Old".into(), code: "<svg/>".into() };
        let mut easel = Easel::new(Some(last), |_: &Visual| None);
        assert!(easel.context().contains("\"Old\"") && easel.context().contains("<svg/>"));
        assert!(show(&mut easel, "x").contains("couldn't be tried"));
    }
}
