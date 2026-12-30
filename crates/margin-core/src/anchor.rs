//! Describing a passage when it is commented on, and finding it again after the file changes.

use crate::comments::{Comment, Meta, Status};
use crate::render::{options, plain_text};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::ops::Range;

/// Characters of surrounding text stored on each side.
const CONTEXT: usize = 40;
/// Matching letters of context needed before a short or repeated passage is trusted.
const ENOUGH: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    Found(Range<usize>),
    /// The passage was reworded, but the text around it is still there.
    Changed(Range<usize>),
    Lost,
}

pub struct Passage {
    pub range: Range<usize>,
    pub quote: String,
    pub lines: (u32, u32),
    pub section: Option<String>,
    pub before: String,
    pub after: String,
}

/// `range` must lie on character boundaries. Surrounding whitespace is dropped.
pub fn describe(source: &str, range: Range<usize>) -> Passage {
    let range = trim(source, range);
    let line = |at: usize| source[..at].matches('\n').count() as u32 + 1;
    let before = &source[..range.start];
    let after = &source[range.end..];
    let from = before.char_indices().rev().nth(CONTEXT - 1).map_or(0, |(i, _)| i);
    let to = after.char_indices().nth(CONTEXT).map_or(after.len(), |(i, _)| i);
    Passage {
        quote: source[range.clone()].replace("\r\n", "\n"),
        lines: (line(range.start), line(range.end)),
        section: section(source, range.start),
        before: before[from..].to_string(),
        after: after[..to].to_string(),
        range,
    }
}

impl Comment {
    /// A new, empty comment on a passage, or `None` if the passage has no text.
    pub fn on(source: &str, range: Range<usize>) -> Option<Comment> {
        let p = describe(source, range);
        (!p.quote.is_empty()).then(|| Comment {
            id: 0,
            status: Status::Open,
            quote: p.quote,
            lines: p.lines,
            section: p.section,
            body: String::new(),
            meta: Meta { before: p.before, after: p.after, start: p.range.start, ..Default::default() },
            other_fields: Vec::new(),
        })
    }
}

fn trim(source: &str, range: Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let start = range.start + (text.len() - text.trim_start().len());
    start..(start + text.trim().len())
}

fn section(source: &str, at: usize) -> Option<String> {
    let mut found = None;
    let mut open: Option<Vec<_>> = None;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        if range.start > at || (matches!(event, Event::End(_)) && range.end > at) {
            break;
        }
        match &event {
            Event::Start(Tag::Heading { .. }) => open = Some(Vec::new()),
            Event::End(TagEnd::Heading(_)) => found = open.take().map(|events| plain_text(&events)),
            _ => {
                if let Some(events) = &mut open {
                    events.push((event, range));
                }
            }
        }
    }
    // Still open means the passage is inside the heading itself; the one above it applies.
    found.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn locate(source: &str, c: &Comment) -> Anchor {
    if c.quote.trim().is_empty() {
        return Anchor::Lost;
    }
    let mut candidates = find_all(source, &c.quote);
    if source.contains('\r') && c.quote.contains('\n') {
        candidates.extend(find_all(source, &c.quote.replace('\n', "\r\n")));
    }
    let (before, after) = (&c.meta.before, &c.meta.after);

    if before.is_empty() && after.is_empty() && candidates.len() > 1 {
        // Written by hand, without context: only the line number can tell repeats apart.
        let mut on_line = candidates.iter().filter(|r| source[..r.start].matches('\n').count() as u32 + 1 == c.lines.0);
        return match (on_line.next(), on_line.next()) {
            (Some(r), None) => Anchor::Found(r.clone()),
            _ => Anchor::Lost,
        };
    }

    let score = |r: &Range<usize>| {
        let left = before.chars().rev().zip(source[..r.start].chars().rev()).take_while(|(a, b)| a == b).count();
        let right = after.chars().zip(source[r.end..].chars()).take_while(|(a, b)| a == b).count();
        left + right
    };
    // Letters and digits only: table borders and punctuation match almost anywhere.
    let trusted = |r: &Range<usize>| {
        let same = |(a, b): &(char, char)| a == b;
        let left = before.chars().rev().zip(source[..r.start].chars().rev()).take_while(same);
        let right = after.chars().zip(source[r.end..].chars()).take_while(same);
        left.chain(right).filter(|(a, _)| a.is_alphanumeric()).count()
    };
    let best = candidates.iter().map(|r| (score(r), r)).max_by_key(|(s, r)| (*s, std::cmp::Reverse(r.start.abs_diff(c.meta.start))));
    if let Some((_, range)) = best {
        let needed = ENOUGH.min(before.chars().chain(after.chars()).filter(|c| c.is_alphanumeric()).count());
        let distinctive = candidates.len() == 1 && c.quote.chars().count() >= 12;
        if distinctive || trusted(range) >= needed {
            return Anchor::Found(range.clone());
        }
    }
    between_contexts(source, c).map_or(Anchor::Lost, Anchor::Changed)
}

