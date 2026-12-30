//! Markdown to HTML, with LaTeX math kept apart from Markdown.
//!
//! Math is cut out of the source before Markdown sees it, because Markdown would
//! otherwise eat backslashes, underscores and pipes inside formulas. Each formula
//! becomes `<span class="math" data-tex="...">`, which the interface hands to KaTeX.

use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd, TextMergeStream};

// Private-use characters that delimit a formula's index in the Markdown source.
const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

struct Formula {
    raw: String,
    tex: String,
    display: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// A finished message.
    Complete,
    /// A reply still arriving: an unfinished formula is hidden, not shown as source.
    Streaming,
    /// Typed by the user: line breaks are kept.
    Typed,
}

pub fn render(source: &str, mode: Mode) -> String {
    let source = source.replace([OPEN, CLOSE], "").replace("\r\n", "\n");
    let (markdown, formulas) = extract_math(&source, mode == Mode::Streaming);

    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut events = Vec::new();
    let mut in_code_block = false;
    for event in TextMergeStream::new(Parser::new_ext(&markdown, options)) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code_block = true;
                events.push(Event::Start(Tag::CodeBlock(kind)));
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                events.push(Event::End(TagEnd::CodeBlock));
            }
            Event::Text(text) if in_code_block => events.push(Event::Text(restore(&text, &formulas).into())),
            Event::Code(text) => events.push(Event::Code(restore(&text, &formulas).into())),
            // Raw HTML from a model is shown as text, never executed.
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => push_text(&text, &formulas, &mut events),
            // Remote images would be fetched without asking, so they become links.
            Event::Start(Tag::Link { link_type, dest_url, title, id })
            | Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                events.push(Event::Start(Tag::Link {
                    link_type,
                    dest_url: safe_url(restore(&dest_url, &formulas)).into(),
                    title: restore(&title, &formulas).into(),
                    id,
                }));
            }
            Event::End(TagEnd::Image) => events.push(Event::End(TagEnd::Link)),
            Event::SoftBreak if mode == Mode::Typed => events.push(Event::HardBreak),
            other => events.push(other),
        }
    }
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter());
    out
}

/// The same Markdown with every formula between dollars, the only form Obsidian knows.
pub fn with_dollars(source: &str) -> String {
    let source = source.replace([OPEN, CLOSE], "").replace("\r\n", "\n");
    let (markdown, formulas) = extract_math(&source, false);
    let write = |f: &Formula| match f.raw.get(2..f.raw.len().saturating_sub(2)) {
        Some(body) if f.raw.starts_with("\\[") => format!("$${body}$$"),
        Some(_) if f.raw.starts_with("\\(") => format!("${}$", f.tex),
        _ => f.raw.clone(),
    };
    let piece = |piece| match piece {
        Piece::Text(t) => t.to_string(),
        Piece::Formula(index) => formulas.get(index).map_or(String::new(), write),
    };
    pieces(&markdown).into_iter().map(piece).collect()
}

pub fn is_safe_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme))
}

fn safe_url(url: String) -> String {
    if is_safe_url(&url) { url } else { String::new() }
}

/// Splits text at placeholders, turning each into the formula's HTML.
fn push_text<'a>(text: &str, formulas: &[Formula], events: &mut Vec<Event<'a>>) {
    for piece in pieces(text) {
        match piece {
            Piece::Text(t) => events.push(Event::Text(CowStr::from(t.to_string()))),
            Piece::Formula(index) => {
                if let Some(f) = formulas.get(index) {
                    let tex = escape(&f.tex);
                    let display = if f.display { " data-display=\"1\"" } else { "" };
                    let html = format!("<span class=\"math\" data-tex=\"{tex}\"{display}>{tex}</span>");
                    events.push(Event::InlineHtml(html.into()));
                }
            }
        }
    }
}

/// Puts the original source back, for places where it wasn't math after all.
fn restore(text: &str, formulas: &[Formula]) -> String {
    pieces(text)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(t) => t,
            Piece::Formula(index) => formulas.get(index).map_or("", |f| f.raw.as_str()),
        })
        .collect()
}

