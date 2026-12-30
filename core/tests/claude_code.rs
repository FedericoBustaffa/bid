use bid_core::{
    claude_code::Setup,
    provider::{tool, Client, Provider, Tools},
    session::{Message, Role},
};
use serde_json::{json, Value};

/// Uses the real `claude` and a little of what it is billed to:
/// `cargo test -p bid-core --test claude_code -- --ignored`.
#[tokio::test]
#[ignore = "needs a signed-in claude"]
async fn the_real_program_uses_our_tools() {
    let program = Setup::default().program().expect("claude installed");
    let program = program.to_str().unwrap();
    let base = tempfile::tempdir().unwrap();
    let client = Client::new(Provider::ClaudeCode, base.path().to_str().unwrap()).unwrap();
    let models = client.models(Some(program)).await.unwrap();
    let model = models.iter().find(|m| m.id == "haiku").unwrap();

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
    let left: Vec<_> = std::fs::read_dir(base.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["work"], "the folder of the reply is removed");

    // Without tools, with a picture, and with a message that looks like a command.
    let mut asked = Message::new(None, Role::User, "/clear - what colour is the picture? One word.".into());
    // A red square of 8 by 8 pixels.
    asked.pictures = vec!["data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR4nGP4z8CAFWEXHbQSACj/P8Fu7N9hAAAAAElFTkSuQmCC".into()];
    let reply = client.chat(program, &model.id, None, "You are a tutor.", &[asked], None, &Default::default(), |_| {}).await;
    assert_eq!(reply.incomplete, None, "{}", reply.text);
    assert!(reply.text.to_lowercase().contains("red"), "{}", reply.text);
}
