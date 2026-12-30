//! Antigravity, to use a Google AI plan. The app never calls Google or sees the sign-in: it
//! runs the person's own `agy` program and talks to it with the Agent Client Protocol, which
//! Antigravity's terms allow for other interfaces. The tutor's tools reach it through a small
//! MCP server on this computer.
//!
//! `agy` is a coding agent, so it gets an empty folder and its own empty settings, and only
//! the tutor's tools are allowed. Both folders are removed after each reply, with the chat
//! that `agy` keeps there.

use crate::{
    config::{read_json, write_json},
    provider::{Model, Provider, Reply, ToolResult, Tools},
    session::{Message, Role, Usage},
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{body::{Bytes, Incoming}, service::service_fn, Request, Response};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::TcpListener,
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{mpsc, oneshot},
    task::JoinSet,
};

/// The name of the app's MCP server. `agy` calls its tools `mcp_tutor_<tool>`.
pub(crate) const SERVER: &str = "tutor";
const EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];
/// How long `agy` may say nothing.
pub(crate) const PATIENCE: Duration = Duration::from_secs(600);
/// How many times the model may use tools in one reply.
pub(crate) const CALLS: usize = 64;

/// Whether to use Antigravity on this device, and where its program is. Never synced.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub enabled: bool,
    /// Empty to look for it.
    pub path: String,
}

impl Setup {
    pub fn load(local: &Path) -> io::Result<Self> {
        Ok(read_json(&local.join("antigravity.json"))?.unwrap_or_default())
    }

    pub fn save(&self, local: &Path) -> io::Result<()> {
        write_json(&local.join("antigravity.json"), self)
    }

    /// The program to run: the one chosen, or else the first `agy` found.
    pub fn program(&self) -> Option<PathBuf> {
        if !self.path.is_empty() {
            return Some(PathBuf::from(&self.path)).filter(|p| p.is_file());
        }
        let name = if cfg!(windows) { "agy.exe" } else { "agy" };
        // Started from a menu, the app may not have the folders a terminal adds.
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let usual = home.map(|h| Path::new(&h).join(".local/bin"));
        let paths = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&paths).chain(usual).map(|dir| dir.join(name)).find(|p| p.is_file())
    }
}

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // no console window
    command
}

/// The models of the plan, as `agy models` lists them.
pub(crate) async fn models(program: &str) -> Result<Vec<Model>, String> {
    let run = command(program).arg("models").stdin(Stdio::null()).output();
    let output = tokio::time::timeout(Duration::from_secs(30), run)
        .await
        .map_err(|_| "Antigravity took too long to list its models")?
        .map_err(|e| format!("Antigravity could not be started: {e}"))?;
    let models = read_models(&String::from_utf8_lossy(&output.stdout));
    if models.is_empty() {
        return Err("Antigravity listed no models. Run `agy` in a terminal and check that you are signed in.".into());
    }
    Ok(models)
}

/// Lines like `gemini-x-low<tab>Gemini X (Low)`, one for each thinking level of a model.
fn read_models(list: &str) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for (id, name) in list.lines().filter_map(|l| l.trim().split_once('\t')) {
        let level = EFFORTS.iter().find_map(|e| Some((id.strip_suffix(e)?.strip_suffix('-')?, *e)));
        let (id, name) = match level {
            Some((base, _)) => (base, name.rsplit_once(" (").map_or(name, |(n, _)| n)),
            None => (id, name),
        };
        let at = models.iter().position(|m| m.id == id).unwrap_or_else(|| {
            models.push(Model {
                provider: Provider::Antigravity,
                id: id.into(),
                name: name.into(),
                price: None, // the plan pays
                context: None, // told with each reply
                efforts: Vec::new(),
                default_effort: None,
                tools: true,
                vision: true,
            });
            models.len() - 1
        });
        if let Some((_, level)) = level {
            models[at].efforts.push(level.into());
        }
    }
    for model in &mut models {
        model.efforts.sort_by_key(|level| EFFORTS.iter().position(|e| e == level));
    }
    models
}

/// The chat so far as one message, since each reply starts `agy` anew.
fn prompt(history: &[Message]) -> Vec<Value> {
    let picture = |url: &String| {
        let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
        Some(json!({ "type": "image", "mimeType": kind, "data": data }))
    };
    let pictures: Vec<Value> = history.iter().flat_map(|m| &m.pictures).filter_map(picture).collect();
    let mut parts = vec![json!({ "type": "text", "text": transcript(history, !pictures.is_empty()) })];
    parts.extend(pictures);
    parts
}

