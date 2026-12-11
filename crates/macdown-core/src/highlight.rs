//! Editor syntax highlighting for Markdown (replaces peg-markdown-highlight).
//!
//! [`spans`] finds themed constructs with a CommonMark parser; [`segments`]
//! flattens them against a [`Theme`] into non-overlapping styled runs that
//! cover the whole text, which is what a text widget needs. All ranges are
//! **byte** offsets on `char` boundaries.

use crate::theme::{Element, Style, Theme};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub element: Element,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub range: Range<usize>,
    pub style: Style,
}

struct Patterns {
    url: Regex,
    entity: Regex,
    reference: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        url: Regex::new(r#"https?://[^\s<>"')\]]+"#).unwrap(),
        entity: Regex::new(r"&(?:[A-Za-z][A-Za-z0-9]{1,31}|#[0-9]{1,7}|#[xX][0-9A-Fa-f]{1,6});").unwrap(),
        // `[label]: destination`, up to 3 spaces of indent.
        reference: Regex::new(r"(?m)^ {0,3}\[[^\]\n]+\]:[ \t]*\S.*$").unwrap(),
    })
}

/// Themed constructs in `text`, parents before their children so that later
/// spans take precedence when [`segments`] layers them.
pub fn spans(text: &str) -> Vec<Span> {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut out: Vec<Span> = Vec::new();
    let mut push = |mut range: Range<usize>, element| {
        // Block events include their line ending; styling it adds nothing.
        while range.end > range.start && matches!(text.as_bytes()[range.end - 1], b'\n' | b'\r') {
            range.end -= 1;
        }
        if range.start < range.end {
            out.push(Span { range, element });
        }
    };
    let mut in_code_block = false;
    // Text runs are where bare URLs and entities can occur (not in code).
    let mut text_runs: Vec<Range<usize>> = Vec::new();
    let mut verbatim: Vec<Range<usize>> = Vec::new();

    for (event, range) in Parser::new_ext(text, opts).into_offset_iter() {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => push(range, Element::heading(level as u8)),
                Tag::Emphasis => push(range, Element::Emph),
                Tag::Strong => push(range, Element::Strong),
                Tag::BlockQuote(_) => push(range, Element::Blockquote),
                Tag::CodeBlock(_) => {
                    in_code_block = true;
                    verbatim.push(range.clone());
                    push(range, Element::Verbatim);
                }
                Tag::Link { link_type, .. } => push(
                    range,
                    match link_type {
                        LinkType::Autolink => Element::AutoLinkUrl,
                        LinkType::Email => Element::AutoLinkEmail,
                        _ => Element::Link,
                    },
                ),
                Tag::Image { .. } => push(range, Element::Image),
                Tag::Item => {
                    if let Some(marker) = list_marker(text, range.start) {
                        push(marker.0, marker.1);
                    }
                }
                _ => {}
            },
            Event::Code(_) => {
                verbatim.push(range.clone());
                push(range, Element::Code);
            }
            Event::Rule => push(range, Element::Hrule),
            Event::Html(_) | Event::InlineHtml(_) => {
                if text[range.clone()].trim_start().starts_with("<!--") {
                    push(range, Element::Comment);
                }
            }
            Event::End(TagEnd::CodeBlock) => in_code_block = false,
            Event::Text(_) if !in_code_block => text_runs.push(range),
            _ => {}
        }
    }

    let p = patterns();
    for run in &text_runs {
        let slice = &text[run.clone()];
        for m in p.url.find_iter(slice) {
            // Trailing sentence punctuation isn't part of the URL.
            let trimmed = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?']);
            let start = run.start + m.start();
            push(start..start + trimmed.len(), Element::AutoLinkUrl);
        }
        for m in p.entity.find_iter(slice) {
            push(run.start + m.start()..run.start + m.end(), Element::HtmlEntity);
        }
    }
    for m in p.reference.find_iter(text) {
        // Skip lines inside code (e.g. an example in a fenced block).
        if !verbatim.iter().any(|v| v.start <= m.start() && m.start() < v.end) {
            push(m.range(), Element::Reference);
        }
    }
    out
}

/// The marker (`-`, `*`, `+`, `1.`, `1)`) at the start of a list item.
fn list_marker(text: &str, item_start: usize) -> Option<(Range<usize>, Element)> {
    let rest = &text[item_start..];
    let first = rest.chars().next()?;
    if matches!(first, '-' | '*' | '+') {
        return Some((item_start..item_start + 1, Element::ListBullet));
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
        return Some((item_start..item_start + digits + 1, Element::ListEnumerator));
    }
    None
}

