//! The client against a local server that speaks like the real ones.

use bid_core::{provider::{Client, Provider, Reply}, session::{Message, Role}};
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
    let reply = Client::new(provider, base).unwrap().chat("k", "m", None, "s", &history, &cancel, |t| seen.push(t.into())).await;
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
        let reply = client.chat(&key, model, Some(effort), "Be brief.", &history, &CancellationToken::new(), |_| {}).await;
        println!("{model} {effort}: {reply:?}");
        assert!(reply.incomplete.is_none() && !reply.text.contains("thought"));
    }
}
