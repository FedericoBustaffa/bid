//! Anthropic's Messages API.

use super::{role, Call, Model, Price, Provider, Round, Tokens, ToolResult};
use crate::session::{Message, Usage};
use serde_json::{json, Value};

pub(super) const VERSION: &str = "2026-10-21";

pub(super) fn request(model: &str, effort: Option<&str>, system: &str, history: &[Message], tools: Option<&Value>) -> Value {
    // Empty messages are refused; a reply that failed at once is one.
    let messages: Vec<Value> = history
        .iter()
        .map(|m| {
            let mut parts = content(&m.text, &m.pictures);
            if let Some(aside) = m.aside() {
                // What comes next changes with each message, and what came before doesn't.
                if let Some(last) = parts.last_mut() {
                    last["cache_control"] = json!({ "type": "ephemeral" });
                }
                parts.push(json!({ "type": "text", "text": aside }));
            }
            (role(m), parts)
        })
        .filter(|(_, content)| !content.is_empty())
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();
    let mut request = json!({ "model": model, "max_tokens": 64_000, "system": system, "messages": messages, "stream": true });
    match effort {
        Some("none") => request["thinking"] = json!({ "type": "disabled" }),
        // Left out, some models wouldn't think. Those of generation 4.5 don't know the word.
        _ if !model.contains("-4-5") => request["thinking"] = json!({ "type": "adaptive" }),
        _ => {}
    }
    if let Some(effort) = effort.filter(|e| *e != "none") {
        request["output_config"] = json!({ "effort": effort });
    }
    if let Some(tools) = tools {
        request["tools"] = tools.as_array().into_iter().flatten().map(|t| {
            let f = &t["function"];
            json!({ "name": f["name"], "description": f["description"], "input_schema": f["parameters"] })
        }).collect();
    }
    // Storing the request for reuse costs a little, so only when more is likely to follow.
    if tools.is_some() || history.len() > 1 {
        request["cache_control"] = json!({ "type": "ephemeral" });
    }
    request
}

/// Pictures first, as Anthropic advises.
fn content(text: &str, pictures: &[String]) -> Vec<Value> {
    let mut parts: Vec<Value> = pictures.iter().filter_map(|url| {
        let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
        Some(json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }))
    }).collect();
    if !text.trim().is_empty() {
        parts.push(json!({ "type": "text", "text": text }));
    }
    parts
}

