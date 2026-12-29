//! OpenRouter's chat API, streamed.

use crate::session::{Message, Role, Usage};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const BASE_URL: &str = "https://openrouter.ai/api/v1";

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub usage: Option<Usage>,
    /// Set when the reply stopped early. `text` holds what arrived before.
    pub incomplete: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// US dollars per million tokens.
    pub input_price: f64,
    pub output_price: f64,
}

impl Client {
    pub fn new(base: impl Into<String>) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { http, base: base.into() })
    }

    /// Models that write text and can be used in a live chat.
    pub async fn models(&self) -> Result<Vec<Model>, String> {
        #[derive(Deserialize)]
        struct List {
            data: Vec<Value>,
        }
        let response = self.http.get(format!("{}/models", self.base)).send().await.map_err(network)?;
        let list: List = response.error_for_status().map_err(network)?.json().await.map_err(network)?;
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
                    id: id.into(),
                    name: m["name"].as_str().unwrap_or(id).into(),
                    input_price: price(m, "prompt"),
                    output_price: price(m, "completion"),
                })
            })
            .collect())
    }

    /// Calls `on_text` with the whole reply so far, each time more arrives.
    pub async fn chat(
        &self,
        key: &str,
        model: &str,
        system: &str,
        history: &[Message],
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str),
    ) -> Reply {
        let mut reply = Reply::default();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => reply.incomplete = Some("Stopped".into()),
            result = self.stream(key, model, system, history, &mut on_text, &mut reply) => {
                reply.incomplete = result.err();
            }
        }
        reply
    }

    async fn stream(
        &self,
        key: &str,
        model: &str,
        system: &str,
        history: &[Message],
        on_text: &mut impl FnMut(&str),
        reply: &mut Reply,
    ) -> Result<(), String> {
        let mut messages = vec![json!({ "role": "system", "content": system })];
        messages.extend(history.iter().map(|m| {
            let role = if m.role == Role::User { "user" } else { "assistant" };
            json!({ "role": role, "content": m.text })
        }));
        let response = self
            .http
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(key)
            .json(&json!({ "model": model, "messages": messages, "stream": true }))
            .send()
            .await
            .map_err(network)?;

        let status = response.status().as_u16();
        if status != 200 {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(explain(status, &body["error"]));
        }

        let mut chunks = response.bytes_stream();
        let mut buffer = Vec::new();
        let mut finish: Option<String> = None;
        'read: while let Some(chunk) = chunks.next().await {
            buffer.extend_from_slice(&chunk.map_err(network)?);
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
                    return Err(explain(error["code"].as_u64().unwrap_or(0) as u16, error));
                }
                if let Some(usage) = event.get("usage").filter(|u| !u.is_null()) {
                    reply.usage = serde_json::from_value(usage.clone()).ok();
                }
                let choice = &event["choices"][0];
                if let Some(text) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                    reply.text.push_str(text);
                    on_text(&reply.text);
                }
                if let Some(reason) = choice["finish_reason"].as_str() {
                    finish = Some(reason.into());
                }
            }
        }
        match finish.as_deref() {
            None => Err("The connection closed before the reply was finished".into()),
            Some("length") => Err("The reply reached the model's length limit".into()),
            Some("content_filter") => Err("The provider's content filter stopped the reply".into()),
            Some("error") => Err("The provider failed while replying".into()),
            Some(_) if reply.text.is_empty() => Err("The model sent an empty reply".into()),
            Some(_) => Ok(()),
        }
    }
}

fn explain(code: u16, error: &Value) -> String {
    let detail = error["message"].as_str().unwrap_or("no details given");
    match code {
        401 => "OpenRouter rejected the API key. Check it in Settings.".into(),
        402 => format!("Not enough OpenRouter credit ({detail})"),
        429 => format!("Too many requests, try again in a moment ({detail})"),
        0 => format!("OpenRouter error: {detail}"),
        code => format!("OpenRouter error {code}: {detail}"),
    }
}

fn network(e: reqwest::Error) -> String {
    if e.is_connect() {
        "Can't reach OpenRouter. Are you online?".into()
    } else if e.is_timeout() {
        "OpenRouter took too long to answer".into()
    } else {
        format!("Network error: {}", e.without_url())
    }
}
