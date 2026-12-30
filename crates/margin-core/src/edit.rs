//! Changing a document's text without disturbing the rest of the file.
//!
//! The page edits text with plain `\n` line endings. A file may have others, or a mixture, and only
//! what the user changed should differ afterwards.

use crate::text::decode;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    /// The file's text and encoding, or `None` if writing the text back would damage the file.
    pub fn read(bytes: &[u8]) -> Option<(String, Self)> {
        let encoding = match bytes {
            [0xEF, 0xBB, 0xBF, ..] => Self::Utf8Bom,
            [0xFF, 0xFE, ..] => Self::Utf16Le,
            [0xFE, 0xFF, ..] => Self::Utf16Be,
            _ => Self::Utf8,
        };
        let text = decode(bytes);
        (encoding.write(&text) == bytes).then_some((text, encoding))
    }

    pub fn write(self, text: &str) -> Vec<u8> {
        match self {
            Self::Utf8 => text.into(),
            Self::Utf8Bom => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
            Self::Utf16Le => "\u{FEFF}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
            Self::Utf16Be => "\u{FEFF}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect(),
        }
    }
}

/// The text as a text box holds it.
pub fn plain(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The smallest single replacement that turns one text into another: `old[range]` becomes `new[range]`.
pub fn splice(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let room = old.len().min(new.len()) - start;
    let mut end = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    (start..old.len() - end, start..new.len() - end)
}

/// Applies an edit made to `plain(source)`, keeping the line endings the file has.
pub fn apply(source: &str, edited: &str) -> String {
    let (old, new) = splice(&plain(source), edited);
    let at = |target: usize| {
        let (mut plain, mut raw) = (0, 0);
        let bytes = source.as_bytes();
        while plain < target {
            raw += if bytes[raw..].starts_with(b"\r\n") { 2 } else { 1 };
            plain += 1;
        }
        raw
    };
    let pairs = source.matches("\r\n").count();
    let mut text = edited[new].to_string();
    if pairs * 2 > source.matches('\n').count() {
        text = text.replace('\n', "\r\n");
    }
    [&source[..at(old.start)], &text, &source[at(old.end)..]].concat()
}

/// Combines two sets of changes to the same plain text. `None` if they touch the same lines.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    if ours == theirs || base == theirs {
        return Some(ours.into());
    }
    if base == ours {
        return Some(theirs.into());
    }
    diffy::merge(base, ours, theirs).ok()
}

/// Where a passage of `old` is after a splice. `None` if the splice replaced all of it.
pub fn follow(passage: Range<usize>, (old, new): &(Range<usize>, Range<usize>)) -> Option<Range<usize>> {
    if old.start <= passage.start && old.end >= passage.end && !old.is_empty() {
        return None;
    }
    let moved = |i: usize| i - old.end + new.end;
    let start = if passage.start >= old.end {
        moved(passage.start)
    } else if passage.start <= old.start {
        passage.start
    } else {
        new.end
    };
    let end = if passage.end <= old.start {
        passage.end
    } else if passage.end >= old.end {
        moved(passage.end)
    } else {
        new.start
    };
    (start < end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_back_as_they_were() {
        for bytes in [&b"a\r\n"[..], b"\xEF\xBB\xBFa", b"\xFF\xFEa\0\x3D\xD8\x00\xDE", b"\xFE\xFF\0a", b""] {
            let (text, encoding) = Encoding::read(bytes).unwrap();
            assert_eq!(encoding.write(&text), bytes);
        }
        assert_eq!(Encoding::read(b"caf\xE9"), None, "not valid UTF-8");
        assert_eq!(Encoding::read(b"\xFF\xFEa\0b"), None, "half a character at the end");
    }

    #[test]
    fn only_the_edited_lines_change() {
        let mixed = "one\r\ntwo\nthree\r\nfour\r\n";
        assert_eq!(apply(mixed, "one\ntwo\nthree\nand\nfour\n"), "one\r\ntwo\nthree\r\nand\r\nfour\r\n");
        assert_eq!(apply(mixed, "one\ntwo!\nthree\nfour\n"), "one\r\ntwo!\nthree\r\nfour\r\n");
        assert_eq!(apply(mixed, "one\ntwo\nthree\nfour\n"), mixed);
        assert_eq!(apply("a\nb\n", "a\n\nb\n"), "a\n\nb\n");
        assert_eq!(apply("", "new\n"), "new\n");
        assert_eq!(apply("é漢\r\n", "è漢\n"), "è漢\r\n", "letters that share a first byte");
        assert_eq!(apply("a\r\nb\r\n", ""), "");
    }

    #[test]
    fn splices_are_minimal_and_never_overlap() {
        assert_eq!(splice("aaa", "aaaa"), (3..3, 3..4));
        assert_eq!(splice("abc", "abc"), (3..3, 3..3));
        assert_eq!(splice("a b c", "a x c"), (2..3, 2..3));
        assert_eq!(splice("😀", "😁"), (0..4, 0..4));
    }

    #[test]
    fn separate_changes_merge_and_clashes_do_not() {
        let base = "one\n\ntwo\n\nthree\n";
        assert_eq!(merge(base, "ONE\n\ntwo\n\nthree\n", "one\n\ntwo\n\nTHREE\n").as_deref(), Some("ONE\n\ntwo\n\nTHREE\n"));
        assert_eq!(merge(base, "one\n\n2\n\nthree\n", "one\n\nII\n\nthree\n"), None);
        assert_eq!(merge(base, base, "x").as_deref(), Some("x"));
        assert_eq!(merge(base, "x", base).as_deref(), Some("x"));
    }

    #[test]
    fn passages_follow_edits() {
        let moved = |old: &str, passage: &str, new: &str| {
            let at = old.find(passage).unwrap();
            follow(at..at + passage.len(), &splice(old, new)).map(|r| new[r].to_string())
        };
        assert_eq!(moved("a bcd e", "bcd", "x a bcd e").as_deref(), Some("bcd"));
        assert_eq!(moved("a bcd e", "bcd", "a bcd e f").as_deref(), Some("bcd"));
        assert_eq!(moved("a bcd e", "bcd", "a bXd e").as_deref(), Some("bXd"));
        assert_eq!(moved("a bcd e", "bcd", "a e").as_deref(), None);
        assert_eq!(moved("a bcd e", "bcd", "a cd e").as_deref(), Some("cd"));
        assert_eq!(moved("a bcd e", "bcd", "a bcQ").as_deref(), Some("bc"), "an edit over its end leaves the rest");
    }
}
