//! Claude Code. The app runs the person's own `claude` program, unchanged and already signed
//! in, in its non-interactive mode (`claude -p`), and shows what it writes. It never looks at
//! the sign-in. The tutor's tools reach it through a small MCP server on this computer.
//!
//! `claude` is a coding agent, so its built-in tools are turned off, along with the person's
//! hooks, skills, MCP servers, memory and `CLAUDE.md` files. It works in an empty folder and
//! saves no session.

use crate::{
    antigravity::{mcp_tools, serve, transcript, Call, Folder, Writing, CALLS, PATIENCE, SERVER},
    config::{read_json, write_json},
    provider::{Model, Provider, Reply, Tools},
    session::Message,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

/// Names that `claude --model` takes for the newest model of each family.
const MODELS: [(&str, &str); 4] = [("sonnet", "Sonnet"), ("opus", "Opus"), ("haiku", "Haiku"), ("fable", "Fable")];
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Whether to use Claude Code on this device, and where its program is. Never synced.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub enabled: bool,
    /// Empty to look for it.
    pub path: String,
}

impl Setup {
    pub fn load(local: &Path) -> io::Result<Self> {
        Ok(read_json(&local.join("claude-code.json"))?.unwrap_or_default())
    }

    pub fn save(&self, local: &Path) -> io::Result<()> {
        write_json(&local.join("claude-code.json"), self)
    }

    /// The program to run: the one chosen, or else the first `claude` found.
    pub fn program(&self) -> Option<PathBuf> {
        if !self.path.is_empty() {
            return Some(PathBuf::from(&self.path)).filter(|p| p.is_file());
        }
        let name = if cfg!(windows) { "claude.exe" } else { "claude" };
        // Started from a menu, the app may not have the folders a terminal adds.
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let mut usual: Vec<PathBuf> = home.map(|h| Path::new(&h).join(".local/bin")).into_iter().collect();
        if cfg!(windows) {
            // Installed with npm, what is on the PATH is a script around this program.
            usual.extend(std::env::var_os("APPDATA").map(|a| Path::new(&a).join("npm/node_modules/@anthropic-ai/claude-code/bin")));
        } else {
            usual.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        let paths = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&paths).chain(usual).map(|dir| dir.join(name)).find(|p| p.is_file())
    }
}

/// Claude Code has no command that lists models, so these are the names it takes.
pub(crate) fn models() -> Vec<Model> {
    let model = |(id, name): (&str, &str)| Model {
        provider: Provider::ClaudeCode,
        id: id.into(),
        name: name.into(),
        price: None,   // told with each reply, when there is one
        context: None, // the same
        efforts: EFFORTS.map(Into::into).into(),
        default_effort: None,
        tools: true,
        vision: true,
    };
    MODELS.map(model).into()
}

/// The chat so far as one message of `--input-format stream-json`, since each reply starts
/// `claude` anew.
fn prompt(history: &[Message]) -> Value {
    let picture = |url: &String| {
        let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
        Some(json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }))
    };
    let pictures: Vec<Value> = history.iter().flat_map(|m| &m.pictures).filter_map(picture).collect();
    let mut text = transcript(history, !pictures.is_empty());
    // Or it would be taken as one of Claude Code's own commands.
    if text.starts_with('/') {
        text.insert_str(0, "The student wrote:\n");
    }
    let mut content = vec![json!({ "type": "text", "text": text })];
    content.extend(pictures);
    json!({ "type": "user", "message": { "role": "user", "content": content }, "parent_tool_use_id": null })
}

/// What has been read of the program's output.
#[derive(Default)]
struct Output {
    writing: Writing,
    /// Which of the model's messages is arriving.
    message: String,
    /// The full name of the model, told at the start.
    model: String,
    /// Paid per use, with an API key, and not by a plan.
    paid: bool,
}

/// Input tokens of a request, with what was read from and written to the cache.
fn input_tokens(usage: &Value) -> u64 {
    ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"].iter().filter_map(|k| usage[k].as_u64()).sum()
}