/// The text of that message.
pub(crate) fn transcript(history: &[Message], pictures: bool) -> String {
    let mut text = match history {
        [only] => only.whole(),
        _ => {
            let mut all = String::from("The conversation so far, oldest first. Reply to the student's last message.\n");
            for m in history {
                let who = if m.role == Role::User { "student" } else { "tutor" };
                all += &format!("\n<message from=\"{who}\">\n{}\n</message>\n", m.text);
            }
            if let Some(aside) = history.last().and_then(Message::aside) {
                all += &format!("\n{aside}\n");
            }
            all
        }
    };
    if pictures {
        text += "\n\nThe pictures attached are the student's handwriting.";
    }
    text
}

/// A tool call waiting for its answer.
pub(crate) struct Call {
    pub name: String,
    pub arguments: String,
    pub answer: oneshot::Sender<ToolResult>,
}

/// Serves the tools until dropped. Only requests with the token are answered.
pub(crate) async fn serve(list: Value, token: String, calls: mpsc::Sender<Call>) -> Result<(String, JoinSet<()>), String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("Can't serve the tutor's tools: {e}"))?;
    let address = format!("http://{}/mcp", listener.local_addr().map_err(|e| e.to_string())?);
    let mut server = JoinSet::new();
    server.spawn(async move {
        let mut connections = JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let (list, token, calls) = (list.clone(), token.clone(), calls.clone());
            connections.spawn(async move {
                let service = service_fn(move |request| answer(request, list.clone(), token.clone(), calls.clone()));
                let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
            });
        }
    });
    Ok((address, server))
}

/// One MCP message over HTTP.
async fn answer(request: Request<Incoming>, list: Value, token: String, calls: mpsc::Sender<Call>) -> Result<Response<Full<Bytes>>, hyper::Error> {
    let reply = |status: u16, body: String| {
        Response::builder().status(status).header("content-type", "application/json").body(Full::new(Bytes::from(body))).expect("a valid answer")
    };
    let signed = request.headers().get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {token}"));
    if !signed {
        return Ok(reply(401, String::new()));
    }
    if request.method() != hyper::Method::POST {
        return Ok(reply(405, String::new()));
    }
    let Ok(body) = Limited::new(request.into_body(), 4 << 20).collect().await else { return Ok(reply(413, String::new())) };
    let message: Value = serde_json::from_slice(&body.to_bytes()).unwrap_or_default();
    let Some(id) = message.get("id") else { return Ok(reply(202, String::new())) };
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => Some(json!({ "protocolVersion": params["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": SERVER, "version": "1" } })),
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({ "tools": mcp_tools(&list) })),
        "tools/call" => {
            let (answer, waiting) = oneshot::channel();
            let name = params["name"].as_str().unwrap_or_default().into();
            let arguments = if params["arguments"].is_object() { params["arguments"].to_string() } else { "{}".into() };
            let _ = calls.send(Call { name, arguments, answer }).await;
            let result = waiting.await.unwrap_or_else(|_| "The reply was stopped".to_string().into());
            Some(mcp_result(result))
        }
        _ => None,
    };
    let body = match result {
        Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        None => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Unknown method" } }),
    };
    Ok(reply(200, body.to_string()))
}

pub(crate) fn mcp_tools(list: &Value) -> Vec<Value> {
    let tools = list.as_array().into_iter().flatten();
    tools.map(|t| &t["function"]).map(|f| json!({ "name": f["name"], "description": f["description"], "inputSchema": f["parameters"] })).collect()
}

fn mcp_result(result: ToolResult) -> Value {
    let mut content = vec![json!({ "type": "text", "text": result.text })];
    content.extend(result.images.iter().filter_map(|url| {
        let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
        Some(json!({ "type": "image", "mimeType": kind, "data": data }))
    }));
    json!({ "content": content })
}

