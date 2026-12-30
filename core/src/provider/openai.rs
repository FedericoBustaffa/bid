//! OpenAI's Responses API. Its newer models can't both think and use tools in the chat format.

use super::{role, Call, Model, Price, Provider, Round, Tokens, ToolResult};
use crate::session::{Message, Usage};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Next {
    Added,
    Replaces,
}

pub(super) fn request(model: &str, effort: Option<&str>, system: &str, history: &[Message], tools: Option<&Value>) -> Value {
    let input: Vec<Value> = history
        .iter()
        .map(|m| {
            if m.pictures.is_empty() {
                return json!({ "role": role(m), "content": m.whole() });
            }
            let mut parts = parts(&m.text, &m.pictures);
            parts.extend(m.aside().map(|text| json!({ "type": "input_text", "text": text })));
            json!({ "role": role(m), "content": parts })
        })
        .collect();
    // Nothing is stored at OpenAI: the whole chat goes with each request.
    let mut request = json!({ "model": model, "instructions": system, "input": input, "stream": true, "store": false });
    if let Some(effort) = effort {
        request["reasoning"] = json!({ "effort": effort });
    }
    if let Some(tools) = tools {
        request["tools"] = tools.as_array().into_iter().flatten().map(|t| {
            let mut tool = t["function"].clone();
            tool["type"] = json!("function");
            // Strict tools have no optional arguments, and ours do.
            tool["strict"] = json!(false);
            tool
        }).collect();
    }
    request
}

/// The same for a ChatGPT plan, which takes the app's tools only inside a namespace.
pub(super) fn plan_request(model: &str, effort: Option<&str>, system: &str, history: &[Message], tools: Option<&Value>) -> Value {
    let mut request = request(model, effort, system, history, tools);
    if tools.is_some() {
        let tools = request["tools"].take();
        request["tools"] = json!([{ "type": "namespace", "name": "tutor", "description": "The tutor's tools.", "tools": tools }]);
    }
    request
}

/// The models of the signed-in account, in the order OpenAI gives them.
pub(super) fn plan_models(body: &Value) -> Vec<Model> {
    let models = body["models"].as_array().into_iter().flatten();
    models
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str()?;
            let known = known(id);
            let (lowest, highest) = known.map_or(("low", "high"), |k| (k.4, k.5));
            Some(Model {
                provider: Provider::ChatGPT,
                id: id.into(),
                name: m["display_name"].as_str().map_or_else(|| name(id), Into::into),
                price: None, // the plan pays
                context: m["context_window"].as_u64(),
                efforts: levels(lowest, highest),
                default_effort: known.and_then(|k| k.6).map(Into::into),
                tools: true,
                vision: true,
            })
        })
        .collect()
}

fn parts(text: &str, pictures: &[String]) -> Vec<Value> {
    let mut parts = vec![json!({ "type": "input_text", "text": text })];
    parts.extend(pictures.iter().map(|url| json!({ "type": "input_image", "image_url": url })));
    parts
}

pub(super) fn read(event: &Value, round: &mut Round) -> Result<(), Value> {
    let response = &event["response"];
    match event["type"].as_str().unwrap_or_default() {
        "error" => return Err(event.get("error").filter(|e| e.is_object()).unwrap_or(event).clone()),
        "response.failed" => {
            count(&response["usage"], round);
            return Err(response["error"].clone());
        }
        "response.output_item.added" if event["item"]["type"] == "message" => {
            // Remarks written along the way give place to the answer.
            let remarks = round.said.iter().rfind(|i| i["type"] == "message").is_some_and(|i| i["phase"] == "commentary");
            round.next = Some(if remarks { Next::Replaces } else { Next::Added });
        }
        "response.output_text.delta" | "response.refusal.delta" => {
            let text = event["delta"].as_str().unwrap_or_default();
            match round.next.take_if(|_| !text.is_empty()) {
                Some(Next::Replaces) => round.text.clear(),
                Some(Next::Added) if !round.text.is_empty() => round.text.push_str("\n\n"),
                _ => {}
            }
            round.text.push_str(text);
        }
        "response.output_item.done" => {
            let item = &event["item"];
            if item["type"] == "function_call" {
                let string = |name: &str| item[name].as_str().unwrap_or_default().to_string();
                round.calls.push(Call { id: string("call_id"), name: string("name"), arguments: string("arguments") });
            }
            round.said.push(item.clone());
        }
        "response.completed" => {
            count(&response["usage"], round);
            round.end = Some("completed".into());
        }
        "response.incomplete" => {
            count(&response["usage"], round);
            round.end = Some(response["incomplete_details"]["reason"].as_str().unwrap_or("error").into());
        }
        _ => {}
    }
    Ok(())
}