/// Flattens [`spans`] against `theme` into contiguous styled runs covering
/// all of `text`. Unthemed stretches get `Style::default()`.
pub fn segments(text: &str, theme: &Theme) -> Vec<Segment> {
    let spans = spans(text);
    // Sweep over boundaries; `active` stays ordered by span index so that
    // later (inner) spans are merged last and win.
    let mut bounds: Vec<(usize, bool, usize)> = Vec::with_capacity(spans.len() * 2);
    for (i, s) in spans.iter().enumerate() {
        bounds.push((s.range.start, true, i));
        bounds.push((s.range.end, false, i));
    }
    bounds.sort_by_key(|&(pos, _, i)| (pos, i));

    let mut out: Vec<Segment> = Vec::new();
    let mut active: BTreeSet<usize> = BTreeSet::new();
    let mut cursor = 0;
    let flush = |out: &mut Vec<Segment>, active: &BTreeSet<usize>, from: usize, to: usize| {
        if from >= to {
            return;
        }
        let mut style = Style::default();
        for &i in active {
            if let Some(s) = theme.style(spans[i].element) {
                style.merge(s);
            }
        }
        match out.last_mut() {
            Some(last) if last.style == style && last.range.end == from => last.range.end = to,
            _ => out.push(Segment { range: from..to, style }),
        }
    };
    for (pos, starts, i) in bounds {
        flush(&mut out, &active, cursor, pos);
        cursor = cursor.max(pos);
        if starts {
            active.insert(i);
        } else {
            active.remove(&i);
        }
    }
    flush(&mut out, &active, cursor, text.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;

    fn elements(text: &str) -> Vec<(Element, &str)> {
        spans(text).into_iter().map(|s| (s.element, &text[s.range])).collect()
    }

    fn has(text: &str, e: Element, covering: &str) -> bool {
        elements(text).iter().any(|&(el, s)| el == e && s == covering)
    }

    #[test]
    fn headings_emphasis_strong_and_code() {
        let t = "# Title\n\nSome *em* and **strong** and `code`.\n";
        assert!(has(t, Element::H1, "# Title"));
        assert!(has(t, Element::Emph, "*em*"));
        assert!(has(t, Element::Strong, "**strong**"));
        assert!(has(t, Element::Code, "`code`"));
        assert!(has("### Three\n", Element::H3, "### Three"));
    }

    #[test]
    fn links_images_and_autolinks() {
        let t = "[a](http://x.y) ![i](p.png) <https://auto.link> bare http://example.com/p.";
        assert!(has(t, Element::Link, "[a](http://x.y)"));
        assert!(has(t, Element::Image, "![i](p.png)"));
        assert!(has(t, Element::AutoLinkUrl, "<https://auto.link>"));
        assert!(has(t, Element::AutoLinkUrl, "http://example.com/p"), "{:?}", elements(t));
    }

    #[test]
    fn lists_quotes_rules_and_blocks() {
        let t = "- one\n* two\n1. three\n\n> quoted\n\n---\n\n    indented\n\n```\nfenced\n```\n";
        let els = elements(t);
        assert_eq!(els.iter().filter(|(e, s)| *e == Element::ListBullet && s.len() == 1).count(), 2);
        assert!(has(t, Element::ListEnumerator, "1."));
        assert!(els.iter().any(|(e, s)| *e == Element::Blockquote && s.contains("quoted")));
        assert!(els.iter().any(|(e, _)| *e == Element::Hrule));
        assert!(els.iter().filter(|(e, _)| *e == Element::Verbatim).count() >= 2);
    }

    #[test]
    fn entities_comments_and_references() {
        let t = "a &amp; b &#169; c\n\n<!-- note -->\n\n[ref]: http://example.com \"Title\"\n";
        assert!(has(t, Element::HtmlEntity, "&amp;"));
        assert!(has(t, Element::HtmlEntity, "&#169;"));
        assert!(elements(t).iter().any(|(e, s)| *e == Element::Comment && s.contains("note")));
        assert!(has(t, Element::Reference, "[ref]: http://example.com \"Title\""));
    }

    #[test]
    fn nothing_inside_code_is_highlighted() {
        let t = "`http://in.code &amp;`\n\n```\nhttp://x.y\n[r]: z\n```\n";
        let els = elements(t);
        assert!(!els.iter().any(|(e, _)| matches!(e, Element::AutoLinkUrl | Element::HtmlEntity | Element::Reference)), "{els:?}");
    }

    #[test]
    fn segments_cover_text_contiguously_and_layer_styles() {
        let (theme, _) = Theme::parse("H1\nforeground: ff0000\nfont-size: 24px\n\nSTRONG\nfont-style: bold\n");
        let text = "# Hi **there** you\nplain\n";
        let segs = segments(text, &theme);
        // Contiguous, complete coverage.
        assert_eq!(segs.first().unwrap().range.start, 0);
        assert_eq!(segs.last().unwrap().range.end, text.len());
        for w in segs.windows(2) {
            assert_eq!(w[0].range.end, w[1].range.start);
        }
        let style_at = |needle: &str| {
            let at = text.find(needle).unwrap();
            segs.iter().find(|s| s.range.contains(&at)).unwrap().style
        };
        let strong = style_at("there");
        assert!(strong.bold, "bold from STRONG");
        assert_eq!(strong.size_pt, Some(24.0), "size inherited from H1");
        assert_eq!(strong.foreground, Rgba::from_hex("ff0000"));
        assert_eq!(style_at("plain"), Style::default());
    }

    #[test]
    fn handles_multibyte_text() {
        let (theme, _) = Theme::parse("EMPH\nfont-style: italic\n");
        let text = "héllo *wörld* — ✓\n";
        let segs = segments(text, &theme);
        for s in &segs {
            assert!(text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end));
        }
        let at = text.find("wörld").unwrap();
        assert!(segs.iter().find(|s| s.range.contains(&at)).unwrap().style.italic);
    }

    #[test]
    fn empty_and_pathological_input() {
        let (theme, _) = Theme::parse("");
        assert!(segments("", &theme).is_empty());
        let nasty = "*".repeat(2000) + &"[".repeat(500) + &"`".repeat(300);
        let segs = segments(&nasty, &theme);
        assert_eq!(segs.last().map(|s| s.range.end), Some(nasty.len()));
    }
}