enum Piece<'a> {
    Text(&'a str),
    Formula(usize),
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len_utf8()..];
        let Some(end) = after.find(CLOSE) else { break };
        if start > 0 {
            out.push(Piece::Text(&rest[..start]));
        }
        if let Ok(index) = after[..end].parse() {
            out.push(Piece::Formula(index));
        }
        rest = &after[end + CLOSE.len_utf8()..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn extract_math(src: &str, streaming: bool) -> (String, Vec<Formula>) {
    let mut out = String::with_capacity(src.len());
    let mut formulas = Vec::new();
    let mut i = 0;
    let mut line_start = true;

    while i < src.len() {
        let rest = &src[i..];
        if line_start {
            if let Some(len) = fenced_block(rest) {
                out.push_str(&rest[..len]);
                i += len;
                continue; // a fenced block ends at a line start, or at the end
            }
        }
        line_start = false;

        let c = rest.chars().next().unwrap();
        match c {
            '\n' => {
                out.push(c);
                i += 1;
                line_start = true;
            }
            '`' => {
                let len = code_span(rest);
                out.push_str(&rest[..len]);
                i += len;
            }
            '\\' | '$' => match math_at(rest, streaming) {
                Found::Formula { len, open, close, display } => {
                    let line = src[..i].rfind('\n').map_or(0, |n| n + 1);
                    let quoted = src[line..i].trim_start().starts_with('>');
                    let body = &rest[open..len - close];
                    let tex = if quoted { strip_quotes(body) } else { body.to_string() };
                    out.push_str(&format!("{OPEN}{}{CLOSE}", formulas.len()));
                    formulas.push(Formula { raw: rest[..len].to_string(), tex: tex.trim().to_string(), display });
                    i += len;
                }
                Found::Unfinished => {
                    out.push('…');
                    break;
                }
                Found::Text(len) => {
                    out.push_str(&rest[..len]);
                    i += len;
                }
            },
            _ => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    (out, formulas)
}

enum Found {
    Formula { len: usize, open: usize, close: usize, display: bool },
    Unfinished,
    Text(usize),
}

fn math_at(rest: &str, streaming: bool) -> Found {
    let paragraph = &rest[..paragraph_end(rest)];
    // Only the last paragraph can still be waiting for more text.
    let open_ended = streaming && paragraph.len() == rest.len();

    for (open, close, display) in [("\\(", "\\)", false), ("\\[", "\\]", true), ("$$", "$$", true)] {
        if !rest.starts_with(open) {
            continue;
        }
        return match find_close(&paragraph[open.len()..], close, open_ended) {
            Some(0) => Found::Text(open.len()),
            Some(at) => Found::Formula { len: open.len() + at + close.len(), open: open.len(), close: close.len(), display },
            None if open_ended => Found::Unfinished,
            None => Found::Text(open.len()),
        };
    }

    if rest.starts_with('\\') {
        return match rest[1..].chars().next() {
            Some(next) if next.is_ascii_punctuation() => Found::Text(1 + next.len_utf8()),
            Some(_) => Found::Text(1),
            None if streaming => Found::Unfinished,
            None => Found::Text(1),
        };
    }

    // A single dollar: could be math or a price. Pandoc's rule tells them apart:
    // no space just inside the dollars, and no digit right after the closing one.
    let body = &paragraph[1..];
    let first = body.chars().next();
    if first.is_none() && open_ended {
        return Found::Unfinished;
    }
    if first.map_or(true, char::is_whitespace) {
        return Found::Text(1);
    }
    match find_close(body, "$", open_ended) {
        Some(at) => {
            let space_before = body[..at].ends_with(char::is_whitespace);
            let digit_after = body[at + 1..].starts_with(|c: char| c.is_ascii_digit());
            if space_before || digit_after {
                Found::Text(1)
            } else {
                Found::Formula { len: at + 2, open: 1, close: 1, display: false }
            }
        }
        None if open_ended && !first.unwrap().is_ascii_digit() => Found::Unfinished,
        None => Found::Text(1),
    }
}

/// Finds a closing delimiter, skipping escaped characters and code. While a reply
/// is arriving, a backtick with no partner yet is taken as code still being written.
fn find_close(text: &str, needle: &str, open_ended: bool) -> Option<usize> {
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(needle) {
            return Some(i);
        }
        if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let len = code_span(rest);
            if len == ticks && open_ended {
                return None;
            }
            i += len;
            continue;
        }
        let mut chars = rest.chars();
        i += chars.next().unwrap().len_utf8();
        if rest.starts_with('\\') {
            i += chars.next().map_or(0, char::len_utf8);
        }
    }
    None
}

/// Where the first blank line starts, or the end of the text.
fn paragraph_end(text: &str) -> usize {
    let mut from = 0;
    while let Some(n) = text[from..].find('\n') {
        let next = from + n + 1;
        let line = text[next..].split('\n').next().unwrap();
        if line.trim().is_empty() && next + line.len() < text.len() {
            return from + n;
        }
        from = next;
    }
    text.len()
}

fn strip_quotes(tex: &str) -> String {
    tex.split('\n')
        .map(|line| line.trim_start().strip_prefix('>').unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Length of the code span starting here, or of the backticks if it never closes.
fn code_span(rest: &str) -> usize {
    let ticks = rest.len() - rest.trim_start_matches('`').len();
    let paragraph = &rest[..paragraph_end(rest)];
    let mut i = ticks;
    while let Some(n) = paragraph[i..].find('`') {
        let start = i + n;
        let run = paragraph[start..].len() - paragraph[start..].trim_start_matches('`').len();
        i = start + run;
        if run == ticks {
            return i;
        }
    }
    ticks
}

/// Length of the fenced code block starting at this line, if there is one.
fn fenced_block(rest: &str) -> Option<usize> {
    let mut lines = rest.split_inclusive('\n');
    let first = lines.next()?;
    let (marker, width, info) = fence(first)?;
    if marker == '`' && info.contains('`') {
        return None;
    }
    let mut len = first.len();
    for line in lines {
        len += line.len();
        if let Some((m, w, info)) = fence(line) {
            if m == marker && w >= width && info.trim().is_empty() {
                break;
            }
        }
    }
    Some(len)
}

fn fence(line: &str) -> Option<(char, usize, &str)> {
    // Fences may sit inside quotes and lists.
    let mut text = line.trim_start_matches([' ', '\t', '>']);
    for bullet in ["- ", "* ", "+ "] {
        text = text.strip_prefix(bullet).unwrap_or(text).trim_start_matches(' ');
    }
    let marker = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = text.trim_start_matches(marker);
    let width = text.len() - info.len();
    (width >= 3).then_some((marker, width, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(s: &str) -> String {
        render(s, Mode::Complete)
    }
    fn live(s: &str) -> String {
        render(s, Mode::Streaming)
    }
    fn inline(tex: &str) -> String {
        format!("<span class=\"math\" data-tex=\"{tex}\">{tex}</span>")
    }
    fn block(tex: &str) -> String {
        format!("<span class=\"math\" data-tex=\"{tex}\" data-display=\"1\">{tex}</span>")
    }

    #[test]
    fn every_delimiter() {
        assert_eq!(done("a $x$ b"), format!("<p>a {} b</p>\n", inline("x")));
        assert_eq!(done(r"a \(x\) b"), format!("<p>a {} b</p>\n", inline("x")));
        assert_eq!(done("$$\nx\n$$"), format!("<p>{}</p>\n", block("x")));
        assert_eq!(done("\\[\nx\n\\]"), format!("<p>{}</p>\n", block("x")));
    }

    #[test]
    fn markdown_leaves_formulas_alone() {
        assert!(done(r"$a_1 * b_2 * c_1$ and $a_{ij}_k$").contains(&inline("a_1 * b_2 * c_1")));
        // A new line at each relation, as handwriting is written down, doesn't end the formula.
        assert_eq!(done("$$\na = b\n= c\n- d\n$$"), format!("<p>{}</p>\n", block("a = b\n= c\n- d")));
        assert!(done("$$\n\\begin{align*}\na &= b \\\\\n&= c\n\\end{align*}\n$$").contains("a &amp;= b \\\\\n&amp;= c"));
        assert!(done("$$\\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}$$").contains(r"1 &amp; 2 \\ 3"));
        assert!(done("| a | b |\n|---|---|\n| $|x|$ | $P(A|B)$ |").contains(&inline("P(A|B)")));
        assert!(done("**$x$** b").contains(&format!("<strong>{}</strong>", inline("x"))));
    }

    #[test]
    fn prices_are_not_math() {
        for text in ["It costs $5 and $10.", "From $5-$10 a month", "Just $5", "a $ b $ c", r"\$5 and \$6"] {
            let html = done(text);
            assert!(!html.contains("math"), "{html}");
            assert!(html.contains('$'), "{html}");
        }
        let mixed = done("Pay $5 for $n$ items");
        assert!(mixed.contains("$5 for") && mixed.contains(&inline("n")), "{mixed}");
    }

    #[test]
    fn code_is_not_math() {
        assert_eq!(done("`$x$`"), "<p><code>$x$</code></p>\n");
        assert_eq!(done("`` a ` $x$ ``"), "<p><code>a ` $x$</code></p>\n");
        assert!(done("```sh\necho $HOME $PATH$\n```\n$x$").contains("echo $HOME $PATH$"));
        assert!(done("```sh\necho $HOME $PATH$\n```\n$x$").contains(&inline("x")));
        assert!(done("- item\n  ```\n  $a$\n  ```").contains("$a$\n</code>"));
        // Indented code is only recognised by Markdown itself.
        assert!(done("text\n\n    $a$ \\(b\\)\n").contains("$a$ \\(b\\)"));
    }

    #[test]
    fn a_price_does_not_pair_with_a_dollar_in_code() {
        let text = "A course is $10. Use `$HOME` for $n$ files";
        let html = done(text);
        assert!(html.contains("$10. Use <code>$HOME</code>") && html.contains(&inline("n")), "{html}");
        for (end, _) in text.char_indices().filter(|(end, _)| *end < text.len() - 8) {
            assert!(!live(&text[..end]).contains("math"), "{}", &text[..end]);
        }
    }

    #[test]
    fn formulas_stay_inside_a_paragraph() {
        let html = done("open $x here\n\nclose y$ there");
        assert!(!html.contains("math"), "{html}");
    }

    #[test]
    fn quoted_display_math() {
        assert!(done("> $$\n> x\n> $$").contains(&block("x")));
    }

    #[test]
    fn unfinished_formulas_are_hidden_while_streaming() {
        for text in ["so $\\frac{a}{b", "so $$\nx = ", "so \\[ x", "so \\(x", "so $", "so \\", "so $$x$"] {
            assert_eq!(live(text), "<p>so …</p>\n", "{text}");
        }
        assert_eq!(live("only $5 left"), "<p>only $5 left</p>\n");
        assert!(live("so $x$ and").contains(&inline("x")));
    }

    #[test]
    fn no_dollar_ever_flashes_while_a_reply_arrives() {
        let text = "Let $w_t$ be the weights:\n\n$$\nw_{t+1} = w_t - \\eta \\nabla L(w_t)\n$$\n\nwith \\(\\eta > 0\\).";
        for (end, _) in text.char_indices() {
            let html = live(&text[..end]);
            assert!(!html.contains('$') && !html.contains("\\("), "{html}");
        }
        assert!(!done(text).contains('$'));
    }

    #[test]
    fn model_html_and_links_are_harmless() {
        assert!(!done("<script>alert(1)</script>\n\na <img src=x onerror=y>").contains("<script"));
        assert!(!done("a <img src=x onerror=y>").contains("<img"));
        assert!(!done("[a](javascript:alert)").contains("javascript"));
        assert!(!done("![a](https://example.com/a.png)").contains("<img"));
        assert!(done("$\"><script>$").contains("&quot;&gt;&lt;script&gt;"));
    }

    #[test]
    fn odd_input_does_not_panic() {
        for text in ["", "$", "$$", "$$$", "$$$$", "\\", "\\(", "`", "```", "~~~\n", "é$é$é", "\u{E000}9\u{E001}", "$x\\"] {
            done(text);
            live(text);
        }
    }
}
