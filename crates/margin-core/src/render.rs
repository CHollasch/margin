//! Markdown to safe HTML in which every run of text knows where it came from.
//!
//! Text is wrapped in `<span data-s="START" data-e="END">`, holding UTF-16 offsets into the
//! source. When the text differs from its source (an entity, an escape), the span also has
//! `data-a` ("atomic"): it can only be selected as a whole.

use crate::highlight::highlight;
use crate::text::Utf16Map;
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, MetadataBlockKind, Options,
    Parser, Tag, TagEnd,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

pub use crate::highlight::warm;

#[derive(Default)]
pub struct RenderOptions {
    /// Relative image paths are appended to this.
    pub image_base: Option<String>,
}

pub struct Rendered {
    pub html: String,
    /// Text of the first top-level heading.
    pub title: Option<String>,
}

/// Element ids are given this prefix so that a document cannot collide with the app's own page.
pub const ID_PREFIX: &str = "doc-";

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

pub fn render(source: &str, opts: &RenderOptions) -> Rendered {
    let events: Vec<_> = Parser::new_ext(source, options()).into_offset_iter().collect();
    let mut w = Writer {
        source,
        map: Utf16Map::new(source),
        opts,
        out: String::with_capacity(source.len() * 3),
        slugs: HashMap::new(),
        footnotes: HashMap::new(),
        title: None,
        cells: Vec::new(),
        cell: 0,
        in_head: false,
        in_link: 0,
    };
    w.run(&events);
    Rendered { html: sanitize(&w.out), title: w.title }
}

struct Writer<'a> {
    source: &'a str,
    map: Utf16Map<'a>,
    opts: &'a RenderOptions,
    out: String,
    slugs: HashMap<String, usize>,
    footnotes: HashMap<String, usize>,
    title: Option<String>,
    cells: Vec<Alignment>,
    cell: usize,
    in_head: bool,
    in_link: usize,
}

type Spanned<'a> = (Event<'a>, Range<usize>);

