//! Reads a page with a real model: `PICTURE=page.png (or .jpg, or several with commas, for a long page) MODEL=... cargo test -p bid-core --test handwriting -- --ignored --nocapture`
//! `PROVIDER=google`, `openai` or `anthropic` uses that one instead of OpenRouter.

use base64::Engine;
use bid_core::{handwriting, provider::{Client, Provider}};

#[tokio::test]
#[ignore = "needs an API key and costs money"]
async fn a_real_model_reads_a_page() {
    let provider = Provider::ALL.into_iter().find(|p| std::env::var("PROVIDER").is_ok_and(|name| p.name().eq_ignore_ascii_case(&name))).unwrap_or_default();
    let key = provider.key_variables().iter().find_map(|name| std::env::var(name).ok()).expect("an API key");
    let model = std::env::var("MODEL").unwrap_or("anthropic/claude-haiku-5.5".into());
    let pictures = std::env::var("PICTURE").expect("a picture").split(',').map(|path| {
        let picture = std::fs::read(path).unwrap();
        let kind = if picture.starts_with(b"\x89PNG") { "png" } else { "jpeg" };
        format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(picture))
    }).collect();
    let client = Client::new(provider, std::env::var("BASE").unwrap_or(provider.base_url().into())).unwrap();
    let reading = handwriting::read(&client, &key, &model, Some("low"), pictures).await.unwrap();
    println!("{model}\n{}\n{:?}", reading.text, reading.usage);
}
