//! A chat as a Markdown file, written the way Obsidian reads it.

use crate::{
    learner,
    material::PageRef,
    render,
    session::{Kind, Message, Role, Summary},
};
use std::fmt::Write;

pub fn markdown(chat: &Summary, messages: &[Message]) -> String {
    let kind = match chat.kind {
        Kind::Chat => "Chat",
        Kind::Lesson => "Lesson",
        Kind::Review => "Review",
        Kind::Exam => "Exam",
    };
    let day = learner::day(messages.first().map_or(chat.updated, |m| m.time));
    let mut out = format!("# {}\n\n*{kind}, {day}*\n", chat.title);
    for message in messages {
        let who = if message.role == Role::User { "You" } else { "Tutor" };
        let _ = write!(out, "\n---\n\n**{who}**\n\n{}\n", render::with_dollars(message.text.trim()));
        if let Some(exercise) = message.exercise.as_ref().map(|e| e.shown()) {
            let _ = write!(out, "\n**Exercise: {}**\n\n```python\n{}\n```\n", exercise.title, exercise.starter.trim_end());
            for example in exercise.examples {
                let _ = write!(out, "\n- `{}` gives `{}`", example.call, example.expected);
            }
            out.push('\n');
        }
        if let Some(plan) = &message.plan {
            let _ = write!(out, "\n**Proposed plan.** {}", plan.list());
        }
        for visual in &message.visuals {
            let _ = write!(out, "\n*Visual in the app: {}*\n", visual.title);
        }
        if !message.pages.is_empty() {
            let _ = write!(out, "\n*Course pages: {}*\n", pages(&message.pages));
        }
        if let Some(reason) = &message.incomplete {
            let _ = write!(out, "\n*Incomplete: {reason}*\n");
        }
    }
    out
}

fn pages(all: &[PageRef]) -> String {
    let mut files: Vec<(&str, Vec<usize>)> = Vec::new();
    for PageRef { file, page } in all {
        match files.iter_mut().find(|(name, _)| name == file) {
            Some((_, pages)) => pages.push(*page),
            None => files.push((file, vec![*page])),
        }
    }
    let one = |(file, mut pages): (&str, Vec<usize>)| {
        pages.sort();
        pages.dedup();
        format!("{file}, p. {}", pages.iter().map(usize::to_string).collect::<Vec<_>>().join(", "))
    };
    files.into_iter().map(one).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn a_lesson_as_markdown() {
        let ask = Message::new(None, Role::User, "Why \\(x\\)?".into());
        let mut reply = Message::new(Some(ask.id), Role::Assistant, "Because\n\n\\[\ny = 2\n\\]\n\nand `\\(code\\)`".into());
        reply.pages = [("a.pdf", 7), ("b.pdf", 1), ("a.pdf", 2), ("a.pdf", 7)].map(|(file, page)| PageRef { file: file.into(), page }).to_vec();
        reply.incomplete = Some("stopped".into());
        let chat = Summary { id: Uuid::now_v7(), title: "Why x".into(), updated: 0, kind: Kind::Lesson };
        let out = markdown(&chat, &[ask, reply]);
        assert!(out.starts_with("# Why x\n\n*Lesson, 20"), "{out}");
        assert!(out.contains("**You**\n\nWhy $x$?\n"), "{out}");
        assert!(out.contains("**Tutor**\n\nBecause\n\n$$\ny = 2\n$$\n\nand `\\(code\\)`\n"), "{out}");
        assert!(out.contains("*Course pages: a.pdf, p. 2, 7; b.pdf, p. 1*"), "{out}");
        assert!(out.contains("*Incomplete: stopped*"), "{out}");
    }
}
