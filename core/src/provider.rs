//! The services that run the models. All speak OpenAI's chat format, streamed.

use crate::session::{Message, Role, Usage};
use futures_util::StreamExt;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    OpenRouter,
    Google,
}

impl Provider {
    pub const ALL: [Provider; 2] = [Provider::OpenRouter, Provider::Google];

    pub fn name(self) -> &'static str {
        match self {
            Provider::OpenRouter => "OpenRouter",
            Provider::Google => "Google",
        }
    }

    pub fn base_url(self) -> &'static str {
        match self {
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Google => "https://generativelanguage.googleapis.com/v1beta",
        }
    }

    /// Environment variables that may hold the key, in order.
    pub fn key_variables(self) -> &'static [&'static str] {
        match self {
            Provider::OpenRouter => &["OPENROUTER_API_KEY"],
            Provider::Google => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        }
    }

    fn chat_path(self) -> &'static str {
        match self {
            Provider::OpenRouter => "chat/completions",
            Provider::Google => "openai/chat/completions",
        }
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    provider: Provider,
    base: String,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub usage: Option<Usage>,
    /// Set when the reply stopped early. `text` holds what arrived before.
    pub incomplete: Option<String>,
}

/// What the model may do besides writing. `run` gets a tool's name and its arguments
/// as JSON, and returns what to give back.
pub struct Tools<'a> {
    pub list: &'a Value,
    pub run: &'a mut (dyn FnMut(&str, &str) -> ToolResult + Send),
}

#[derive(Debug, Default)]
pub struct ToolResult {
    pub text: String,
    /// Pictures to show the model, as data addresses.
    pub images: Vec<String>,
}

/// Describes a tool to the model.
pub fn tool(name: &str, about: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "type": "function", "function": {
        "name": name,
        "description": about,
        "parameters": { "type": "object", "properties": properties, "required": required },
    }})
}

pub fn read_arguments<T: DeserializeOwned>(arguments: &str) -> Result<T, String> {
    serde_json::from_str(arguments).map_err(|e| format!("the arguments don't fit ({e})"))
}

impl From<String> for ToolResult {
    fn from(text: String) -> Self {
        Self { text, images: Vec::new() }
    }
}

/// How many times a model may use tools before it has to finish its reply.
const ROUNDS: usize = 16;

#[derive(Clone, Serialize)]
pub struct Model {
    pub provider: Provider,
    pub id: String,
    pub name: String,
    /// US dollars per million tokens, input and output, when the provider says.
    pub price: Option<(f64, f64)>,
    /// Thinking levels to choose from, lowest first. Empty when there is no choice.
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    /// It can use tools, which lessons need.
    pub tools: bool,
    /// It can look at pictures.
    pub vision: bool,
}