impl Writer<'_> {
    fn run(&mut self, events: &[Spanned]) {
        let mut i = 0;
        while i < events.len() {
            let (event, range) = &events[i];
            match event {
                Event::Text(_) => {
                    // The parser splits text at characters that might have been markup. Rejoin
                    // the pieces that sit next to each other in the source.
                    let mut end = range.end;
                    let exact = |e: &Spanned| matches!(&e.0, Event::Text(t) if self.source[e.1.clone()] == **t);
                    if exact(&events[i]) {
                        while i + 1 < events.len() && events[i + 1].1.start == end && exact(&events[i + 1]) {
                            i += 1;
                            end = events[i].1.end;
                        }
                        self.prose(range.start..end);
                    } else if let Event::Text(t) = event {
                        self.span(t, range.clone(), "");
                    }
                }
                Event::Code(t) => {
                    self.out.push_str("<code>");
                    self.span(t, self.inner(t, range), "");
                    self.out.push_str("</code>");
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or(""),
                        CodeBlockKind::Indented => "",
                    };
                    let close = find_end(events, i);
                    self.out.push_str("<pre><code>");
                    self.code(&events[i + 1..close], language);
                    self.out.push_str("</code></pre>\n");
                    i = close;
                }
                Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle | MetadataBlockKind::PlusesStyle)) => {
                    let close = find_end(events, i);
                    self.out.push_str("<pre class=\"front\"><code>");
                    self.code(&events[i + 1..close], "yaml");
                    self.out.push_str("</code></pre>\n");
                    i = close;
                }
                Event::Start(Tag::Image { dest_url, title, .. }) => {
                    let close = find_end(events, i);
                    let src = self.image_url(dest_url);
                    let _ = write!(
                        self.out,
                        "<img src=\"{}\" alt=\"{}\" title=\"{}\">",
                        escape(&src),
                        escape(&plain_text(&events[i + 1..close])),
                        escape(title)
                    );
                    i = close;
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    let text = plain_text(&events[i + 1..find_end(events, i)]);
                    let slug = self.slug(&text);
                    if *level == HeadingLevel::H1 && self.title.is_none() {
                        self.title = Some(text);
                    }
                    let _ = write!(self.out, "<{level} id=\"{}\">", escape(&slug));
                }
                Event::Start(tag) => self.start(tag, events, i),
                Event::End(tag) => self.end(tag),
                Event::Html(h) | Event::InlineHtml(h) => self.out.push_str(h),
                // Tagged like text, so a highlight runs unbroken across wrapped source lines.
                Event::SoftBreak => self.span("\n", range.clone(), ""),
                Event::HardBreak => self.out.push_str("<br>"),
                Event::Rule => self.out.push_str("<hr>\n"),
                Event::FootnoteReference(name) => {
                    let n = self.footnote(name);
                    let _ = write!(self.out, "<sup><a href=\"#fn-{n}\" id=\"fnref-{n}\">{n}</a></sup>");
                }
                Event::TaskListMarker(done) => {
                    self.out.push_str(if *done { "<span class=\"box on\"></span>" } else { "<span class=\"box\"></span>" });
                }
                Event::InlineMath(t) | Event::DisplayMath(t) => self.span(t, self.inner(t, range), ""),
            }
            i += 1;
        }
    }

    fn start(&mut self, tag: &Tag, events: &[Spanned], at: usize) {
        match tag {
            Tag::Paragraph => self.out.push_str("<p>"),
            Tag::BlockQuote(kind) => {
                let alert = kind.map(|k| match k {
                    BlockQuoteKind::Note => ("note", "Note"),
                    BlockQuoteKind::Tip => ("tip", "Tip"),
                    BlockQuoteKind::Important => ("important", "Important"),
                    BlockQuoteKind::Warning => ("warning", "Warning"),
                    BlockQuoteKind::Caution => ("caution", "Caution"),
                });
                match alert {
                    Some((class, label)) => {
                        let _ = write!(self.out, "<blockquote class=\"alert {class}\"><p class=\"alert-title\">{label}</p>");
                    }
                    None => self.out.push_str("<blockquote>"),
                }
            }
            Tag::List(Some(first)) => {
                let _ = write!(self.out, "<ol start=\"{first}\">");
            }
            Tag::List(None) => self.out.push_str("<ul>"),
            Tag::Item => {
                // In a loose list the marker sits inside the first paragraph.
                let task = events[at + 1..].iter().take(2).position(|e| matches!(e.0, Event::TaskListMarker(_)));
                let is_task = match task {
                    Some(0) => true,
                    Some(1) => matches!(events[at + 1].0, Event::Start(Tag::Paragraph)),
                    _ => false,
                };
                self.out.push_str(if is_task { "<li class=\"task\">" } else { "<li>" });
            }
            Tag::FootnoteDefinition(name) => {
                let n = self.footnote(name);
                let _ = write!(self.out, "<div class=\"footnote\" id=\"fn-{n}\"><sup><a href=\"#fnref-{n}\">{n}</a></sup><div>");
            }
            Tag::Table(alignments) => {
                self.cells = alignments.clone();
                self.out.push_str("<div class=\"table\"><table>");
            }
            Tag::TableHead => {
                self.in_head = true;
                self.cell = 0;
                self.out.push_str("<thead><tr>");
            }
            Tag::TableRow => {
                self.cell = 0;
                self.out.push_str("<tr>");
            }
            Tag::TableCell => {
                let align = match self.cells.get(self.cell) {
                    Some(Alignment::Center) => " align=\"center\"",
                    Some(Alignment::Right) => " align=\"right\"",
                    _ => "",
                };
                let _ = write!(self.out, "<{}{align}>", if self.in_head { "th" } else { "td" });
                self.cell += 1;
            }
            Tag::Emphasis => self.out.push_str("<em>"),
            Tag::Strong => self.out.push_str("<strong>"),
            Tag::Strikethrough => self.out.push_str("<del>"),
            Tag::Superscript => self.out.push_str("<sup>"),
            Tag::Subscript => self.out.push_str("<sub>"),
            Tag::Link { dest_url, title, .. } => {
                self.in_link += 1;
                let _ = write!(self.out, "<a href=\"{}\" title=\"{}\">", escape(dest_url), escape(title));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: &TagEnd) {
        let html = match tag {
            TagEnd::Paragraph => "</p>\n",
            TagEnd::Heading(level) => {
                let _ = writeln!(self.out, "</{level}>");
                return;
            }
            TagEnd::BlockQuote(_) => "</blockquote>\n",
            TagEnd::List(true) => "</ol>\n",
            TagEnd::List(false) => "</ul>\n",
            TagEnd::Item => "</li>\n",
            TagEnd::FootnoteDefinition => "</div></div>\n",
            TagEnd::Table => "</tbody></table></div>\n",
            TagEnd::TableHead => {
                self.in_head = false;
                "</tr></thead><tbody>"
            }
            TagEnd::TableRow => "</tr>",
            TagEnd::TableCell => {
                if self.in_head {
                    "</th>"
                } else {
                    "</td>"
                }
            }
            TagEnd::Emphasis => "</em>",
            TagEnd::Strong => "</strong>",
            TagEnd::Strikethrough => "</del>",
            TagEnd::Superscript => "</sup>",
            TagEnd::Subscript => "</sub>",
            TagEnd::Link => {
                self.in_link -= 1;
                "</a>"
            }
            _ => "",
        };
        self.out.push_str(html);
    }

    /// Text that is identical to its source, with bare web addresses made clickable.
    fn prose(&mut self, range: Range<usize>) {
        let source = self.source;
        let text = &source[range.clone()];
        let mut at = 0;
        if self.in_link == 0 {
            for (start, end) in find_urls(text) {
                self.span(&text[at..start], range.start + at..range.start + start, "");
                let url = &text[start..end];
                let _ = write!(self.out, "<a href=\"{}\">", escape(url));
                self.span(url, range.start + start..range.start + end, "");
                self.out.push_str("</a>");
                at = end;
            }
        }
        self.span(&text[at..], range.start + at..range.end, "");
    }

    fn code(&mut self, events: &[Spanned], language: &str) {
        // Inside a blockquote or list the code arrives in pieces, one per line. Highlight it
        // whole, then cut the result back along those pieces.
        let mut code = String::new();
        let mut pieces = Vec::new();
        for (event, range) in events {
            if let Event::Text(t) = event {
                pieces.push((code.len()..code.len() + t.len(), range.clone()));
                code.push_str(t);
            }
        }
        let mut runs = highlight(&code, language).into_iter().peekable();
        for (piece, src) in pieces {
            let exact = self.source[src.clone()] == code[piece.clone()];
            if !exact {
                self.span(&code[piece], src, "");
                continue;
            }
            while let Some((run, class)) = runs.peek().cloned() {
                let start = run.start.max(piece.start);
                let end = run.end.min(piece.end);
                if start < end {
                    let from = src.start + start - piece.start;
                    self.span(&code[start..end], from..from + end - start, class);
                }
                if run.end > piece.end {
                    break;
                }
                runs.next();
            }
        }
    }

    fn span(&mut self, text: &str, range: Range<usize>, class: &str) {
        if text.is_empty() {
            return;
        }
        let atomic = if self.source.get(range.clone()) == Some(text) { "" } else { " data-a=\"\"" };
        let (s, e) = (self.map.to_utf16(range.start), self.map.to_utf16(range.end));
        let _ = write!(self.out, "<span data-s=\"{s}\" data-e=\"{e}\"{atomic}");
        if !class.is_empty() {
            let _ = write!(self.out, " class=\"{class}\"");
        }
        let _ = write!(self.out, ">{}</span>", escape(text));
    }

    /// Where `text` sits inside a delimited element such as `` `code` ``.
    fn inner(&self, text: &str, range: &Range<usize>) -> Range<usize> {
        match self.source[range.clone()].find(text) {
            Some(i) => range.start + i..range.start + i + text.len(),
            None => range.clone(),
        }
    }

    fn footnote(&mut self, name: &str) -> usize {
        let next = self.footnotes.len() + 1;
        *self.footnotes.entry(name.to_string()).or_insert(next)
    }

    /// The same ids GitHub gives headings, so that existing `#links` work.
    fn slug(&mut self, text: &str) -> String {
        let base: String = text
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let count = self.slugs.entry(base.clone()).or_insert(0);
        *count += 1;
        if *count == 1 { base } else { format!("{base}-{}", *count - 1) }
    }

    fn image_url(&self, url: &str) -> String {
        match &self.opts.image_base {
            Some(base) if is_relative(url) => format!("{base}{}", url.replace('\\', "/").trim_start_matches("./")),
            _ => url.to_string(),
        }
    }
}

fn is_relative(url: &str) -> bool {
    let scheme = url.split(['/', '?', '#']).next().is_some_and(|s| s.contains(':'));
    !scheme && !url.starts_with("//") && !url.starts_with('#')
}

/// Index of the event closing the tag opened at `start`.
fn find_end(events: &[Spanned], start: usize) -> usize {
    let mut depth = 0;
    for (i, (event, _)) in events.iter().enumerate().skip(start) {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i;
        }
    }
    events.len()
}