fn count(usage: &Value, round: &mut Round) {
    if usage.is_null() {
        return;
    }
    let number = |v: &Value| v.as_u64().unwrap_or(0);
    let details = &usage["input_tokens_details"];
    let (input, output) = (number(&usage["input_tokens"]), number(&usage["output_tokens"]));
    let (cache_read, cache_write) = (number(&details["cached_tokens"]), number(&details["cache_write_tokens"]));
    round.tokens = Tokens { input: input.saturating_sub(cache_read + cache_write), cache_read, cache_write, output };
    round.usage = Some(Usage { prompt_tokens: input, completion_tokens: output, ..Default::default() });
}

pub(super) fn go_on(request: &mut Value, round: Round, results: Vec<ToolResult>) {
    let input = request["input"].as_array_mut().expect("built above");
    input.extend(round.said);
    for (call, result) in round.calls.iter().zip(results) {
        let output = if result.images.is_empty() { json!(result.text) } else { json!(parts(&result.text, &result.images)) };
        input.push(json!({ "type": "function_call_output", "call_id": call.id, "output": output }));
    }
}

/// OpenAI's list has only names. The rest is from its pages of 29 December 2026: price of
/// input, cached input and output, lowest and highest thinking level, the model's own level.
type Known = (&'static str, f64, f64, f64, &'static str, &'static str, Option<&'static str>);
const KNOWN: [Known; 17] = [
    ("gpt-6.3-astra", 8.0, 0.4, 40.0, "low", "max", Some("medium")),
    ("gpt-6.2-astra", 8.0, 0.4, 40.0, "low", "max", None),
    ("gpt-6.2-sol", 2.0, 0.1, 10.0, "low", "max", None),
    ("gpt-6.1-sol", 2.0, 0.1, 10.0, "low", "max", Some("medium")),
    ("gpt-6.1-terra", 1.0, 0.05, 5.0, "none", "max", Some("medium")),
    ("gpt-6-astra", 10.0, 1.0, 50.0, "low", "max", None),
    ("gpt-6-sol", 2.0, 0.2, 10.0, "none", "max", Some("medium")),
    ("gpt-6-luna", 0.1, 0.01, 0.5, "none", "max", Some("medium")),
    ("gpt-5.6-sol", 5.0, 0.5, 30.0, "none", "max", Some("medium")),
    ("gpt-5.6-terra", 2.0, 0.2, 12.0, "none", "max", Some("medium")),
    ("gpt-5.6-luna", 0.2, 0.02, 1.2, "none", "max", Some("medium")),
    ("gpt-5.5", 5.0, 0.5, 30.0, "none", "xhigh", Some("medium")),
    ("gpt-5.4", 2.5, 0.25, 15.0, "none", "xhigh", Some("none")),
    ("gpt-5.4-mini", 0.75, 0.075, 4.5, "none", "xhigh", Some("none")),
    ("gpt-5.4-nano", 0.2, 0.02, 1.25, "none", "xhigh", None),
    ("gpt-5.2", 1.75, 0.175, 14.0, "none", "xhigh", Some("none")),
    ("gpt-5.1", 1.25, 0.125, 10.0, "none", "high", Some("none")),
];

fn known(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.0 == id)
}

pub(super) fn cost(model: &str, tokens: &Tokens) -> Option<f64> {
    let &(_, input, cache_read, output, ..) = known(model)?;
    let long = tokens.input + tokens.cache_read + tokens.cache_write > 272_000;
    let (more, more_out) = if long { (2.0, 1.5) } else { (1.0, 1.0) };
    Some(Price { input: input * more, cache_read: cache_read * more, output: output * more_out }.of(tokens))
}

pub(super) fn models(body: &Value) -> Vec<Model> {
    let mut all: Vec<&Value> = body["data"].as_array().into_iter().flatten().filter(|m| m["id"].as_str().is_some_and(is_chat_model)).collect();
    all.sort_by_key(|m| std::cmp::Reverse(m["created"].as_u64()));
    all.iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            let known = known(id);
            // Levels every newer model has had so far.
            let (lowest, highest) = known.map_or(("low", "high"), |k| (k.4, k.5));
            Some(Model {
                provider: Provider::OpenAI,
                id: id.into(),
                name: name(id),
                price: known.map(|k| (k.1, k.3)),
                context: None, // the list doesn't say
                efforts: levels(lowest, highest),
                default_effort: known.and_then(|k| k.6).map(Into::into),
                tools: true,
                vision: true,
            })
        })
        .collect()
}

