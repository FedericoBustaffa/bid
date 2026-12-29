//! The client against a local server that speaks like the real ones.

use bid_core::{provider::{Client, Provider, Reply, ToolResult, Tools}, session::{Message, Role}};
use std::time::Duration;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};
use tokio_util::sync::CancellationToken;

/// Answers one request with the given pieces, sent separately. `hang` keeps the connection open.
async fn chat(status: &str, pieces: Vec<Vec<u8>>, hang: bool, cancel_after: Option<Duration>) -> (Reply, Vec<String>) {
    chat_with(Provider::OpenRouter, status, pieces, hang, cancel_after).await
}

async fn chat_with(provider: Provider, status: &str, pieces: Vec<Vec<u8>>, hang: bool, cancel_after: Option<Duration>) -> (Reply, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0; 8192]).await;
        socket.write_all(head.as_bytes()).await.unwrap();
        for piece in pieces {
            let _ = socket.write_all(&piece).await;
            let _ = socket.flush().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if hang {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
    let cancel = CancellationToken::new();
    if let Some(delay) = cancel_after {
        let cancel = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            cancel.cancel();
        });
    }
    let mut seen = Vec::new();
    let history = [Message::new(None, Role::User, "hi".into())];
    let reply = Client::new(provider, base).unwrap().chat("k", "m", None, "s", &history, None, &cancel, |t| seen.push(t.into())).await;
    (reply, seen)
}

fn delta(text: &str) -> Vec<u8> {
    format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}},\"finish_reason\":null}}]}}\n\n").into_bytes()
}
const STOP: &[u8] = b"data: {\"choices\":[{\"delta\":{\"content\":\"\"},\"finish_reason\":\"stop\"}]}\n\n";

#[tokio::test]
async fn a_normal_reply_with_its_cost() {
    let usage = b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2,\"cost\":0.0012}}\n\ndata: [DONE]\n\n";
    let (reply, seen) = chat("200 OK", vec![b": OPENROUTER PROCESSING\n\n".to_vec(), delta("Hel"), delta("lo"), STOP.to_vec(), usage.to_vec()], false, None).await;
    assert_eq!((reply.text.as_str(), reply.incomplete), ("Hello", None));
    assert_eq!(seen, ["Hel", "Hello"]);
    assert_eq!(reply.usage.unwrap().cost, Some(0.0012));
}

#[tokio::test]
async fn characters_split_between_packets() {
    let mut whole = delta("perché ∇");
    whole.extend_from_slice(STOP);
    let bytes = whole.iter().map(|b| vec![*b]).collect();
    assert_eq!(chat("200 OK", bytes, false, None).await.0.text, "perché ∇");
}

#[tokio::test]
async fn an_error_halfway_keeps_the_text() {
    let error = b"data: {\"error\":{\"code\":502,\"message\":\"provider down\"},\"choices\":[{\"delta\":{\"content\":\"\"},\"finish_reason\":\"error\"}]}\n\n";
    let (reply, _) = chat("200 OK", vec![delta("Hel"), error.to_vec()], false, None).await;
    assert_eq!(reply.text, "Hel");
    assert!(reply.incomplete.unwrap().contains("provider down"));
}

#[tokio::test]
async fn a_dropped_connection_is_not_a_finished_reply() {
    let (reply, _) = chat("200 OK", vec![delta("Hel")], false, None).await;
    assert_eq!(reply.text, "Hel");
    assert!(reply.incomplete.unwrap().contains("closed"));
}

#[tokio::test]
async fn a_rejected_key() {
    let (reply, _) = chat("401 Unauthorized", vec![b"{\"error\":{\"code\":401,\"message\":\"no\"}}".to_vec()], false, None).await;
    assert!(reply.incomplete.unwrap().contains("API key"));
}

#[tokio::test]
async fn stopping_keeps_what_arrived() {
    let (reply, _) = chat("200 OK", vec![delta("Hel")], true, Some(Duration::from_millis(200))).await;
    assert_eq!((reply.text.as_str(), reply.incomplete.as_deref()), ("Hel", Some("Stopped")));
}