impl Output {
    /// Reads one line. `ours` are the only tools it may have. `Some` once the reply has ended.
    fn read(&mut self, line: &Value, ours: &[String], reply: &mut Reply) -> Option<Result<(), String>> {
        // What a subagent says isn't the reply. There is no way to start one, but still.
        if !line["parent_tool_use_id"].is_null() {
            return None;
        }
        match line["type"].as_str().unwrap_or_default() {
            "system" if line["subtype"] == "init" => {
                self.model = line["model"].as_str().unwrap_or_default().into();
                self.paid = line["apiKeySource"].as_str().is_some_and(|source| source != "none");
                let given: Vec<&str> = line["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if let Some(other) = given.iter().find(|name| !ours.iter().any(|o| o == *name)) {
                    return Some(Err(format!("Claude Code offered the model a tool that isn't the tutor's ({other}), so it was stopped")));
                }
                if given.len() < ours.len() {
                    return Some(Err("The tutor's tools did not reach Claude Code. Your organization's settings may not allow them.".into()));
                }
            }
            "stream_event" => {
                let event = &line["event"];
                match event["type"].as_str().unwrap_or_default() {
                    "message_start" => self.message = event["message"]["id"].as_str().unwrap_or_default().into(),
                    "content_block_start" if event["content_block"]["type"] == "tool_use" => self.writing.used_tool = true,
                    "content_block_delta" if event["delta"]["type"] == "text_delta" => {
                        let piece = event["delta"]["text"].as_str().unwrap_or_default();
                        self.writing.add(&mut reply.text, &self.message, piece);
                    }
                    // Counted as it goes, for a reply that is stopped or fails.
                    "message_delta" if event["usage"].is_object() => {
                        let (input, output) = (input_tokens(&event["usage"]), event["usage"]["output_tokens"].as_u64().unwrap_or(0));
                        let usage = reply.usage.get_or_insert_default();
                        usage.prompt_tokens += input;
                        usage.completion_tokens += output;
                        usage.context = input + output;
                    }
                    _ => {}
                }
            }
            "result" => return Some(self.end(line, reply)),
            _ => {}
        }
        None
    }

    /// The last line, with the totals.
    fn end(&self, line: &Value, reply: &mut Reply) -> Result<(), String> {
        if line["usage"].is_object() && input_tokens(&line["usage"]) > 0 {
            let usage = reply.usage.get_or_insert_default();
            usage.prompt_tokens = input_tokens(&line["usage"]);
            usage.completion_tokens = line["usage"]["output_tokens"].as_u64().unwrap_or(0);
        }
        if let Some(usage) = reply.usage.as_mut() {
            usage.limit = line["modelUsage"][&self.model]["contextWindow"].as_u64().unwrap_or(0);
            usage.cost = line["total_cost_usd"].as_f64().filter(|_| self.paid);
        }
        let said = line["result"].as_str().unwrap_or_default();
        if line["is_error"] == true || line["subtype"] != "success" {
            return Err(explain(if said.is_empty() { line["subtype"].as_str().unwrap_or("no details given") } else { said }));
        }
        match line["stop_reason"].as_str() {
            Some("max_tokens") => Err("The reply reached the model's length limit".into()),
            Some("refusal") => Err("Claude Code declined to answer this".into()),
            _ if reply.text.is_empty() => Err("The model sent an empty reply".into()),
            _ => Ok(()),
        }
    }
}

fn explain(problem: &str) -> String {
    let lower = problem.to_lowercase();
    if lower.contains("/login") || lower.contains("not logged in") || lower.contains("authentication") {
        return format!("Claude Code is not signed in ({problem}). Run `claude` in a terminal and sign in.");
    }
    format!("Claude Code error: {problem}")
}

