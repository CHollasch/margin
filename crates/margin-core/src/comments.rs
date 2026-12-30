//! The `.md.comments` format: readable text first, with one line of bookkeeping per comment.
//!
//! Parsing never fails. Anything unrecognised is kept and written back.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Resolved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub id: u32,
    pub status: Status,
    /// The commented source text, with `\n` line endings.
    pub quote: String,
    /// First and last line, counted from 1. Zero when unknown.
    pub lines: (u32, u32),
    /// Nearest heading above the passage.
    pub section: Option<String>,
    pub body: String,
    pub meta: Meta,
    /// Heading fields this version does not understand.
    pub other_fields: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// Text just before and after the passage, used to find it again.
    pub before: String,
    pub after: String,
    /// Byte offset of the passage when last seen.
    pub start: usize,
    pub created: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommentFile {
    /// Text above the first comment, other than the standard introduction.
    pub head: String,
    pub comments: Vec<Comment>,
}

const SEP: &str = " · ";
const META_OPEN: &str = "<!-- margin ";
const META_CLOSE: &str = " -->";

fn introduction(name: &str) -> String {
    format!(
        "# Comments on {name}\n\n\
         Each block below is one comment: the quoted passage from {name}, then the comment on it.\n\
         Once a comment is dealt with, change `open` to `resolved` in its heading. To reply, add a line \
         starting with `Claude:` under the comment. Line numbers are from when it was saved; search for \
         the quote if they have moved.\n"
    )
}

impl CommentFile {
    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.head.is_empty()
    }

    pub fn next_id(&self) -> u32 {
        self.comments.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }

    pub fn to_text(&self, name: &str) -> String {
        let mut out = String::new();
        if !self.head.starts_with("# Comments on ") {
            out.push_str(&introduction(name));
        }
        if !self.head.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&self.head);
            out.push('\n');
        }
        for c in &self.comments {
            out.push('\n');
            write_comment(&mut out, c);
        }
        out
    }
}

fn write_comment(out: &mut String, c: &Comment) {
    let status = if c.status == Status::Open { "open" } else { "resolved" };
    let _ = write!(out, "## c{}{SEP}{status}", c.id);
    match c.lines {
        (0, _) => {}
        (a, b) if a >= b => drop(write!(out, "{SEP}line {a}")),
        (a, b) => drop(write!(out, "{SEP}lines {a}-{b}")),
    }
    for field in &c.other_fields {
        let _ = write!(out, "{SEP}{field}");
    }
    if let Some(section) = &c.section {
        let _ = write!(out, "{SEP}\"{section}\"");
    }
    out.push('\n');
    if !c.quote.is_empty() {
        for line in c.quote.split('\n') {
            out.push_str(if line.is_empty() { ">" } else { "> " });
            out.push_str(line);
            out.push('\n');
        }
    }
    for line in c.body.split('\n') {
        if is_special(line.trim_start_matches('\\')) {
            out.push('\\');
        }
        out.push_str(line);
        out.push('\n');
    }
    // `<` and `>` are escaped so that the context can never end the HTML comment early.
    let json = serde_json::to_string(&c.meta).unwrap_or_default().replace('<', "\\u003c").replace('>', "\\u003e");
    let _ = writeln!(out, "{META_OPEN}{json}{META_CLOSE}");
}

/// Lines with a meaning in this format. In a comment's own text they get a leading `\`.
fn is_special(line: &str) -> bool {
    line.starts_with('>') || line.starts_with("## c") || line.starts_with(META_OPEN.trim_end())
}

fn parse_heading(line: &str) -> Option<Comment> {
    let rest = line.strip_prefix("## c")?.trim_end();
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let id = rest[..digits].parse().ok()?;
    let mut rest = match &rest[digits..] {
        "" => "",
        r => r.strip_prefix(SEP)?,
    };
    let mut c = Comment {
        id,
        status: Status::Open,
        quote: String::new(),
        lines: (0, 0),
        section: None,
        body: String::new(),
        meta: Meta::default(),
        other_fields: Vec::new(),
    };
    let mut first = true;
    while !rest.is_empty() {
        // The section comes last and may itself contain the separator.
        if rest.len() > 1 && rest.starts_with('"') && rest.ends_with('"') {
            c.section = Some(rest[1..rest.len() - 1].to_string());
            break;
        }
        let (field, tail) = rest.split_once(SEP).unwrap_or((rest, ""));
        rest = tail;
        if std::mem::take(&mut first) {
            match field.trim().to_ascii_lowercase().as_str() {
                "open" => continue,
                "resolved" | "done" | "closed" | "fixed" => {
                    c.status = Status::Resolved;
                    continue;
                }
                _ => {}
            }
        }
        match parse_lines(field) {
            Some(lines) => c.lines = lines,
            None => c.other_fields.push(field.to_string()),
        }
    }
    Some(c)
}