fn levels(lowest: &str, highest: &str) -> Vec<String> {
    const ALL: [&str; 6] = ["none", "low", "medium", "high", "xhigh", "max"];
    let at = |level: &str| ALL.iter().position(|l| *l == level).expect("a level");
    ALL[at(lowest)..=at(highest)].iter().map(|l| l.to_string()).collect()
}

/// GPT-5 and later. Leaves out models for other uses, dated copies, and the Pro ones,
/// which take minutes and don't all stream.
fn is_chat_model(id: &str) -> bool {
    const OTHERS: [&str; 11] = ["pro", "codex", "chat", "cyber", "image", "audio", "realtime", "live", "search", "transcribe", "tts"];
    let Some(version) = id.strip_prefix("gpt-") else { return false };
    let major: String = version.chars().take_while(char::is_ascii_digit).collect();
    let parts = || version.split('-').skip(1);
    major.parse::<u32>().is_ok_and(|n| n >= 5) && !parts().any(|p| OTHERS.contains(&p) || p.starts_with(|c: char| c.is_ascii_digit()))
}

/// gpt-6.2-sol is GPT-6.2 Sol.
fn name(id: &str) -> String {
    let mut parts = id.split('-').skip(1);
    let mut name = format!("GPT-{}", parts.next().unwrap_or_default());
    for part in parts {
        let (first, rest) = part.split_at(part.chars().next().map_or(0, char::len_utf8));
        name += &format!(" {}{rest}", first.to_uppercase());
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chat_models_are_listed() {
        let ids = ["gpt-5.4-mini", "gpt-6.2-sol", "gpt-7-nova", "gpt-6.2-sol-2026-11-01", "gpt-5.5-pro", "gpt-6-cyber", "gpt-image-2.6-flare", "gpt-4o", "gpt-5.3-codex", "text-embedding-3-large", "chat-latest", "gpt-oss-120b"];
        let list: Vec<Value> = ids.iter().enumerate().map(|(i, id)| json!({ "id": id, "created": i })).collect();
        let models = models(&json!({ "data": list }));
        assert_eq!(models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["GPT-7 Nova", "GPT-6.2 Sol", "GPT-5.4 Mini"]);
        assert_eq!((models[0].price, models[0].efforts.len()), (None, 3));
        assert_eq!((models[1].price, models[1].efforts.join(" ")), (Some((2.0, 10.0)), "low medium high xhigh max".into()));
        assert_eq!(models[2].efforts[0], "none");
    }

    #[test]
    fn a_plan_gets_its_own_list_and_grouped_tools() {
        let list = json!({ "models": [
            { "slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list" },
            { "slug": "internal", "visibility": "hide" },
        ] });
        let models = plan_models(&list);
        assert_eq!(models.iter().map(|m| (m.id.as_str(), m.price)).collect::<Vec<_>>(), [("gpt-6.2-sol", None)]);
        let tools = json!([{ "type": "function", "function": { "name": "look", "parameters": {} } }]);
        let request = plan_request("gpt-6.2-sol", None, "Teach.", &[], Some(&tools));
        assert_eq!(request["tools"][0]["type"], "namespace");
        assert_eq!(request["tools"][0]["tools"][0]["name"], "look");
        assert_eq!((&request["store"], &request["stream"]), (&json!(false), &json!(true)));
        assert!(plan_request("gpt-6.2-sol", None, "", &[], None).get("tools").is_none());
    }

    #[test]
    fn long_requests_cost_more() {
        let tokens = |input| Tokens { input, cache_read: 100_000, cache_write: 0, output: 1_000_000 };
        assert!((cost("gpt-6.2-sol", &tokens(100_000)).unwrap() - (0.2 + 0.01 + 10.0)).abs() < 1e-9);
        assert!((cost("gpt-6.2-sol", &tokens(200_000)).unwrap() - (0.8 + 0.02 + 15.0)).abs() < 1e-9);
        assert_eq!(cost("gpt-7-nova", &tokens(1)), None);
    }
}