/// The answer to `agy` asking whether it may use a tool: only if it is one of the tutor's.
fn permission(params: &Value, ours: &[String]) -> Value {
    let name = params["toolCall"]["name"].as_str().unwrap_or_default();
    let allowed = name.strip_prefix("mcp_").and_then(|n| n.strip_prefix(SERVER)).and_then(|n| n.strip_prefix('_')).is_some_and(|n| ours.iter().any(|o| o == n));
    let kind = if allowed { "allow_once" } else { "reject_once" };
    let option = params["options"].as_array().into_iter().flatten().find(|o| o["kind"] == kind);
    match option {
        Some(option) => json!({ "outcome": { "outcome": "selected", "optionId": option["optionId"] } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

/// The text of the reply as it arrives.
#[derive(Default)]
pub(crate) struct Writing {
    /// Which of the model's messages is being written.
    message: String,
    /// A tool was used since the last text.
    pub used_tool: bool,
}

impl Writing {
    /// Remarks written before using tools give place to the answer, as with other providers.
    pub(crate) fn add(&mut self, text: &mut String, message: &str, piece: &str) {
        if piece.is_empty() {
            return;
        }
        if message != self.message {
            if self.used_tool {
                text.clear();
            } else if !text.is_empty() {
                text.push_str("\n\n");
            }
            self.message = message.into();
            self.used_tool = false;
        }
        text.push_str(piece);
    }
}

/// A running `agy`.
struct Agent<'a, 'b, F> {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    calls: mpsc::Receiver<Call>,
    tools: Option<Tools<'a>>,
    ours: Vec<String>,
    used: usize,
    asked: u64,
    writing: Writing,
    /// Updates count only once the question is sent.
    listening: bool,
    on_text: &'b mut F,
    reply: &'b mut Reply,
    _process: Child,
}

impl<F: FnMut(&str)> Agent<'_, '_, F> {
    async fn send(&mut self, message: Value) -> Result<(), String> {
        let line = format!("{message}\n");
        self.stdin.write_all(line.as_bytes()).await.map_err(|_| "Antigravity stopped unexpectedly".to_string())
    }

    /// Makes a request and deals with all that happens until its answer.
    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        loop {
            tokio::select! {
                line = self.lines.next_line() => {
                    let line = line.ok().flatten().ok_or("Antigravity stopped unexpectedly")?;
                    let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                    if message["method"].is_string() {
                        self.hear(&message).await?;
                    } else if message["id"] == id {
                        return match message.get("error") {
                            Some(error) => Err(explain(error)),
                            None => Ok(message["result"].clone()),
                        };
                    }
                }
                Some(call) = self.calls.recv() => self.run(call),
                _ = tokio::time::sleep(PATIENCE) => return Err("Antigravity took too long to answer".into()),
            }
        }
    }

    fn run(&mut self, call: Call) {
        self.used += 1;
        let mut result = match self.tools.as_mut() {
            Some(tools) if self.used <= CALLS => (tools.run)(&call.name, &call.arguments),
            _ => "No more tools can be used. Write your reply.".to_string().into(),
        };
        if !self.reply.text.is_empty() {
            result.text += "\n\nOnce you are done with the tools, write your whole reply to the student, who won't see what you wrote before using them.";
        }
        self.writing.used_tool = true;
        let _ = call.answer.send(result);
    }

    /// What `agy` says on its own: progress, and requests for permission.
    async fn hear(&mut self, message: &Value) -> Result<(), String> {
        let params = &message["params"];
        if let Some(id) = message.get("id") {
            let answer = if message["method"] == "session/request_permission" {
                json!({ "jsonrpc": "2.0", "id": id, "result": permission(params, &self.ours) })
            } else {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Not available" } })
            };
            return self.send(answer).await;
        }
        let update = &params["update"];
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" if self.listening => {
                let before = self.reply.text.clone();
                let piece = update["content"]["text"].as_str().unwrap_or_default();
                self.writing.add(&mut self.reply.text, update["messageId"].as_str().unwrap_or_default(), piece);
                if self.reply.text != before {
                    (self.on_text)(&self.reply.text);
                }
            }
            "usage_update" if self.listening => {
                let turn = &update["_meta"]["antigravity"]["turnUsage"];
                if turn.is_object() {
                    let usage = self.reply.usage.get_or_insert_default();
                    count(turn, usage);
                    usage.context = update["used"].as_u64().unwrap_or(0);
                    usage.limit = update["size"].as_u64().unwrap_or(0);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// `agy` gives what came from the cache apart, and hidden reasoning within the output.
fn count(turn: &Value, usage: &mut Usage) {
    let number = |name: &str| turn[name].as_u64().unwrap_or(0);
    usage.prompt_tokens = number("inputTokens") + number("cachedReadTokens") + number("cachedWriteTokens");
    usage.completion_tokens = number("outputTokens");
}

fn explain(error: &Value) -> String {
    let message = error["message"].as_str().unwrap_or("no details given");
    let detail = error["data"].as_str().or(error["data"]["details"].as_str()).map(|d| format!(": {d}")).unwrap_or_default();
    if message.to_lowercase().contains("auth") {
        return format!("Antigravity is not signed in ({message}). Run `agy` in a terminal and sign in.");
    }
    format!("Antigravity error: {message}{detail}")
}

/// Removed with all it holds when dropped.
pub(crate) struct Folder(pub PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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
    tools: Option<Tools<'_>>,
    on_text: &mut impl FnMut(&str),
    reply: &mut Reply,
) -> Result<(), String> {
    let run = Folder(base.join(uuid::Uuid::new_v4().to_string()));
    let (work, settings) = (run.0.join("work"), run.0.join("settings"));
    for dir in [&work, &settings] {
        fs::create_dir_all(dir).map_err(|e| format!("Can't make a folder for Antigravity: {e}"))?;
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    let (sender, calls) = mpsc::channel(8);
    let list = tools.as_ref().map(|t| t.list.clone()).unwrap_or_default();
    let ours: Vec<String> = mcp_tools(&list).iter().filter_map(|t| t["name"].as_str().map(Into::into)).collect();
    let (mut servers, mut server) = (Vec::new(), None);
    if !ours.is_empty() {
        let (url, task) = serve(list, token.clone(), sender.clone()).await?;
        servers.push(json!({ "type": "http", "name": SERVER, "url": url, "headers": [{ "name": "Authorization", "value": format!("Bearer {token}") }] }));
        server = Some(task);
    }

    let mut process = command(program)
        .args(["acp", "--sandbox", "--include-default-customizations=false", "--gemini-dir"])
        .arg(&settings)
        .current_dir(&work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Antigravity could not be started: {e}"))?;
    let stdin = process.stdin.take().expect("piped");
    let lines = BufReader::new(process.stdout.take().expect("piped")).lines();
    let mut agent = Agent { stdin, lines, calls, tools, ours, used: 0, asked: 0, writing: Writing::default(), listening: false, on_text, reply, _process: process };

    let none = json!({ "readTextFile": false, "writeTextFile": false });
    agent.ask("initialize", json!({ "protocolVersion": 1, "clientCapabilities": { "fs": none, "terminal": false } })).await?;
    let rules = format!(
        "{system}\n\nYou are not a coding agent here. You have no use of files, commands or the web: use no tools except those of the {SERVER} server, and always end with a reply to the student."
    );
    let new = json!({ "cwd": work, "mcpServers": servers, "_meta": { "antigravity": { "systemPrompt": { "append": rules }, "eagerMcpServers": [SERVER] } } });
    let session = agent.ask("session/new", new).await?["sessionId"].clone();
    for (setting, value) in [("model", Some(model)), ("thought_level", effort)] {
        if let Some(value) = value {
            agent.ask("session/set_config_option", json!({ "sessionId": session, "configId": setting, "value": value })).await?;
        }
    }
    agent.listening = true;
    let done = agent.ask("session/prompt", json!({ "sessionId": session, "prompt": prompt(history) })).await?;
    drop(server);
    match done["stopReason"].as_str() {
        Some("end_turn") if agent.reply.text.is_empty() => Err("The model sent an empty reply".into()),
        Some("end_turn") => Ok(()),
        Some("max_tokens") => Err("The reply reached the model's length limit".into()),
        Some("refusal") => Err("Antigravity declined to answer this".into()),
        other => Err(format!("Antigravity stopped early ({})", other.unwrap_or("no reason given"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_levels_become_one_model() {
        let list = "Fetching available models...\ngem-x-high\tGem X (High)\ngem-x-low\tGem X (Low)\nboss\tBoss (Carbon)\nc-5-xhigh\tC 5 (XHigh)\n";
        let models = read_models(list);
        let seen: Vec<_> = models.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.efforts.join(" "))).collect();
        assert_eq!(seen, [("gem-x", "Gem X", "low high".into()), ("boss", "Boss (Carbon)", "".into()), ("c-5", "C 5", "xhigh".into())]);
    }

    #[test]
    fn only_the_tutors_tools_are_allowed() {
        let ours = ["record_answer".to_string()];
        let chosen = |name: &str| {
            let params = json!({ "toolCall": { "name": name }, "options": [{ "optionId": "yes", "kind": "allow_once" }, { "optionId": "no", "kind": "reject_once" }] });
            permission(&params, &ours)["outcome"]["optionId"].clone()
        };
        assert_eq!(chosen("mcp_tutor_record_answer"), "yes");
        for other in ["run_command", "read_file", "record_answer", "mcp_tutor_run", "mcp_other_record_answer", ""] {
            assert_eq!(chosen(other), "no", "{other}");
        }
    }

    #[test]
    fn remarks_before_a_tool_give_place_to_the_answer() {
        let (mut writing, mut text) = (Writing::default(), String::new());
        writing.add(&mut text, "1", "Let me ");
        writing.add(&mut text, "1", "look.");
        writing.used_tool = true;
        writing.add(&mut text, "2", "Here it is.");
        writing.add(&mut text, "3", "And more.");
        assert_eq!(text, "Here it is.\n\nAnd more.");
    }
}