impl Client {
    pub fn new(provider: Provider, base: impl Into<String>) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { http, provider, base: base.into() })
    }

    /// Models that write text and can be used in a live chat.
    pub async fn models(&self, key: Option<&str>) -> Result<Vec<Model>, String> {
        match self.provider {
            Provider::OpenRouter => self.openrouter_models().await,
            Provider::Google => self.google_models(key.unwrap_or_default()).await,
        }
    }

    async fn google_models(&self, key: &str) -> Result<Vec<Model>, String> {
        let response = self
            .http
            .get(format!("{}/models?pageSize=1000", self.base))
            .header("x-goog-api-key", key)
            .send()
            .await
            .map_err(|e| self.network(e))?;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap_or_default();
        if status != 200 {
            return Err(self.explain(status, error_in(&body)));
        }
        let mut models: Vec<Model> = body["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["supportedGenerationMethods"].as_array().is_some_and(|all| all.contains(&json!("generateContent"))))
            .filter_map(|m| {
                let id = m["name"].as_str()?.strip_prefix("models/")?;
                is_chat_model(id).then(|| Model {
                    provider: Provider::Google,
                    id: id.into(),
                    name: m["displayName"].as_str().unwrap_or(id).into(),
                    price: None,
                    efforts: if m["thinking"] == json!(true) { google_efforts(id) } else { Vec::new() },
                    default_effort: None,
                    tools: true,
                    vision: true,
                })
            })
            .collect();
        models.reverse(); // Google lists the oldest first
        Ok(models)
    }

    async fn openrouter_models(&self) -> Result<Vec<Model>, String> {
        #[derive(Deserialize)]
        struct List {
            data: Vec<Value>,
        }
        let response = self.http.get(format!("{}/models", self.base)).send().await.map_err(|e| self.network(e))?;
        let list = response.error_for_status().map_err(|e| self.network(e))?;
        let list: List = list.json().await.map_err(|e| self.network(e))?;
        let price = |m: &Value, key: &str| {
            m["pricing"][key].as_str().and_then(|p| p.parse::<f64>().ok()).unwrap_or(0.0) * 1e6
        };
        Ok(list
            .data
            .iter()
            .filter(|m| m["architecture"]["output_modalities"] == json!(["text"]))
            .filter_map(|m| {
                let id = m["id"].as_str().filter(|id| !id.ends_with(":batch"))?;
                Some(Model {
                    provider: Provider::OpenRouter,
                    id: id.into(),
                    name: m["name"].as_str().unwrap_or(id).into(),
                    price: Some((price(m, "prompt"), price(m, "completion"))),
                    efforts: openrouter_efforts(&m["reasoning"]),
                    default_effort: m["reasoning"]["default_effort"].as_str().map(Into::into),
                    tools: m["supported_parameters"].as_array().is_some_and(|all| all.contains(&json!("tools"))),
                    vision: m["architecture"]["input_modalities"].as_array().is_some_and(|all| all.contains(&json!("image"))),
                })
            })
            .collect())
    }

    /// Calls `on_text` with the whole reply so far, each time more arrives.
    pub async fn chat(
        &self,
        key: &str,
        model: &str,
        effort: Option<&str>,
        system: &str,
        history: &[Message],
        tools: Option<Tools<'_>>,
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str),
    ) -> Reply {
        let mut reply = Reply::default();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => reply.incomplete = Some("Stopped".into()),
            result = self.stream(key, model, effort, system, history, tools, &mut on_text, &mut reply) => {
                reply.incomplete = result.err();
            }
        }
        reply
    }

    async fn stream(
        &self,
        key: &str,
        model: &str,
        effort: Option<&str>,
        system: &str,
        history: &[Message],
        mut tools: Option<Tools<'_>>,
        on_text: &mut impl FnMut(&str),
        reply: &mut Reply,
    ) -> Result<(), String> {
        let mut messages = vec![json!({ "role": "system", "content": system })];
        messages.extend(history.iter().map(|m| {
            let role = if m.role == Role::User { "user" } else { "assistant" };
            if m.pictures.is_empty() {
                return json!({ "role": role, "content": m.text });
            }
            let mut parts = vec![json!({ "type": "text", "text": m.text })];
            parts.extend(m.pictures.iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })));
            json!({ "role": role, "content": parts })
        }));
        let mut request = json!({
            "model": model,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if let Some(effort) = effort {
            match self.provider {
                Provider::OpenRouter => request["reasoning"] = json!({ "effort": effort }),
                Provider::Google => request["reasoning_effort"] = json!(effort),
            }
        }
        if let Some(tools) = &tools {
            request["tools"] = tools.list.clone();
        }
        for _ in 0..ROUNDS {
            let round = self.round(key, &request, on_text, reply).await?;
            let Some(tools) = tools.as_mut().filter(|_| !round.calls.is_empty()) else {
                return if reply.text.is_empty() { Err("The model sent an empty reply".into()) } else { Ok(()) };
            };
            let mut results = Vec::new();
            let mut images: Vec<Value> = Vec::new();
            for call in &round.calls {
                let function = &call["function"];
                let name = function["name"].as_str().unwrap_or_default();
                let result = (tools.run)(name, function["arguments"].as_str().unwrap_or_default());
                results.push(json!({ "role": "tool", "tool_call_id": call["id"], "content": result.text }));
                images.extend(result.images.into_iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })));
            }
            // Otherwise some models write the same reply again after the tools, and others only the rest.
            if let Some(last) = results.last_mut().filter(|_| !round.text.is_empty()) {
                let result = last["content"].as_str().unwrap_or_default();
                last["content"] = json!(format!("{result}\n\nOnce you are done with the tools, write your whole reply to the student, who won't see what you wrote before using them."));
            }
            // The model's reasoning goes back as it came, or some providers refuse to go on.
            let mut said = json!({ "role": "assistant", "content": round.text, "tool_calls": round.calls });
            if !round.reasoning.is_empty() {
                said["reasoning_details"] = Value::Array(round.reasoning);
            }
            let messages = request["messages"].as_array_mut().expect("built above");
            messages.push(said);
            messages.extend(results);
            if !images.is_empty() {
                // Few providers take pictures inside a tool's result.
                images.insert(0, json!({ "type": "text", "text": "The pages you asked to see, in order:" }));
                messages.push(json!({ "role": "user", "content": images }));
            }
        }
        Err("The model kept using tools without finishing its reply".into())
    }

    /// One request. Its text replaces what the reply had; the tools it wants to use are returned.
    async fn round(
        &self,
        key: &str,
        request: &Value,
        on_text: &mut impl FnMut(&str),
        reply: &mut Reply,
    ) -> Result<Round, String> {
        let response = self
            .http
            .post(format!("{}/{}", self.base, self.provider.chat_path()))
            .bearer_auth(key)
            .json(request)
            .send()
            .await
            .map_err(|e| self.network(e))?;

        let status = response.status().as_u16();
        if status != 200 {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(self.explain(status, error_in(&body)));
        }

        let mut chunks = response.bytes_stream();
        let mut buffer = Vec::new();
        let mut finish: Option<String> = None;
        let mut used: Option<Usage> = None;
        let mut received = String::new();
        let mut round = Round::default();
        'read: while let Some(chunk) = chunks.next().await {
            buffer.extend_from_slice(&chunk.map_err(|e| self.network(e))?);
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                // Other lines are comments that keep the connection alive.
                let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    break 'read;
                }
                let event: Value = serde_json::from_str(data).map_err(|e| format!("Unreadable reply: {e}"))?;
                if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
                    return Err(self.explain(error["code"].as_u64().unwrap_or(0) as u16, error));
                }
                if let Some(usage) = event.get("usage").filter(|u| !u.is_null()) {
                    used = read_usage(usage).or(used);
                }
                let choice = &event["choices"][0];
                if let Some(text) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                    received.push_str(text);
                    let visible = without_thoughts(&received);
                    if visible.len() > round.text.len() {
                        round.text = visible.into();
                        reply.text = visible.into();
                        on_text(&reply.text);
                    }
                }
                if let Some(details) = choice["delta"]["reasoning_details"].as_array() {
                    round.reasoning.extend(details.iter().cloned());
                }
                for piece in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
                    add_call_piece(&mut round.calls, piece);
                }
                if let Some(reason) = choice["finish_reason"].as_str() {
                    finish = Some(reason.into());
                }
            }
        }
        if let Some(used) = used {
            let total = reply.usage.get_or_insert_default();
            total.prompt_tokens += used.prompt_tokens;
            total.completion_tokens += used.completion_tokens;
            total.cost = match (total.cost, used.cost) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            };
        }
        for call in &mut round.calls {
            call.as_object_mut().expect("made as objects").remove("index");
        }
        match finish.as_deref() {
            None => Err("The connection closed before the reply was finished".into()),
            Some("length") => Err("The reply reached the model's length limit".into()),
            Some("content_filter") => Err("The provider's content filter stopped the reply".into()),
            Some("error") => Err("The provider failed while replying".into()),
            Some(_) => Ok(round),
        }
    }

    fn explain(&self, code: u16, error: &Value) -> String {
        let name = self.provider.name();
        let detail = error["message"].as_str().unwrap_or("no details given");
        match code {
            401 | 403 => format!("{name} rejected the API key ({detail}). Check it in Settings."),
            400 if detail.contains("API key") => format!("{name} rejected the API key. Check it in Settings."),
            402 => format!("Not enough {name} credit ({detail})"),
            429 => format!("{name}'s limit was reached, try again later ({detail})"),
            0 => format!("{name} error: {detail}"),
            code => format!("{name} error {code}: {detail}"),
        }
    }

    fn network(&self, e: reqwest::Error) -> String {
        let name = self.provider.name();
        if e.is_connect() {
            format!("Can't reach {name}. Are you online?")
        } else if e.is_timeout() {
            format!("{name} took too long to answer")
        } else {
            format!("Network error: {}", e.without_url())
        }
    }
}

