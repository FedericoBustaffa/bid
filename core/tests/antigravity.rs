use bid_core::{
    antigravity::Setup,
    provider::{tool, Client, Provider, Tools},
    session::{Message, Role},
};
use serde_json::{json, Value};

/// Uses the real `agy` and some of its quota: `cargo test -p bid-core --test antigravity -- --ignored`.
#[tokio::test]
#[ignore = "needs a signed-in agy"]
async fn the_real_program_uses_our_tools() {
    let program = Setup::default().program().expect("agy installed");
    let program = program.to_str().unwrap();
    let base = tempfile::tempdir().unwrap();
    let client = Client::new(Provider::Antigravity, base.path().to_str().unwrap()).unwrap();
    let models = client.models(Some(program)).await.unwrap();
    let model = models.iter().find(|m| m.efforts.iter().any(|e| e == "low")).unwrap();

    let list = Value::Array(vec![tool("secret_word", "Gives the secret word.", json!({}), &[])]);
    let mut called = Vec::new();
    let mut run = |name: &str, _: &str| {
        called.push(name.to_string());
        "The secret word is PINEAPPLE.".to_string().into()
    };
    let history = [
        Message::new(None, Role::User, "My favourite colour is teal.".into()),
        Message::new(None, Role::Assistant, "Noted.".into()),
        Message::new(None, Role::User, "Get the secret word with your tool, then tell me it and my favourite colour.".into()),
    ];
    let tools = Some(Tools { list: &list, run: &mut run });
    let reply = client.chat(program, &model.id, Some("low"), "You are a tutor.", &history, tools, &Default::default(), |_| {}).await;
    assert_eq!(reply.incomplete, None, "{}", reply.text);
    assert_eq!(called, ["secret_word"]);
    let text = reply.text.to_lowercase();
    assert!(text.contains("pineapple") && text.contains("teal"), "{text}");
    let usage = reply.usage.expect("usage");
    assert!(usage.prompt_tokens > 0 && usage.context > 0 && usage.limit > usage.context, "{usage:?}");
    assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0, "folders are removed");
}