pub(crate) fn plain_text(events: &[Spanned]) -> String {
    let mut out = String::new();
    for (event, _) in events {
        match event {
            Event::Text(t) | Event::Code(t) => out.push_str(t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out
}

fn find_urls(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("http").map(|i| i + from) {
        let rest = &text[i..];
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            from = i + 4;
            continue;
        };
        let stop = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(rest.len());
        let mut url = &rest[..stop];
        loop {
            let unbalanced = url.ends_with(')') && url.matches(')').count() > url.matches('(').count();
            if unbalanced || url.ends_with(['.', ',', ';', ':', '!', '?', '\'', '*', '_', ']']) {
                url = &url[..url.len() - 1];
            } else {
                break;
            }
        }
        if url.len() > scheme {
            found.push((i, i + url.len()));
        }
        from = i + url.len().max(4);
    }
    found
}

fn escape(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '<', '>', '"']) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;"))
}

fn sanitize(html: &str) -> String {
    let headings = ["h1", "h2", "h3", "h4", "h5", "h6"];
    let mut b = ammonia::Builder::default();
    b.add_tags(["section", "input"])
        .rm_tags(["input"])
        .add_tag_attributes("span", ["data-s", "data-e", "data-a", "class"])
        .add_tag_attributes("a", ["id", "name"])
        .add_tag_attributes("img", ["width", "height", "align"])
        .add_tag_attributes("details", ["open"])
        .add_tag_attributes("li", ["class"])
        .add_tag_attributes("div", ["class", "id", "align"])
        .add_tag_attributes("p", ["class", "align"])
        .add_tag_attributes("pre", ["class"])
        .add_tag_attributes("blockquote", ["class"])
        .add_tag_attributes("th", ["align"])
        .add_tag_attributes("td", ["align"])
        // `margin` is how the page asks for pictures on macOS and Linux.
        .add_url_schemes(["data", "margin"])
        .id_prefix(Some(ID_PREFIX))
        .attribute_filter(|tag, attribute, value| {
            let empty_title = attribute == "title" && value.is_empty();
            let data = value.trim_start().get(..5).is_some_and(|v| v.eq_ignore_ascii_case("data:"));
            (!empty_title && !(data && (tag, attribute) != ("img", "src"))).then_some(Cow::Borrowed(value))
        });
    for h in headings {
        b.add_tag_attributes(h, ["id", "align"]);
    }
    let empty: HashSet<&str> = HashSet::new();
    b.allowed_classes(HashMap::new()).generic_attributes(["title", "lang"].into_iter().chain(empty).collect());
    b.clean(html).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(source: &str) -> String {
        render(source, &RenderOptions::default()).html
    }

    fn unescape(s: &str) -> String {
        s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
    }

    /// Checks every tagged run against the source and returns (text, class, atomic) for each.
    fn check(source: &str) -> Vec<(String, String, bool)> {
        let html = html(source);
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut runs = Vec::new();
        for part in html.split("<span ").skip(1).filter(|p| p.starts_with("data-s")) {
            let (attributes, rest) = part.split_once('>').unwrap();
            let attr = |name: &str| attributes.split(&format!("{name}=\"")).nth(1).map(|v| v.split('"').next().unwrap());
            let text = unescape(rest.split("</span>").next().unwrap());
            let (s, e): (usize, usize) = (attr("data-s").unwrap().parse().unwrap(), attr("data-e").unwrap().parse().unwrap());
            let atomic = attributes.contains("data-a");
            if !atomic {
                assert_eq!(String::from_utf16_lossy(&units[s..e]), text, "in {html}");
            }
            runs.push((text, attr("class").unwrap_or("").to_string(), atomic));
        }
        assert!(!runs.is_empty(), "no text in {html}");
        runs
    }

    #[test]
    fn offsets_round_trip() {
        let runs = check("é😀 **bold** a &amp; b \\* c `x  y` ``a`b``\r\nnext_line_here\r\n");
        assert!(runs.contains(&("bold".into(), "".into(), false)));
        assert!(runs.contains(&("&".into(), "".into(), true)));
        assert!(runs.contains(&("a`b".into(), "".into(), false)));
        assert!(runs.contains(&("next_line_here".into(), "".into(), false)), "{runs:?}");
    }

    #[test]
    fn code_is_tagged_and_highlighted() {
        for source in [
            "é\n```rust\nfn go() { let s = \"é\"; } // done\n```\n",
            "> é\n> ```rust\n> fn go() {\n>     let s = \"é\"; // done\n> }\n> ```\n",
            "- x\r\n\r\n  ```rust\r\n  fn go() {\r\n    let s = \"é\"; // done\r\n  }\r\n  ```\r\n",
        ] {
            let runs = check(source);
            let class = |c: &str| runs.iter().filter(|r| r.1 == c).map(|r| r.0.as_str()).collect::<String>();
            assert!(class("k").contains("fn"), "{runs:?}");
            assert!(class("f").contains("go"));
            assert!(class("s").contains("\"é\""));
            assert!(class("c").contains("// done"));
        }
    }

    #[test]
    fn common_languages_highlight() {
        for (language, code) in [("ts", "const a = 'x'"), ("toml", "a = 'x'"), ("powershell", "if ($a) { 'x' }"), ("json", "{\"a\": 1}"), ("bash", "echo 'x'"), ("diff", "+a\n-b")] {
            let runs = check(&format!("```{language}\n{code}\n```\n"));
            assert!(runs.iter().any(|r| !r.1.is_empty()), "{language}: {runs:?}");
        }
        check("```nonsense\nplain\n```\n");
    }

    #[test]
    fn gfm() {
        let h = html("| a | b |\n|---|--:|\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n\n~~old~~ note[^1]\n\n[^1]: The note.\n\n> [!WARNING]\n> Careful\n");
        for expected in ["<table>", "<td align=\"right\">", "<li class=\"task\"><span class=\"box on\">", "<del>", "id=\"doc-fn-1\"", "alert warning"] {
            assert!(h.contains(expected), "missing {expected} in {h}");
        }
    }

    #[test]
    fn unsafe_html_removed() {
        let h = html("<script>alert(1)</script>\n\n<details open><summary>More</summary>\n\n<kbd onclick=\"x()\">Ctrl</kbd>\n\n</details>\n\n[a](javascript:alert(1)) <iframe src=\"https://x.y\"></iframe> [d](data:text/html,x) <p style=\"position:fixed\">z</p>");
        for bad in ["script", "onclick", "iframe", "data:text", "style="] {
            assert!(!h.contains(bad), "{bad} in {h}");
        }
        assert!(h.contains("<details") && h.contains("<kbd>"));
    }

    #[test]
    fn heading_ids_and_title() {
        let r = render("# My *plan*\n\n## Before we start\n\n## Before we start\n", &RenderOptions::default());
        assert_eq!(r.title.as_deref(), Some("My plan"));
        assert!(r.html.contains("id=\"doc-before-we-start\"") && r.html.contains("id=\"doc-before-we-start-1\""), "{}", r.html);
    }

    #[test]
    fn relative_images_use_base() {
        let opts = RenderOptions { image_base: Some("http://x/".into()) };
        let h = render("![p](a/b.png) ![q](https://e.com/c.png) ![r](./d.png)", &opts).html;
        assert!(h.contains("http://x/a/b.png") && h.contains("https://e.com/c.png") && h.contains("http://x/d.png"), "{h}");
    }

    #[test]
    fn bare_urls_become_links() {
        let h = html("See https://a.com/x_y_z(1). Or (http://b.com), not http or [https://c.com](https://d.com).");
        assert!(h.contains("href=\"https://a.com/x_y_z(1)\"") && h.contains("href=\"http://b.com\"") && !h.contains("href=\"https://c.com\""), "{h}");
        check("See https://a.com/x_y_z, ok");
    }

    #[test]
    fn odd_documents_do_not_panic() {
        for s in ["", "\n", "---\ntitle: x\n---\n\nhi", "[^nope]", "<div>\n\n*hi", "|a|\n|-|\n", "![", "```", "\u{feff}# x", "😀"] {
            html(s);
        }
    }
}