fn parse_lines(field: &str) -> Option<(u32, u32)> {
    let numbers = field.strip_prefix("lines ").or_else(|| field.strip_prefix("line "))?;
    let (a, b) = numbers.split_once('-').unwrap_or((numbers, numbers));
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

pub fn parse(text: &str) -> CommentFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let mut head = Vec::new();
    let mut comments: Vec<Comment> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let mut in_quote = false;

    fn finish(comments: &mut [Comment], body: &mut Vec<&str>) {
        if let Some(c) = comments.last_mut() {
            c.body = trim_blank_lines(&body.join("\n")).to_string();
        }
        body.clear();
    }

    for line in text.split('\n') {
        if let Some(c) = parse_heading(line) {
            finish(&mut comments, &mut body);
            comments.push(c);
            in_quote = true;
            continue;
        }
        let Some(c) = comments.last_mut() else {
            head.push(line);
            continue;
        };
        if in_quote {
            if let Some(q) = line.strip_prefix('>') {
                if !c.quote.is_empty() {
                    c.quote.push('\n');
                }
                c.quote.push_str(q.strip_prefix(' ').unwrap_or(q));
                continue;
            }
            in_quote = line.trim().is_empty() && c.quote.is_empty();
        }
        let meta = line.trim_end().strip_prefix(META_OPEN).and_then(|l| l.strip_suffix(META_CLOSE));
        if let Some(meta) = meta.and_then(|json| serde_json::from_str(json).ok()) {
            c.meta = meta;
            continue;
        }
        body.push(match line.strip_prefix('\\') {
            Some(rest) if is_special(rest.trim_start_matches('\\')) => rest,
            _ => line,
        });
    }
    finish(&mut comments, &mut body);

    // A copied block would otherwise make two comments answer to one id.
    let mut seen = HashSet::new();
    let mut next = comments.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    for c in &mut comments {
        if !seen.insert(c.id) {
            c.id = next;
            next += 1;
        }
    }

    let head = head.join("\n");
    let head = trim_blank_lines(&head);
    let name = head.strip_prefix("# Comments on ").and_then(|h| h.split('\n').next()).unwrap_or("");
    let head = head.strip_prefix(introduction(name).trim_end()).map(trim_blank_lines).unwrap_or(head);
    CommentFile { head: head.to_string(), comments }
}

/// Removes blank lines at both ends, keeping the indentation of the first line.
pub fn trim_blank_lines(s: &str) -> &str {
    let s = s.trim_end();
    let first = s.len() - s.trim_start().len();
    let start = s[..first].rfind('\n').map_or(0, |i| i + 1);
    &s[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Comment {
        Comment {
            id: 1,
            status: Status::Open,
            quote: "we'll migrate all users at once".into(),
            lines: (42, 44),
            section: Some("Rollout".into()),
            body: "Too risky, do this in stages.".into(),
            meta: Meta { before: "overnight, ".into(), after: " during".into(), start: 1203, created: "2026-12-29T09:14:00Z".into(), extra: Map::new() },
            other_fields: vec![],
        }
    }

    fn file(comments: Vec<Comment>) -> CommentFile {
        CommentFile { head: String::new(), comments }
    }

    #[test]
    fn exact_text() {
        let text = file(vec![sample()]).to_text("plan.md");
        assert!(text.starts_with("# Comments on plan.md\n\nEach block below is one comment"));
        assert!(text.ends_with(
            "\n\n## c1 · open · lines 42-44 · \"Rollout\"\n> we'll migrate all users at once\nToo risky, do this in stages.\n\
             <!-- margin {\"before\":\"overnight, \",\"after\":\" during\",\"start\":1203,\"created\":\"2026-12-29T09:14:00Z\"} -->\n"
        ), "{text}");
    }

    #[test]
    fn round_trip() {
        let mut nasty = sample();
        nasty.body = "> quoted\n## c2 · open\n\n\\\n\\> two\n<!-- margin {} -->\n## Fine\n  end".into();
        nasty.quote = "a\n\n> b\n## c9 · open".into();
        nasty.section = Some("Say \"hi\" · now".into());
        nasty.meta.before = "x --> <!-- y\n".into();
        nasty.lines = (7, 7);
        let mut second = sample();
        second.id = 2;
        second.status = Status::Resolved;
        second.section = None;
        let f = file(vec![nasty, second]);
        let text = f.to_text("a b.md");
        assert_eq!(parse(&text), f, "{text}");
        assert_eq!(parse(&text.replace('\n', "\r\n")), f);
    }

    #[test]
    fn tolerates_hand_edits() {
        let f = parse("## c1 · resolved\r\n\r\n> q\r\n\r\nbody\r\n\r\n\r\nmore\r\n\r\n## c4\n> only a quote\n## c4 · Done · line 3\nno quote");
        assert_eq!(f.comments.len(), 3);
        assert_eq!((f.comments[0].status, f.comments[0].quote.as_str(), f.comments[0].body.as_str()), (Status::Resolved, "q", "body\n\n\nmore"));
        assert_eq!((f.comments[2].id, f.comments[2].status, f.comments[2].lines), (5, Status::Resolved, (3, 3)));
    }

    #[test]
    fn keeps_unknown_text() {
        let mut text = file(vec![sample()]).to_text("plan.md");
        text = text.replace("\"start\"", "\"colour\":\"red\",\"start\"").replace("## c1 · open · ", "Stray note.\n\n## c1 · open · urgent · ");
        text.push_str("Claude: staged it.\n<!-- margin {broken -->\n");
        let once = parse(&text);
        assert_eq!(once.head, "Stray note.");
        assert_eq!(once.comments[0].body, "Too risky, do this in stages.\nClaude: staged it.\n<!-- margin {broken -->");
        let again = once.to_text("plan.md");
        assert_eq!(parse(&again), once);
        assert!(again.contains("\"colour\":\"red\"") && again.contains(" · urgent · ") && again.contains("Stray note."));
        assert_eq!(again.matches("# Comments on").count(), 1);
    }
}