#[derive(Default)]
struct Round {
    text: String,
    calls: Vec<Value>,
    reasoning: Vec<Value>,
}

/// Tool calls arrive in pieces: the first names the tool, the others add to its arguments.
/// Fields we don't know are kept, since Google needs its own back.
fn add_call_piece(calls: &mut Vec<Value>, piece: &Value) {
    let same = |c: &Value| match (piece["index"].as_u64(), piece["id"].as_str().filter(|id| !id.is_empty())) {
        // Google gives several calls the same index, but each its own id.
        (index, Some(id)) => c["id"] == id && c["index"].as_u64() == index,
        (Some(index), None) => c["index"].as_u64() == Some(index),
        (None, None) => false,
    };
    let Some(call) = calls.iter_mut().rev().find(|c| same(c)) else {
        let mut call = piece.clone();
        if !call["function"]["arguments"].is_string() {
            call["function"]["arguments"] = json!("");
        }
        call["type"] = json!("function");
        calls.push(call);
        return;
    };
    if let Some(more) = piece["function"]["arguments"].as_str() {
        let so_far = call["function"]["arguments"].as_str().unwrap_or_default();
        call["function"]["arguments"] = json!(format!("{so_far}{more}"));
    }
    if let Some(extra) = piece.get("extra_content") {
        call["extra_content"] = extra.clone();
    }
}