fn find_all(source: &str, needle: &str) -> Vec<Range<usize>> {
    source.match_indices(needle).map(|(i, m)| i..i + m.len()).collect()
}

fn between_contexts(source: &str, c: &Comment) -> Option<Range<usize>> {
    let limit = c.quote.len() * 4 + 40;
    for length in [CONTEXT, 16] {
        let before: String = {
            let skip = c.meta.before.chars().count().saturating_sub(length);
            c.meta.before.chars().skip(skip).collect()
        };
        let after: String = c.meta.after.chars().take(length).collect();
        if before.trim().chars().count() < 8 || after.trim().chars().count() < 8 {
            return None;
        }
        let nearest = source
            .match_indices(&before)
            .filter_map(|(i, m)| {
                let start = i + m.len();
                let end = start + source[start..].find(&after)?;
                let range = trim(source, start..end);
                (end - start <= limit && !range.is_empty()).then_some(range)
            })
            .min_by_key(|r| r.start.abs_diff(c.meta.start));
        if nearest.is_some() {
            return nearest;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(source: &str, range: Range<usize>) -> Comment {
        Comment::on(source, range).unwrap()
    }

    fn on(source: &str, text: &str) -> Comment {
        let i = source.find(text).unwrap();
        comment(source, i..i + text.len())
    }

    #[test]
    fn describes_a_passage() {
        let s = "# Top\r\n\r\n## The *plan*\r\n\r\none\r\ntwo é\r\nthree\r\n";
        let c = on(s, "one\r\ntwo é\r\n");
        assert_eq!((c.quote.as_str(), c.lines, c.section.as_deref()), ("one\ntwo é", (5, 6), Some("The plan")));
        assert_eq!(locate(s, &c), Anchor::Found(s.find("one").unwrap()..s.find("\r\nthree").unwrap()));
        assert_eq!(on(s, "plan").section.as_deref(), Some("Top"));
    }

    const TABLE: &str = "| 1 | Write to both | No |\n| 2 | Read from new | No |\n| 3 | Remove the old | No |\n";

    #[test]
    fn repeated_text_keeps_its_place() {
        let at = TABLE.rfind("No").unwrap();
        let c = comment(TABLE, at..at + 2);
        let edited = format!("A new paragraph.\n\n{}| 4 | Celebrate | No |\n", TABLE);
        let expected = edited.find("Remove the old | ").unwrap() + 17;
        assert_eq!(locate(&edited, &c), Anchor::Found(expected..expected + 2));
        let without_row = edited.replace("| 3 | Remove the old | No |\n", "");
        assert_eq!(locate(&without_row, &c), Anchor::Lost, "must not jump to another row");
    }

    const DOC: &str = "After staging has run clean, we migrate all users at once during the Tuesday window. Then rest.";

    #[test]
    fn edited_passage_is_changed() {
        let c = on(DOC, "we migrate all users at once");
        let new = DOC.replace("we migrate all users at once", "we migrate in three stages");
        let Anchor::Changed(r) = locate(&new, &c) else { panic!() };
        assert_eq!(&new[r], "we migrate in three stages");
    }

    #[test]
    fn deleted_passage_is_lost() {
        let c = on(DOC, "we migrate all users at once");
        assert_eq!(locate(&DOC.replace("we migrate all users at once ", ""), &c), Anchor::Lost);
        assert_eq!(locate("", &c), Anchor::Lost);
    }

    #[test]
    fn hand_written_comment_uses_its_line() {
        let mut c = on(TABLE, "No");
        c.meta = Meta::default();
        c.lines = (2, 2);
        let expected = TABLE.find("new | ").unwrap() + 6;
        assert_eq!(locate(TABLE, &c), Anchor::Found(expected..expected + 2));
        c.lines = (0, 0);
        assert_eq!(locate(TABLE, &c), Anchor::Lost);
    }

    #[test]
    fn unicode_boundaries_never_panic() {
        let s = "é😀漢字 ".repeat(30);
        let bounds: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        for w in bounds.windows(4) {
            let c = comment(&s, w[0]..w[3]);
            locate(&s, &c);
            locate(&s[bounds[7]..], &c);
        }
    }
}
