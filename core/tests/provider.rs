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
    let mut run = |name: &str, arguments: &str| { ran.push(format!("{name} {arguments}")); ToolResult { text: "done".into(), images: if name == "look" { vec!["data:x".into()] } else { vec![] } } };
    let list = serde_json::json!([{ "type": "function", "function": { "name": "note" } }]);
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
    assert_eq!(asked[1]["messages"][5]["content"][1]["image_url"]["url"], "data:x");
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
