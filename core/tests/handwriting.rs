//! Reads a page with a real model: `PICTURE=page.png (or .jpg) MODEL=... cargo test -p bid-core --test handwriting -- --ignored --nocapture`
//! `PROVIDER=google` uses Google instead of OpenRouter.

use base64::Engine;
use bid_core::{handwriting, provider::{Client, Provider}};

#[tokio::test]
#[ignore = "needs an API key and costs money"]
async fn a_real_model_reads_a_page() {
    let provider = if std::env::var("PROVIDER").is_ok_and(|p| p == "google") { Provider::Google } else { Provider::OpenRouter };
    let key = provider.key_variables().iter().find_map(|name| std::env::var(name).ok()).expect("an API key");
    let model = std::env::var("MODEL").unwrap_or("anthropic/claude-haiku-5.5".into());
    let picture = std::fs::read(std::env::var("PICTURE").expect("a picture")).unwrap();
    let kind = if picture.starts_with(b"\x89PNG") { "png" } else { "jpeg" };
    let picture = format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(picture));
    let client = Client::new(provider, provider.base_url()).unwrap();
    let reading = handwriting::read(&client, &key, &model, Some("low"), picture).await.unwrap();
    println!("{model}\n{}\n{:?}", reading.text, reading.usage);
}