/// How `claude` is started. `run` holds the files it is given.
fn command(program: &str, run: &Path, model: &str, effort: Option<&str>, ours: &[String]) -> Command {
    let mut command = Command::new(program);
    command.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
    command.args(["--no-session-persistence", "--model", model]);
    if let Some(effort) = effort {
        command.args(["--effort", effort]);
    }
    command.arg("--system-prompt-file").arg(run.join("system.md"));
    // No built-in tools, no MCP servers but ours, and nothing runs unless named here.
    command.args(["--tools", "", "--strict-mcp-config", "--permission-mode", "dontAsk", "--disable-slash-commands"]);
    if !ours.is_empty() {
        command.arg("--mcp-config").arg(run.join("mcp.json"));
        command.arg("--allowedTools").arg(ours.join(","));
    }
    // The person's own settings stay, since how they sign in may be there. Their hooks don't run.
    command.args(["--setting-sources", "user", "--settings", r#"{"disableAllHooks":true}"#]);
    command.env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1").env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
    // All the tools at once, and room for the pages that they give.
    command.env("ENABLE_TOOL_SEARCH", "false").env("MAX_MCP_OUTPUT_TOKENS", "200000");
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // no console window
    command
}

/// Writes the reply to the last message of `history` into `reply`. `base` holds the
/// folders of the replies on their way.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn chat(
    program: &str,
    base: &Path,
    model: &str,
    effort: Option<&str>,
    system: &str,
    history: &[Message],
    mut tools: Option<Tools<'_>>,
    on_text: &mut impl FnMut(&str),
    reply: &mut Reply,
) -> Result<(), String> {
    let run = Folder(base.join(uuid::Uuid::new_v4().to_string()));
    // The same empty folder each time, since Claude Code keeps a note of the folders it was in.
    let work = base.join("work");
    for dir in [&run.0, &work] {
        fs::create_dir_all(dir).map_err(|e| format!("Can't make a folder for Claude Code: {e}"))?;
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    let (sender, mut calls) = mpsc::channel::<Call>(8);
    let list = tools.as_ref().map(|t| t.list.clone()).unwrap_or_default();
    let ours: Vec<String> = mcp_tools(&list).iter().filter_map(|t| t["name"].as_str().map(|n| format!("mcp__{SERVER}__{n}"))).collect();
    // Files and not arguments: they can be long, and the token stays out of the process list.
    let write = |name: &str, content: String| fs::write(run.0.join(name), content).map_err(|e| format!("Can't write a file for Claude Code: {e}"));
    write("system.md", system.into())?;
    let mut server = None;
    if !ours.is_empty() {
        let (url, task) = serve(list, token.clone(), sender.clone()).await?;
        let config = json!({ "mcpServers": { SERVER: { "type": "http", "url": url, "headers": { "Authorization": format!("Bearer {token}") } } } });
        write("mcp.json", config.to_string())?;
        server = Some(task);
    }
    let errors = fs::File::create(run.0.join("errors.txt")).map_err(|e| format!("Can't write a file for Claude Code: {e}"))?;

    let mut process = command(program, &run.0, model, effort, &ours)
        .current_dir(&work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(errors)
        .spawn()
        .map_err(|e| format!("Claude Code could not be started: {e}"))?;
    let mut stdin = process.stdin.take().expect("piped");
    let question = format!("{}\n", prompt(history));
    // Beside the reading, so that a long question can't block both ways.
    let asking = tokio::spawn(async move { stdin.write_all(question.as_bytes()).await });
    let mut lines = BufReader::new(process.stdout.take().expect("piped")).lines();

    let (mut output, mut used) = (Output::default(), 0);
    let result = loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else {
                    let said = fs::read_to_string(run.0.join("errors.txt")).unwrap_or_default();
                    let said = said.trim();
                    break Err(if said.is_empty() { "Claude Code stopped unexpectedly".into() } else { explain(said) });
                };
                let Ok(line) = serde_json::from_str::<Value>(&line) else { continue };
                let before = reply.text.clone();
                let ended = output.read(&line, &ours, reply);
                if reply.text != before {
                    on_text(&reply.text);
                }
                if let Some(result) = ended {
                    break result;
                }
            }
            Some(call) = calls.recv() => {
                used += 1;
                let mut result = match tools.as_mut() {
                    Some(tools) if used <= CALLS => (tools.run)(&call.name, &call.arguments),
                    _ => "No more tools can be used. Write your reply.".to_string().into(),
                };
                if !reply.text.is_empty() {
                    result.text += "\n\nOnce you are done with the tools, write your whole reply to the student, who won't see what you wrote before using them.";
                }
                let _ = call.answer.send(result);
            }
            _ = tokio::time::sleep(PATIENCE) => break Err("Claude Code took too long to answer".into()),
        }
    };
    drop(server);
    asking.abort();
    // Let it close its files, so that the folder can be removed.
    if tokio::time::timeout(Duration::from_secs(5), process.wait()).await.is_err() {
        let _ = process.kill().await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Role;

    #[test]
    fn only_the_tutors_tools_are_offered() {
        let ours = ["mcp__tutor__record_answer".to_string()];
        let init = |tools: Value| Output::default().read(&json!({ "type": "system", "subtype": "init", "tools": tools }), &ours, &mut Reply::default());
        assert_eq!(init(json!(["mcp__tutor__record_answer"])), None);
        for tools in [json!(["mcp__tutor__record_answer", "Bash"]), json!(["mcp__other__record_answer"]), json!([])] {
            assert!(matches!(init(tools.clone()), Some(Err(_))), "{tools}");
        }
    }

    #[test]
    fn the_program_gets_no_tools_of_its_own() {
        let command = command("claude", Path::new("run"), "sonnet", Some("low"), &[]);
        let args: Vec<_> = command.as_std().get_args().map(|a| a.to_string_lossy()).collect();
        assert!(args.windows(2).any(|a| a[0] == "--tools" && a[1].is_empty()));
        for flag in ["-p", "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands"] {
            assert!(args.iter().any(|a| a == flag), "{flag}");
        }
        for flag in ["--mcp-config", "--allowedTools", "--bare", "--dangerously-skip-permissions"] {
            assert!(!args.iter().any(|a| a == flag), "{flag}");
        }
    }

    #[test]
    fn a_reply_is_read_from_the_lines() {
        let (mut output, mut reply) = (Output::default(), Reply::default());
        let event = |event: Value| json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null });
        let text = |text: &str| event(json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": text } }));
        let start = |id: &str| event(json!({ "type": "message_start", "message": { "id": id } }));
        let lines = [
            json!({ "type": "system", "subtype": "init", "tools": [], "model": "claude-x", "apiKeySource": "none" }),
            start("1"),
            text("Let me look."),
            event(json!({ "type": "content_block_start", "content_block": { "type": "tool_use" } })),
            start("2"),
            text("Here "),
            text("it is."),
        ];
        for line in lines {
            assert_eq!(output.read(&line, &[], &mut reply), None);
        }
        let done = json!({
            "type": "result", "subtype": "success", "is_error": false, "stop_reason": "end_turn", "total_cost_usd": 0.5,
            "usage": { "input_tokens": 2, "cache_read_input_tokens": 10, "cache_creation_input_tokens": 3, "output_tokens": 7 },
            "modelUsage": { "claude-x": { "contextWindow": 1000 } },
        });
        assert_eq!(output.read(&done, &[], &mut reply), Some(Ok(())));
        assert_eq!(reply.text, "Here it is.");
        let usage = reply.usage.expect("usage");
        // A plan pays, so there is no cost to show.
        assert_eq!((usage.prompt_tokens, usage.completion_tokens, usage.limit, usage.cost), (15, 7, 1000, None));
    }

    #[test]
    fn errors_are_explained() {
        let failed = json!({ "type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login" });
        let Some(Err(error)) = Output::default().read(&failed, &[], &mut Reply::default()) else { panic!("an error") };
        assert!(error.contains("not signed in"), "{error}");
    }

    #[test]
    fn a_message_that_looks_like_a_command_is_only_a_message() {
        let asked = prompt(&[Message::new(None, Role::User, "/clear is what?".into())]);
        assert!(asked["message"]["content"][0]["text"].as_str().is_some_and(|t| !t.starts_with('/')));
    }
}