/// OpenRouter lists the levels highest first. A missing list means no choice, an
/// explicit null means all of them.
fn openrouter_efforts(reasoning: &Value) -> Vec<String> {
    const ALL: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    match reasoning.get("supported_efforts") {
        Some(Value::Array(levels)) => levels.iter().rev().filter_map(|l| l.as_str().map(Into::into)).collect(),
        Some(Value::Null) => ALL.map(Into::into).into(),
        _ => Vec::new(),
    }
}

/// Google doesn't list the levels. These were tried on the API in December 2026.
fn google_efforts(id: &str) -> Vec<String> {
    let levels: &[&str] = if id.starts_with("gemma-") { &["none", "high"] } else { &["low", "medium", "high"] };
    levels.iter().map(|l| l.to_string()).collect()
}

/// Google sometimes wraps the error in a list.
fn error_in(body: &Value) -> &Value {
    let body = if body.is_array() { &body[0] } else { body };
    &body["error"]
}

fn read_usage(usage: &Value) -> Option<Usage> {
    let mut read: Usage = serde_json::from_value(usage.clone()).ok()?;
    // Google counts hidden reasoning only in the total, but bills it as output.
    let total = usage["total_tokens"].as_u64().unwrap_or(0);
    read.completion_tokens = read.completion_tokens.max(total.saturating_sub(read.prompt_tokens));
    Some(read)
}

/// Gemma on Google's API starts its reply with its private reasoning.
fn without_thoughts(text: &str) -> &str {
    const OPEN: &str = "<thought>";
    let start = text.trim_start();
    if start.starts_with(OPEN) {
        return start.split_once("</thought>").map_or("", |(_, reply)| reply.trim_start());
    }
    if OPEN.starts_with(start) { "" } else { text }
}

/// Google lists its speech, image, music and agent models along with the others.
fn is_chat_model(id: &str) -> bool {
    const OTHERS: [&str; 10] = [
        "tts", "image", "banana", "omni", "transcribe", "robotics", "computer-use", "customtools", "live", "audio",
    ];
    (id.starts_with("gemini-") || id.starts_with("gemma-")) && !OTHERS.iter().any(|word| id.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_levels() {
        assert_eq!(openrouter_efforts(&json!({ "supported_efforts": ["high", "low"] })), ["low", "high"]);
        assert_eq!(openrouter_efforts(&json!({ "supported_efforts": null })).len(), 7);
        assert!(openrouter_efforts(&json!({ "mandatory": true })).is_empty());
        assert!(openrouter_efforts(&Value::Null).is_empty());
    }
}
