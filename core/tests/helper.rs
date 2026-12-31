//! The helper's jobs, with a local server in place of the models.

use bid_core::{
    config::{Defaults, Roles, Settings},
    helper::{self, Job, Kind, Order, Worker},
    library::Library,
    provider::{Client, Provider, ToolResult, Tools},
    session::{Message, Role, Usage},
};
use serde_json::{json, Value};
use std::{fs, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};
use tokio_util::sync::CancellationToken;

type Asked = Arc<Mutex<Vec<Value>>>;

/// Answers each request with the next of these, and keeps what was asked. After the last it hangs.
async fn server(answers: Vec<Value>) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let kept = asked.clone();
    tokio::spawn(async move {
        let mut answers = answers.into_iter();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let body = loop {
                let mut piece = [0; 65536];
                let n = socket.read(&mut piece).await.unwrap();
                data.extend_from_slice(&piece[..n]);
                let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&data[..at]).to_lowercase();
                let long: usize = head.lines().find_map(|l| l.strip_prefix("content-length: ")).unwrap().trim().parse().unwrap();
                if data.len() >= at + 4 + long {
                    break data[at + 4..].to_vec();
                }
            };
            kept.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
            let Some(delta) = answers.next() else {
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            };
            let end = if delta["tool_calls"].is_array() { "tool_calls" } else { "stop" };
            let event = json!({ "choices": [{ "delta": delta, "finish_reason": end }], "usage": { "prompt_tokens": 10, "completion_tokens": 2, "cost": 0.001 } });
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {event}\n\ndata: [DONE]\n\n");
            socket.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    (base, asked)
}

fn call(name: &str, arguments: Value) -> Value {
    json!({ "tool_calls": [{ "index": 0, "id": name, "function": { "name": name, "arguments": arguments.to_string() } }] })
}

fn choice(model: &str) -> Settings {
    Settings { provider: Provider::OpenRouter, model: model.into(), effort: None }
}

fn notes() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    fs::write(vault.join("Gamma.md"), "The unary part gives the length.").unwrap();
    fs::write(vault.join("tree.png"), [1, 2, 3]).unwrap();
    let library = Library::open(Vec::new(), vec![vault], Vec::new(), &dir.path().join("cache"));
    (dir, library)
}

/// As in the app: the tutor's own tool starts the helper, whose tool asks the vision model.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tutor_gets_only_the_report() {
    let (base, asked) = server(vec![
        call("delegate", json!({ "job": "research", "title": "Gamma codes", "brief": "What does the unary part say?" })),
        call("search_files", json!({ "query": "unary" })),
        call("look_at", json!({ "path": "notes/tree.png", "pages": "", "question": "What is drawn?" })),
        json!({ "content": "A tree with 3 leaves" }),
        json!({ "content": "It gives the length (Gamma.md, line 1)." }),
        json!({ "content": "So, what comes after it?" }),
    ])
    .await;
    let (_dir, library) = notes();
    let client = Client::new(Provider::OpenRouter, base).unwrap();
    let cancel = CancellationToken::new();
    let steps = Mutex::new(Vec::new());
    let mut finished = None;
    let list: Value = vec![helper::tools(&[Kind::Research, Kind::Visual]).unwrap()].into();
    // Spawned, as the app's commands are.
    let reply = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(async {
        let mut run = |name: &str, arguments: &str| -> ToolResult {
            assert_eq!(name, "delegate");
            let order: Order = serde_json::from_str(arguments).unwrap();
            assert!(order.job == Kind::Research && !order.yourself);
            let worker = Worker { client: &client, key: "k".into(), choice: choice("cheap") };
            let eye = Worker { client: &client, key: "k".into(), choice: choice("eye") };
            let done = helper::wait(helper::research(&worker, Some(&eye), &library, &order.brief, &cancel, &mut |s| steps.lock().unwrap().push(s.to_string())));
            let report = done.result.clone().unwrap();
            finished = Some(done);
            report.into()
        };
        client.chat("k", "strong", None, "s", &[Message::new(None, Role::User, "hi".into())], Some(Tools { list: &list, run: &mut run }), &cancel, |_| {}).await
    }));
    assert_eq!((reply.text.as_str(), reply.incomplete), ("So, what comes after it?", None));
    let done = finished.unwrap();
    assert_eq!((done.usage.unwrap().prompt_tokens, done.sight.unwrap().prompt_tokens, reply.usage.unwrap().prompt_tokens), (30, 10, 20));
    assert_eq!(done.opened.files, ["notes/tree.png"]);
    let steps = steps.into_inner().unwrap();
    assert_eq!((steps[0].as_str(), steps[2].as_str()), ("Searching for “unary”", "Looking at tree.png"));

    let asked = asked.lock().unwrap();
    let models: Vec<&str> = asked.iter().map(|a| a["model"].as_str().unwrap()).collect();
    assert_eq!(models, ["strong", "cheap", "cheap", "eye", "cheap", "strong"]);
    assert_eq!(asked[1]["messages"][1]["content"], "What does the unary part say?");
    assert!(asked[2].to_string().contains("notes/Gamma.md, line 1"));
    assert!(asked[3].to_string().contains("data:image/png;base64,AQID") && asked[3]["tools"].is_null());
    assert!(asked[4].to_string().contains("3 leaves") && !asked[4].to_string().contains("AQID"));
    let last = asked[5].to_string();
    assert!(last.contains("It gives the length") && !last.contains("3 leaves") && !last.contains("Not done"), "{last}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_the_reply_stops_the_helper() {
    let (base, _) = server(vec![call("search_files", json!({ "query": "unary" }))]).await;
    let (_dir, library) = notes();
    let client = Client::new(Provider::OpenRouter, base).unwrap();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.cancel();
    });
    let since = Instant::now();
    let worker = Worker { client: &client, key: "k".into(), choice: choice("cheap") };
    let done = helper::research(&worker, None, &library, "?", &cancel, &mut |_| {}).await;
    assert_eq!(done.result.unwrap_err(), "Stopped");
    assert!(since.elapsed() < Duration::from_secs(5));
    assert_eq!(done.usage.unwrap().prompt_tokens, 10, "what was used is still counted");
}

