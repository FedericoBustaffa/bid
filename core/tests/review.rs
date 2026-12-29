//! A review of an invented note with a real model, to read and judge:
//! `COURSE_DIR=... PROVIDER=openrouter MODEL=... EFFORT=low cargo test -p bid-core --test review -- --ignored --nocapture`

use bid_core::{
    config::{DEFAULT_TUTOR, REVIEW},
    material::{Material, Reading},
    notes,
    provider::{Client, Provider, Tools},
    session::{Message, Role},
};
use tokio_util::sync::CancellationToken;

/// Wrong on purpose: which part is unary, the length, and the claim about large numbers.
const NOTE: &str = r"Elias gamma is a **prefix-free code** for positive integers, see [[UnaryCode]].

To encode $x$, write $x$ in unary and then its binary representation without the leading one. For example $\gamma(5) = 00101$.

The length of the code is $\lceil \log_2 x \rceil + 1$ bits, so it is very good for big numbers.

> [!example]
> $\gamma(1) = 1$

It is used for compress d-gaps in the [[PostingLists|posting lists]].
";
const EDITED: &str = "The length of the code is $2\\lfloor \\log_2 x \\rfloor + 1$ bits, so it is good for small numbers.";

#[tokio::test]
#[ignore = "uses a real key and costs a little"]
async fn a_real_review() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let provider = Provider::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(&var("PROVIDER"))).unwrap_or_default();
    let key = provider.key_variables().iter().find_map(|v| std::env::var(v).ok()).expect("a key in the environment");
    let client = Client::new(provider, provider.base_url()).unwrap();
    let edited: String = NOTE.lines().map(|l| if l.starts_with("The length") { EDITED } else { l }).collect::<Vec<_>>().join("\n");
    let (mut history, mut pages, mut cost) = (Vec::<Message>::new(), Vec::new(), 0.0);
    for (note, said) in [(NOTE, "Review this note."), (&edited, "I changed the length, is it right now?")] {
        println!("\n>>> {said}\n");
        history.push(Message::new(history.last().map(|m| m.id), Role::User, said.into()));
        let course = Material::open(var("COURSE_DIR").as_ref(), std::env::temp_dir().join("bid-lesson-test")).ok();
        let mut reading = Reading::new(course, linked(), pages.clone());
        let list = reading.tools(true).into();
        let rules = format!("{DEFAULT_TUTOR}\n\n{REVIEW}\n\n{}\n\n{}", reading.context(), notes::context("Notes/EliasGamma.md", note));
        let mut run = |name: &str, arguments: &str| {
            println!("[{name} {arguments}]");
            reading.run(name, arguments).unwrap_or_else(|| "There is no such tool".to_string().into())
        };
        let tools = Tools { list: &list, run: &mut run };
        let reply = client.chat(&key, &var("MODEL"), Some(&var("EFFORT")), &rules, &history, Some(tools), &CancellationToken::new(), |_| {}).await;
        println!("{}", reply.text);
        assert_eq!(reply.incomplete, None);
        cost += reply.usage.and_then(|u| u.cost).unwrap_or(0.0);
        pages.extend(reading.pages);
        history.push(Message::new(history.last().map(|m| m.id), Role::Assistant, reply.text));
    }
    println!("\ncost ${cost:.4}");
}

/// `FILES`, separated by commas, as if the student had linked them.
fn linked() -> Vec<String> {
    std::env::var("FILES").unwrap_or_default().split(',').filter(|f| !f.is_empty()).map(Into::into).collect()
}