async fn google(status: &str, pieces: Vec<Vec<u8>>) -> (Reply, Vec<String>) {
    chat_with(Provider::Google, status, pieces, false, None).await
}

#[tokio::test]
async fn google_counts_hidden_reasoning_as_output() {
    let last = b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"},\"finish_reason\":\"stop\"}],\"usage\":{\"completion_tokens\":16,\"prompt_tokens\":15,\"total_tokens\":348}}\n\ndata: [DONE]\n\n";
    let (reply, _) = google("200 OK", vec![delta("hi"), last.to_vec()]).await;
    let usage = reply.usage.unwrap();
    assert_eq!((usage.prompt_tokens, usage.completion_tokens, usage.cost), (15, 333, None));
}

#[tokio::test]
async fn private_reasoning_is_never_shown() {
    let pieces = ["<tho", "ught>let me", " see</thou", "ght>The ", "answer"].map(delta);
    let (reply, seen) = google("200 OK", pieces.into_iter().chain([STOP.to_vec()]).collect()).await;
    assert_eq!((reply.text.as_str(), reply.incomplete), ("The answer", None));
    assert_eq!(seen, ["The ", "The answer"]);
}

#[tokio::test]
async fn a_key_google_rejects() {
    let body = b"[{\"error\":{\"code\":400,\"message\":\"Please pass a valid API key\"}}]";
    let (reply, _) = google("400 Bad Request", vec![body.to_vec()]).await;
    assert_eq!(reply.incomplete.unwrap(), "Google rejected the API key. Check it in Settings.");
}

/// `GEMINI_API_KEY=... cargo test -p bid-core --test provider -- --ignored`
#[tokio::test]
#[ignore = "uses a real key"]
async fn the_real_google() {
    let key = std::env::var("GEMINI_API_KEY").unwrap();
    let client = Client::new(Provider::Google, Provider::Google.base_url()).unwrap();
    let models = client.models(Some(&key)).await.unwrap();
    println!("{}", models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(" "));
    let history = [Message::new(None, Role::User, "What is 2+2? One word.".into())];
    for (model, effort) in [("gemini-3.8-flash", "low"), ("gemini-3.8-flash", "high"), ("gemma-4-31b-it", "none")] {
        let known = models.iter().find(|m| m.id == model).unwrap();
        assert!(known.efforts.iter().any(|e| e == effort));
        let reply = client.chat(&key, model, Some(effort), "Be brief.", &history, None, &CancellationToken::new(), |_| {}).await;
        println!("{model} {effort}: {reply:?}");
        assert!(reply.incomplete.is_none() && !reply.text.contains("thought"));
    }
}

/// Answers each request with the next reply, and keeps what was asked.
async fn with_tools(provider: Provider, replies: Vec<String>) -> (Reply, Vec<serde_json::Value>, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut asked = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            let body = loop {
                let mut piece = [0; 8192];
                let n = socket.read(&mut piece).await.unwrap();
                got.extend_from_slice(&piece[..n]);
                let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                if let Ok(body) = serde_json::from_slice(&got[at + 4..]) {
                    break body;
                }
            };
            asked.push(body);
            socket.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{reply}").as_bytes()).await.unwrap();
        }
        asked
    });
    let mut ran = Vec::new();
    let mut run = |name: &str, arguments: &str| { ran.push(format!("{name} {arguments}")); ToolResult { text: "done".into(), images: if name == "look" { vec!["data:image/png;base64,x".into()] } else { vec![] } } };
    let list = serde_json::json!([{ "type": "function", "function": { "name": "note", "description": "d", "parameters": { "type": "object" } } }]);
    let history = [Message::new(None, Role::User, "hi".into())];
    let tools = Tools { list: &list, run: &mut run };
    let reply = Client::new(provider, base).unwrap().chat("k", "m", None, "s", &history, Some(tools), &CancellationToken::new(), |_| {}).await;
    (reply, server.await.unwrap(), ran)
}

