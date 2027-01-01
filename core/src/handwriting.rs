//! Turns a handwritten page into text the student can check before sending it.

use crate::{
    provider::Client,
    session::{Message, Role, Usage},
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

const RULES: &str = include_str!("handwriting.md");

/// Told to the tutor when the pages themselves go with a message.
pub const CONTEXT: &str = "The student's last message was written by hand, and the pictures of the pages come with it. The student has checked the text: where it differs from a picture, the text is right. Use the pictures for drawings and layout.";

#[derive(Debug, Serialize)]
pub struct Reading {
    pub text: String,
    pub usage: Option<Usage>,
}

pub async fn read(client: &Client, key: &str, model: &str, effort: Option<&str>, pictures: Vec<String>) -> Result<Reading, String> {
    let about = match pictures.len() {
        0 | 1 => "The page:".into(),
        n => format!("The page, which is long, in {n} pictures from top to bottom:"),
    };
    let mut page = Message::new(None, Role::User, about);
    page.pictures = pictures;
    let reply = client.chat(key, model, effort, RULES, &[page], None, &CancellationToken::new(), |_| {}).await;
    match reply.incomplete {
        Some(problem) => Err(problem),
        None => Ok(Reading { text: unwrapped(&reply.text).into(), usage: reply.usage }),
    }
}

/// Some models wrap the whole page like code.
fn unwrapped(text: &str) -> &str {
    let text = text.trim();
    let inside = text.strip_prefix("```").and_then(|t| t.split_once('\n')?.1.strip_suffix("```"));
    inside.filter(|t| !t.contains("```")).unwrap_or(text).trim()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_wrapped_page_is_unwrapped() {
        assert_eq!(super::unwrapped("```markdown\n$x$\n```\n"), "$x$");
        assert_eq!(super::unwrapped(" a\n```\nb\n``` "), "a\n```\nb\n```");
    }
}