/// What changes comes after the chat, and Claude is told what can be reused.
#[tokio::test]
async fn the_chat_can_be_reused() {
    let mut history = vec![Message::new(None, Role::User, "one".into()), Message::new(None, Role::Assistant, "two".into()), Message::new(None, Role::User, "three".into())];
    history[2].context = "MEMORY".into();
    let mark = json!({ "type": "ephemeral" });
    for (provider, model) in [(Provider::OpenRouter, "anthropic/claude-x"), (Provider::OpenRouter, "other/x"), (Provider::Anthropic, "claude-x"), (Provider::OpenAI, "gpt-x")] {
        let (base, asked) = server(vec![json!({ "content": "ok" })]).await;
        Client::new(provider, base).unwrap().chat("k", model, None, "s", &history, None, &CancellationToken::new(), |_| {}).await;
        let asked = asked.lock().unwrap()[0].clone();
        let messages = asked.get("messages").or(asked.get("input")).unwrap().as_array().unwrap();
        let last = messages.last().unwrap()["content"].clone();
        let before = json!([asked["system"], asked["instructions"], messages[..messages.len() - 1]]).to_string();
        assert!(!before.contains("MEMORY") && last.to_string().contains("MEMORY"), "{provider:?}");
        if model.contains("claude") {
            assert_eq!((&asked["cache_control"], &last[0]["cache_control"], &last[0]["text"]), (&mark, &mark, &json!("three")));
            assert!(last[1]["text"].as_str().unwrap().contains("MEMORY") && last[1]["cache_control"].is_null());
        } else {
            assert!(last.as_str().unwrap().starts_with("three\n\n") && !asked.to_string().contains("cache_control"), "{provider:?}");
        }
    }
}

#[test]
fn models_are_kept_with_the_settings_and_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    // What earlier versions wrote.
    fs::create_dir(dir.path().join("config")).unwrap();
    fs::write(dir.path().join("config/settings.json"), r#"{"provider":"google","model":"g"}"#).unwrap();
    let mut settings = Defaults::load(dir.path()).unwrap();
    assert_eq!((settings.tutor.model.as_str(), &settings.roles), ("g", &Roles::default()));
    settings.roles.helper = Some(choice("cheap"));
    settings.save(dir.path()).unwrap();
    let again = Defaults::load(dir.path()).unwrap();
    assert_eq!((again.tutor.model.as_str(), again.roles.helper.unwrap().model.as_str(), again.roles.vision), ("g", "cheap", None));

    let job = |kind, title: &str, failed| Job { kind, title: title.into(), report: format!("about {title}"), failed, by: choice("cheap"), usage: Some(Usage::default()), sight: None, seconds: 3, pages: Vec::new(), files: Vec::new() };
    let mut message = Message::new(None, Role::Assistant, "x".into());
    message.context = "SECRET".into();
    message.jobs = vec![job(Kind::Research, "A", false), job(Kind::Visual, "B", false), job(Kind::Research, "C", true), job(Kind::Look, "D", false)];
    let saved = serde_json::to_string(&message).unwrap();
    assert!(!saved.contains("SECRET"));
    let told = helper::context(&[serde_json::from_str(&saved).unwrap()]);
    assert!(told.contains("about A") && told.contains("about D") && !told.contains("about B") && !told.contains("about C"));
    assert!(told.find("about A") < told.find("about D"));
}