fn events(all: &[serde_json::Value]) -> String {
    all.iter().map(|e| format!("data: {e}\n\n")).collect::<String>() + "data: [DONE]\n\n"
}

#[tokio::test]
async fn tools_run_and_the_reply_goes_on() {
    use serde_json::json;
    let first = events(&[
        json!({ "choices": [{ "delta": { "content": "Good.", "reasoning_details": [{ "type": "reasoning.text", "text": "hm", "index": 0 }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "a", "type": "function", "function": { "name": "note", "arguments": "{\"x\"" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": ":1}" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 1, "id": "b", "function": { "name": "look", "arguments": "{}" } }] }, "finish_reason": "tool_calls" }] }),
        json!({ "choices": [], "usage": { "prompt_tokens": 10, "completion_tokens": 2, "cost": 0.5 } }),
    ]);
    let second = events(&[
        json!({ "choices": [{ "delta": { "content": "Next?" }, "finish_reason": "stop" }] }),
        json!({ "choices": [], "usage": { "prompt_tokens": 20, "completion_tokens": 3, "cost": 0.25 } }),
    ]);
    let (reply, asked, ran) = with_tools(Provider::OpenRouter, vec![first, second]).await;
    assert_eq!((reply.text.as_str(), reply.incomplete), ("Next?", None));
    let usage = reply.usage.unwrap();
    assert_eq!((usage.prompt_tokens, usage.completion_tokens, usage.cost), (30, 5, Some(0.75)));
    assert_eq!(ran, ["note {\"x\":1}", "look {}"]);
    assert_eq!(asked[1]["messages"][5]["content"][1]["image_url"]["url"], "data:image/png;base64,x");
    let sent = asked[1]["messages"].as_array().unwrap();
    assert_eq!(sent[2]["reasoning_details"][0]["text"], "hm");
    assert_eq!(sent[2]["tool_calls"][0], json!({ "id": "a", "type": "function", "function": { "name": "note", "arguments": "{\"x\":1}" } }));
    assert_eq!(sent[3]["content"], "done");
    assert!(sent[4]["content"].as_str().unwrap().contains("whole reply"));
    assert_eq!((&sent[3]["tool_call_id"], &sent[4]["tool_call_id"]), (&json!("a"), &json!("b")));
}

#[tokio::test]
async fn google_gets_its_signatures_back() {
    use serde_json::json;
    let call = |id: &str, extra: &str| json!({ "index": 0, "id": id, "type": "function", "function": { "name": "note", "arguments": "{}" }, "extra_content": { "google": { "thought_signature": extra } } });
    let first = events(&[
        json!({ "choices": [{ "delta": { "tool_calls": [call("a", "s1")] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [call("b", "s2")] }, "finish_reason": "stop" }] }),
    ]);
    let (reply, asked, ran) = with_tools(Provider::Google, vec![first, events(&[json!({ "choices": [{ "delta": { "content": "ok" }, "finish_reason": "stop" }] })])]).await;
    assert_eq!((reply.text.as_str(), ran.len()), ("ok", 2));
    assert_eq!(asked[1]["messages"][2]["tool_calls"][1]["extra_content"]["google"]["thought_signature"], "s2");
}

#[tokio::test]
async fn openai_thinks_and_uses_tools() {
    use serde_json::json;
    let thought = json!({ "type": "reasoning", "id": "r", "summary": [], "encrypted_content": "e" });
    let call = |id: &str, name: &str, arguments: &str| json!({ "type": "function_call", "id": format!("f{id}"), "call_id": id, "name": name, "arguments": arguments });
    let usage = |input, cached, output| json!({ "input_tokens": input, "input_tokens_details": { "cached_tokens": cached, "cache_write_tokens": 0 }, "output_tokens": output });
    let first = events(&[
        json!({ "type": "response.created", "response": { "error": null, "usage": null } }),
        json!({ "type": "response.output_item.done", "item": thought }),
        json!({ "type": "response.output_item.added", "item": { "type": "message", "phase": "commentary" } }),
        json!({ "type": "response.output_text.delta", "delta": "Let me look." }),
        json!({ "type": "response.output_item.done", "item": { "type": "message", "phase": "commentary" } }),
        json!({ "type": "response.output_item.done", "item": call("a", "note", "{\"x\":1}") }),
        json!({ "type": "response.output_item.done", "item": call("b", "look", "{}") }),
        json!({ "type": "response.completed", "response": { "usage": usage(10, 0, 2) } }),
    ]);
    let second = events(&[
        json!({ "type": "response.output_item.added", "item": { "type": "message", "phase": "commentary" } }),
        json!({ "type": "response.output_text.delta", "delta": "Almost." }),
        json!({ "type": "response.output_item.done", "item": { "type": "message", "phase": "commentary" } }),
        json!({ "type": "response.output_item.added", "item": { "type": "message", "phase": "final_answer" } }),
        json!({ "type": "response.output_text.delta", "delta": "Next" }),
        json!({ "type": "response.output_text.delta", "delta": "?" }),
        json!({ "type": "response.completed", "response": { "usage": usage(20, 5, 3) } }),
    ]);
    let (reply, asked, ran) = with_tools(Provider::OpenAI, vec![first, second]).await;
    assert_eq!((reply.text.as_str(), reply.incomplete), ("Next?", None));
    let usage = reply.usage.unwrap();
    assert_eq!((usage.prompt_tokens, usage.completion_tokens, usage.cost), (30, 5, None));
    assert_eq!(ran, ["note {\"x\":1}", "look {}"]);
    assert_eq!((&asked[0]["instructions"], &asked[0]["store"]), (&json!("s"), &json!(false)));
    assert_eq!(asked[0]["tools"][0], json!({ "type": "function", "name": "note", "description": "d", "parameters": { "type": "object" }, "strict": false }));
    let sent = asked[1]["input"].as_array().unwrap();
    assert_eq!((&sent[1], &sent[3]["call_id"]), (&thought, &json!("a")));
    assert_eq!(sent[5], json!({ "type": "function_call_output", "call_id": "a", "output": "done" }));
    assert_eq!(sent[6]["output"][1], json!({ "type": "input_image", "image_url": "data:image/png;base64,x" }));
    assert!(sent[6]["output"][0]["text"].as_str().unwrap().contains("whole reply"));
}

#[tokio::test]
async fn openai_says_why_it_stopped() {
    let event = |e: &str| vec![b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hel\"}\n\n".to_vec(), format!("data: {e}\n\n").into_bytes()];
    for (e, why) in [
        (r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#, "length limit"),
        (r#"{"type":"response.failed","response":{"error":{"code":"server_error","message":"it broke"},"usage":null}}"#, "it broke"),
        (r#"{"type":"error","code":"x","message":"it went wrong","param":null}"#, "it went wrong"),
        (r#"{"type":"response.in_progress"}"#, "closed"),
    ] {
        let (reply, _) = chat_with(Provider::OpenAI, "200 OK", event(e), false, None).await;
        assert_eq!(reply.text, "Hel");
        assert!(reply.incomplete.as_ref().unwrap().contains(why), "{reply:?}");
    }
    let body = br#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#;
    let (reply, _) = chat_with(Provider::OpenAI, "429 Too Many Requests", vec![body.to_vec()], false, None).await;
    assert!(reply.incomplete.unwrap().starts_with("Not enough OpenAI credit"));
}

#[tokio::test]
async fn anthropic_thinks_and_uses_tools() {
    use serde_json::json;
    let start = |block| json!({ "type": "content_block_start", "index": 0, "content_block": block });
    let delta = |delta| json!({ "type": "content_block_delta", "index": 0, "delta": delta });
    let stop = json!({ "type": "content_block_stop", "index": 0 });
    let first = events(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 4, "cache_creation_input_tokens": 6, "cache_read_input_tokens": 0, "output_tokens": 1 } } }),
        json!({ "type": "ping" }),
        start(json!({ "type": "thinking", "thinking": "", "signature": "" })),
        delta(json!({ "type": "thinking_delta", "thinking": "" })),
        delta(json!({ "type": "signature_delta", "signature": "sig" })),
        stop.clone(),
        start(json!({ "type": "tool_use", "id": "a", "name": "note", "input": {} })),
        delta(json!({ "type": "input_json_delta", "partial_json": "{\"x\"" })),
        delta(json!({ "type": "input_json_delta", "partial_json": ":1}" })),
        stop.clone(),
        start(json!({ "type": "tool_use", "id": "b", "name": "look", "input": {} })),
        stop.clone(),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 2 } }),
        json!({ "type": "message_stop" }),
    ]);
    let second = events(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 10, "output_tokens": 1 } } }),
        start(json!({ "type": "text", "text": "" })),
        delta(json!({ "type": "text_delta", "text": "Next" })),
        delta(json!({ "type": "text_delta", "text": "?" })),
        stop.clone(),
        json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 3 } }),
        json!({ "type": "message_stop" }),
    ]);
    let (reply, asked, ran) = with_tools(Provider::Anthropic, vec![first, second]).await;
    assert_eq!((reply.text.as_str(), reply.incomplete), ("Next?", None));
    let usage = reply.usage.unwrap();
    assert_eq!((usage.prompt_tokens, usage.completion_tokens), (30, 5));
    assert_eq!(ran, ["note {\"x\":1}", "look {}"]);
    assert_eq!(asked[0]["tools"][0], json!({ "name": "note", "description": "d", "input_schema": { "type": "object" } }));
    assert_eq!((&asked[0]["system"], &asked[0]["messages"][0]), (&json!("s"), &json!({ "role": "user", "content": [{ "type": "text", "text": "hi" }] })));
    let sent = asked[1]["messages"].as_array().unwrap();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[1]["content"][0], json!({ "type": "thinking", "thinking": "", "signature": "sig" }));
    assert_eq!(sent[1]["content"][1], json!({ "type": "tool_use", "id": "a", "name": "note", "input": { "x": 1 } }));
    assert_eq!(sent[2]["content"][0], json!({ "type": "tool_result", "tool_use_id": "a", "content": [{ "type": "text", "text": "done" }] }));
    assert_eq!(sent[2]["content"][1]["content"][0]["source"], json!({ "type": "base64", "media_type": "image/png", "data": "x" }));
    assert!(sent[2]["content"][1]["content"][1]["text"].as_str().unwrap().contains("whole reply"));
}

#[tokio::test]
async fn anthropic_says_why_it_stopped() {
    let text = br#"data: {"type":"content_block_start","content_block":{"type":"text","text":""}}

data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}

"#;
    for (e, why) in [
        (r#"{"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":3}}"#, "declined"),
        (r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":3}}"#, "length limit"),
        (r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#, "Overloaded"),
        (r#"{"type":"ping"}"#, "closed"),
    ] {
        let (reply, _) = chat_with(Provider::Anthropic, "200 OK", vec![text.to_vec(), format!("data: {e}\n\n").into_bytes()], false, None).await;
        assert_eq!(reply.text, "Hel");
        assert!(reply.incomplete.as_ref().unwrap().contains(why), "{reply:?}");
    }
    for (status, message, why) in [("401 Unauthorized", "invalid x-api-key", "rejected the API key"), ("400 Bad Request", "Your credit balance is too low", "Not enough Anthropic credit")] {
        let body = format!(r#"{{"type":"error","error":{{"type":"e","message":"{message}"}}}}"#);
        let (reply, _) = chat_with(Provider::Anthropic, status, vec![body.into_bytes()], false, None).await;
        assert!(reply.incomplete.as_ref().unwrap().contains(why), "{reply:?}");
    }
}
