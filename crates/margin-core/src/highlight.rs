//! Syntax highlighting reduced to a handful of classes, so the stylesheet owns the colours.

use std::ops::Range;
use std::sync::OnceLock;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

const MAX_BYTES: usize = 200_000;
const MAX_LINE: usize = 4_000;

/// Scope prefix to class. The most specific prefix comes first; an empty class means plain text.
const CLASSES: &[(&str, &str)] = &[
    ("comment", "c"),
    ("string", "s"),
    ("constant.character", "s"),
    ("constant", "n"),
    ("keyword.operator", ""),
    ("keyword", "k"),
    ("storage", "k"),
    ("entity.name.function", "f"),
    ("support.function", "f"),
    ("support.macro", "f"),
    ("variable.function", "f"),
    ("entity.name.tag", "k"),
    ("entity.other.attribute-name", "f"),
    ("markup.inserted", "i"),
    ("markup.deleted", "d"),
    ("meta.diff", "c"),
];

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

fn classes() -> &'static [(Scope, &'static str)] {
    static SCOPES: OnceLock<Vec<(Scope, &'static str)>> = OnceLock::new();
    SCOPES.get_or_init(|| {
        CLASSES.iter().map(|(s, c)| (Scope::new(s).expect("valid scope"), *c)).collect()
    })
}

/// Loads the syntax definitions ahead of the first document that needs them.
pub fn warm() {
    syntaxes();
    classes();
}

fn class_of(stack: &ScopeStack) -> &'static str {
    for scope in stack.as_slice().iter().rev() {
        if let Some((_, class)) = classes().iter().find(|(prefix, _)| prefix.is_prefix_of(*scope)) {
            return class;
        }
    }
    ""
}

/// Splits `code` into consecutive runs, each with a class (empty for plain text).
pub fn highlight(code: &str, language: &str) -> Vec<(Range<usize>, &'static str)> {
    let whole = vec![(0..code.len(), "")];
    if language.is_empty() || code.len() > MAX_BYTES || code.lines().any(|l| l.len() > MAX_LINE) {
        return whole;
    }
    let set = syntaxes();
    let Some(syntax) = set.find_syntax_by_token(language) else { return whole };
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut runs: Vec<(Range<usize>, &'static str)> = Vec::new();
    let mut push = |range: Range<usize>, class: &'static str| {
        if range.is_empty() {
            return;
        }
        match runs.last_mut() {
            Some((last, c)) if *c == class => last.end = range.end,
            _ => runs.push((range, class)),
        }
    };
    let mut line_start = 0;
    for line in code.split_inclusive('\n') {
        let Ok(ops) = state.parse_line(line, set) else { return whole };
        let mut at = 0;
        for (i, op) in ops {
            push(line_start + at..line_start + i, class_of(&stack));
            at = i;
            if stack.apply(&op).is_err() {
                return whole;
            }
        }
        push(line_start + at..line_start + line.len(), class_of(&stack));
        line_start += line.len();
    }
    runs
}