pub(super) fn read(event: &Value, round: &mut Round) -> Result<(), Value> {
    match event["type"].as_str().unwrap_or_default() {
        "error" => return Err(event["error"].clone()),
        "message_start" => count(&event["message"]["usage"], round),
        "content_block_start" => {
            let block = &event["content_block"];
            if block["type"] == "tool_use" {
                let string = |name: &str| block[name].as_str().unwrap_or_default().to_string();
                round.calls.push(Call { id: string("id"), name: string("name"), arguments: String::new() });
            } else if block["type"] == "text" && !round.text.is_empty() {
                round.text.push_str("\n\n");
            }
            round.said.push(block.clone());
        }
        "content_block_delta" => {
            let delta = &event["delta"];
            let Some(block) = round.said.last_mut() else { return Ok(()) };
            // Thinking goes back untouched, or the next request is refused.
            let (field, more) = match delta["type"].as_str().unwrap_or_default() {
                "text_delta" => ("text", &delta["text"]),
                "thinking_delta" => ("thinking", &delta["thinking"]),
                "signature_delta" => ("signature", &delta["signature"]),
                "input_json_delta" => {
                    if let Some(call) = round.calls.last_mut() {
                        call.arguments.push_str(delta["partial_json"].as_str().unwrap_or_default());
                    }
                    return Ok(());
                }
                _ => return Ok(()),
            };
            let more = more.as_str().unwrap_or_default();
            block[field] = json!(format!("{}{more}", block[field].as_str().unwrap_or_default()));
            if field == "text" {
                round.text.push_str(more);
            }
        }
        "content_block_stop" => {
            let Some(block) = round.said.last_mut().filter(|b| b["type"] == "tool_use") else { return Ok(()) };
            let call = round.calls.last_mut().expect("added with its block");
            if call.arguments.is_empty() {
                call.arguments = "{}".into();
            }
            block["input"] = serde_json::from_str(&call.arguments).unwrap_or(json!({}));
        }
        "message_delta" => {
            count(&event["usage"], round);
            if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                if reason != "tool_use" {
                    round.calls.clear();
                }
                round.end = Some(reason.into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// The counts are totals, and the later ones may leave some out.
fn count(usage: &Value, round: &mut Round) {
    let t = &mut round.tokens;
    for (field, count) in [
        ("input_tokens", &mut t.input),
        ("cache_read_input_tokens", &mut t.cache_read),
        ("cache_creation_input_tokens", &mut t.cache_write),
        ("output_tokens", &mut t.output),
    ] {
        if let Some(n) = usage[field].as_u64() {
            *count = n;
        }
    }
    round.usage = Some(Usage { prompt_tokens: t.input + t.cache_read + t.cache_write, completion_tokens: t.output, ..Default::default() });
}

pub(super) fn go_on(request: &mut Value, round: Round, results: Vec<ToolResult>) {
    let said: Vec<Value> = round.said.into_iter().filter(|b| b["type"] != "text" || b["text"] != "").collect();
    let results: Vec<Value> = round.calls.iter().zip(results)
        .map(|(call, r)| json!({ "type": "tool_result", "tool_use_id": call.id, "content": content(&r.text, &r.images) }))
        .collect();
    let messages = request["messages"].as_array_mut().expect("built above");
    messages.push(json!({ "role": "assistant", "content": said }));
    messages.push(json!({ "role": "user", "content": results }));
}

/// The list has no prices. These are from Anthropic's page of 29 December 2026:
/// input, cached input, output.
const PRICES: [(&str, Price); 14] = [
    ("claude-fable-5-2", Price { input: 8.0, cache_read: 0.2, output: 40.0 }),
    ("claude-mythos-5-2", Price { input: 8.0, cache_read: 0.2, output: 40.0 }),
    ("claude-fable-5-1", Price { input: 10.0, cache_read: 0.25, output: 50.0 }),
    ("claude-mythos-5-1", Price { input: 10.0, cache_read: 0.25, output: 50.0 }),
    ("claude-fable-5", Price { input: 10.0, cache_read: 1.0, output: 50.0 }),
    ("claude-mythos-5", Price { input: 10.0, cache_read: 1.0, output: 50.0 }),
    ("claude-opus-5-6", Price { input: 4.0, cache_read: 0.2, output: 20.0 }),
    ("claude-opus-5-5", Price { input: 4.0, cache_read: 0.2, output: 20.0 }),
    ("claude-sonnet-5-6", Price { input: 2.0, cache_read: 0.1, output: 10.0 }),
    ("claude-sonnet-5-5", Price { input: 2.0, cache_read: 0.1, output: 10.0 }),
    ("claude-sonnet-5", Price { input: 2.0, cache_read: 0.2, output: 10.0 }),
    ("claude-sonnet-4-6", Price { input: 3.0, cache_read: 0.3, output: 15.0 }),
    ("claude-haiku-5-5", Price { input: 0.1, cache_read: 0.01, output: 0.5 }),
    ("claude-haiku-4-5", Price { input: 1.0, cache_read: 0.1, output: 5.0 }),
];
/// Opus 5, 4.8, 4.7, 4.6 and 4.5.
const OLDER_OPUS: Price = Price { input: 5.0, cache_read: 0.5, output: 25.0 };

fn price(id: &str) -> Option<&'static Price> {
    // Older models have the date at the end of their name.
    let plain = id.rsplit_once('-').filter(|(_, end)| end.len() == 8 && end.parse::<u32>().is_ok()).map_or(id, |(name, _)| name);
    if ["claude-opus-5", "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-opus-4-5"].contains(&plain) {
        return Some(&OLDER_OPUS);
    }
    PRICES.iter().find(|(name, _)| *name == plain).map(|(_, price)| price)
}

pub(super) fn cost(model: &str, tokens: &Tokens) -> Option<f64> {
    let long = tokens.input + tokens.cache_read + tokens.cache_write > 100_000;
    let more = if long && model.starts_with("claude-haiku-5-5") { 5.0 } else { 1.0 };
    Some(price(model)?.of(tokens) * more)
}

pub(super) fn models(body: &Value) -> Vec<Model> {
    let models = body["data"].as_array().into_iter().flatten();
    models
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            let can = &m["capabilities"];
            let yes = |v: &Value| v["supported"] == json!(true);
            let mut efforts: Vec<String> = Vec::new();
            if yes(&can["effort"]) {
                let thinking = &can["thinking"]["types"];
                if yes(&thinking["adaptive"]) && yes(&thinking["disabled"]) {
                    efforts.push("none".into());
                }
                efforts.extend(["low", "medium", "high", "xhigh", "max"].iter().filter(|l| yes(&can["effort"][**l])).map(|l| l.to_string()));
            }
            Some(Model {
                provider: Provider::Anthropic,
                id: id.into(),
                name: m["display_name"].as_str().unwrap_or(id).into(),
                price: price(id).map(|p| (p.input, p.output)),
                context: m["max_input_tokens"].as_u64(),
                efforts,
                default_effort: None,
                tools: true,
                vision: yes(&can["image_input"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_come_from_the_list() {
        let yes = json!({ "supported": true });
        let no = json!({ "supported": false });
        let model = |id: &str, disabled: &Value, effort: Value| json!({ "id": id, "display_name": id, "capabilities": {
            "image_input": yes, "effort": effort, "thinking": { "supported": true, "types": { "adaptive": yes, "disabled": disabled } },
        } });
        let list = models(&json!({ "data": [
            model("claude-opus-5-6", &no, json!({ "supported": true, "low": yes, "medium": yes, "high": yes, "xhigh": yes, "max": yes })),
            model("claude-haiku-5-5", &yes, json!({ "supported": true, "low": yes, "medium": yes, "high": yes, "xhigh": null, "max": yes })),
            model("claude-haiku-4-5-20251001", &yes, no.clone()),
        ] }));
        assert_eq!(list[0].efforts.join(" "), "low medium high xhigh max");
        assert_eq!(list[1].efforts.join(" "), "none low medium high max");
        assert!(list[2].efforts.is_empty() && list[2].vision);
        assert_eq!(list.iter().map(|m| m.price.unwrap().0).collect::<Vec<_>>(), [4.0, 0.1, 1.0]);
    }

    #[test]
    fn cost_of_cached_and_long_requests() {
        let tokens = |input| Tokens { input, cache_read: 10_000, cache_write: 10_000, output: 1_000 };
        assert!((cost("claude-opus-5-6", &tokens(1_000)).unwrap() - (0.004 + 0.002 + 0.05 + 0.02)).abs() < 1e-9);
        assert!((cost("claude-haiku-5-5", &tokens(100_000)).unwrap() - 5.0 * (0.01 + 0.0001 + 0.00125 + 0.0005)).abs() < 1e-9);
        assert_eq!(cost("claude-new-9", &tokens(1)), None);
    }

    #[test]
    fn thinking_as_each_model_takes_it() {
        let ask = |model, effort| request(model, effort, "s", &[], None);
        assert_eq!(ask("claude-opus-4-8", None)["thinking"]["type"], "adaptive");
        assert_eq!(ask("claude-haiku-5-5", Some("none"))["thinking"]["type"], "disabled");
        assert!(ask("claude-haiku-5-5", Some("none")).get("output_config").is_none());
        assert!(ask("claude-haiku-4-5-20251001", None).get("thinking").is_none());
        assert_eq!(ask("claude-opus-5-6", Some("high"))["output_config"]["effort"], "high");
    }
}
