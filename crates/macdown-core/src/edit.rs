//! Text-editing behavior (ports of `NSTextView+Autocomplete` and the toolbar
//! actions in `MPDocument`).
//!
//! Every operation is a pure function from a [`TextState`] (text plus
//! selection) to a new one, so the GUI layer only has to feed events in and
//! apply the result. All positions are **character** indices.
//!
//! Where the original relied on unsigned-integer wraparound or could never
//! match its own pattern, this port does the evident intended thing; those
//! spots are called out in comments.

use regex::Regex;
use std::sync::OnceLock;
use unicode_general_category::{GeneralCategory as Gc, get_general_category};

/// Text plus selection, `start <= end`, in characters. A caret has
/// `start == end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextState {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

impl TextState {
    pub fn new(text: impl Into<String>, start: usize, end: usize) -> Self {
        let text = text.into();
        let len = text.chars().count();
        let (a, b) = (start.min(end).min(len), start.max(end).min(len));
        Self { text, start: a, end: b }
    }

    pub fn caret(text: impl Into<String>, at: usize) -> Self {
        Self::new(text, at, at)
    }

    pub fn has_selection(&self) -> bool {
        self.start != self.end
    }
}

/// Working copy as a char vector for O(1) indexing.
struct Buf {
    c: Vec<char>,
    start: usize,
    end: usize,
}

impl Buf {
    fn new(st: &TextState) -> Self {
        Self { c: st.text.chars().collect(), start: st.start, end: st.end }
    }
    fn finish(self) -> TextState {
        let len = self.c.len();
        TextState {
            text: self.c.iter().collect(),
            start: self.start.min(len),
            end: self.end.min(len).max(self.start.min(len)),
        }
    }
    fn replace(&mut self, from: usize, to: usize, with: &str) {
        self.c.splice(from..to, with.chars());
    }
    fn slice(&self, from: usize, to: usize) -> String {
        self.c[from..to].iter().collect()
    }
    /// Start of the line containing `i`.
    fn line_start(&self, i: usize) -> usize {
        self.c[..i.min(self.c.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
    }
    /// End of the line containing `i`, excluding its newline.
    fn line_content_end(&self, i: usize) -> usize {
        let i = i.min(self.c.len());
        self.c[i..].iter().position(|&c| c == '\n').map_or(self.c.len(), |p| i + p)
    }
    /// Range of whole lines touched by the selection, including the final
    /// newline (`-[NSString lineRangeForRange:]`). A selection ending right
    /// after a newline does not include the following line.
    fn line_range(&self) -> (usize, usize) {
        let last = if self.end > self.start { self.end - 1 } else { self.start };
        let from = self.line_start(self.start);
        let to = (self.line_content_end(last) + 1).min(self.c.len());
        (from, to.max(from))
    }
    fn first_non_ws_before(&self, loc: usize) -> usize {
        let loc = loc.min(self.c.len());
        let mut p = self.line_start(loc);
        while p < loc && crate::text::is_whitespace(self.c[p]) {
            p += 1;
        }
        p
    }
}

fn is_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            get_general_category(c),
            Gc::ConnectorPunctuation
                | Gc::DashPunctuation
                | Gc::OpenPunctuation
                | Gc::ClosePunctuation
                | Gc::InitialPunctuation
                | Gc::FinalPunctuation
                | Gc::OtherPunctuation
        )
}

// ---------------------------------------------------------------------------
// Matching characters
// ---------------------------------------------------------------------------

const PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('\'', '\''),
    ('"', '"'),
    ('\u{ff08}', '\u{ff09}'), // full-width parentheses
    ('\u{300c}', '\u{300d}'), // corner brackets
    ('\u{300e}', '\u{300f}'), // white corner brackets
    ('\u{2018}', '\u{2019}'), // single quotes
    ('\u{201c}', '\u{201d}'), // double quotes
    ('\u{2039}', '\u{203a}'), // single guillemets
    ('\u{00ab}', '\u{00bb}'), // double guillemets
    ('\u{3008}', '\u{3009}'), // CJK angle brackets
    ('\u{300a}', '\u{300b}'), // CJK double angle brackets
];

const MARKUP_CHARS: &[char] = &['*', '_', '`', '='];

/// Handles a single typed character: auto-closes a pair, types over a
/// closing character, or wraps the selection. `None` means "insert normally".
pub fn complete_matching_characters(st: &TextState, typed: &str, strikethrough: bool) -> Option<TextState> {
    let mut it = typed.chars();
    let (c, None) = (it.next()?, it.next()) else { return None };
    let mut b = Buf::new(st);
    if st.has_selection() {
        wrap_selection(&mut b, c, strikethrough).then(|| b.finish())
    } else {
        complete_at_caret(&mut b, c).then(|| b.finish())
    }
}

fn complete_at_caret(b: &mut Buf, c: char) -> bool {
    let loc = b.start;
    let n = b.c.get(loc).copied().unwrap_or(' ');
    let p = if loc > 0 { b.c[loc - 1] } else { ' ' };
    for &(open, close) in PAIRS {
        if is_boundary(n) && c == open && (is_boundary(p) || open != close) {
            b.replace(loc, loc, &format!("{open}{close}"));
            b.start = loc + 1;
            b.end = loc + 1;
            return true;
        } else if c == close && n == close {
            // Type over the closing character.
            b.start = loc + 1;
            b.end = loc + 1;
            return true;
        }
    }
    false
}

fn wrap_selection(b: &mut Buf, c: char, strikethrough: bool) -> bool {
    let close = PAIRS
        .iter()
        .find(|&&(o, _)| o == c)
        .map(|&(_, cl)| cl)
        .or_else(|| MARKUP_CHARS.contains(&c).then_some(c))
        .or_else(|| (strikethrough && c == '~').then_some(c));
    let Some(close) = close else { return false };
    let (s, e) = (b.start, b.end);
    b.replace(e, e, &close.to_string());
    b.replace(s, s, &c.to_string());
    b.start = s + 1;
    b.end = e + 1;
    true
}

/// Backspace between an empty pair (`(|)`) removes both characters.
pub fn delete_matching_characters(st: &TextState) -> Option<TextState> {
    if st.has_selection() {
        return None;
    }
    let mut b = Buf::new(st);
    let loc = st.start;
    if loc == 0 || loc >= b.c.len() {
        return None;
    }
    let (f, k) = (b.c[loc - 1], b.c[loc]);
    PAIRS.iter().any(|&(o, cl)| f == o && k == cl).then(|| {
        b.replace(loc - 1, loc + 1, "");
        b.start = loc - 1;
        b.end = loc - 1;
        b.finish()
    })
}

// ---------------------------------------------------------------------------
// Tabs and indentation
// ---------------------------------------------------------------------------

/// Inserts spaces up to the next 4-column tab stop.
pub fn insert_spaces_for_tab(st: &TextState) -> TextState {
    let mut b = Buf::new(st);
    let col = st.start - b.line_start(st.start);
    let n = 4 - col % 4;
    b.replace(st.start, st.end, &" ".repeat(n));
    b.start += n;
    b.end = b.start;
    b.finish()
}

/// Backspace after 2+ spaces removes back to the previous tab stop.
pub fn unindent_for_spaces_before(st: &TextState) -> Option<TextState> {
    if st.has_selection() {
        return None;
    }
    let mut b = Buf::new(st);
    let loc = st.start;
    let mut spaces = 0;
    while loc - spaces > 0 && b.c[loc - spaces - 1] == ' ' {
        spaces += 1;
        if spaces >= 4 {
            break;
        }
    }
    if spaces < 2 {
        return None;
    }
    let line_start = b.line_start(loc);
    if loc <= line_start {
        return None;
    }
    let mut offset = (loc - line_start) % 4;
    if offset == 0 {
        offset = 4;
    }
    offset = offset.min(spaces);
    b.replace(loc - offset, loc, "");
    b.start = loc - offset;
    b.end = b.start;
    Some(b.finish())
}

/// Prefixes every selected line with `padding` (Shift Right).
pub fn indent_selected_lines(st: &TextState, padding: &str) -> TextState {
    let mut b = Buf::new(st);
    let (from, to) = b.line_range();
    let region = b.slice(from, to);
    let lines: Vec<&str> = region.split('\n').collect();
    let plen = padding.chars().count();

    let last = lines.len() - 1;
    let mut out = Vec::with_capacity(lines.len());
    let (mut first_shift, mut total) = (0, 0);
    for (i, line) in lines.iter().enumerate() {
        // The empty tail after a trailing newline is not a real line.
        if i == last && line.is_empty() && lines.len() > 1 {
            out.push(String::new());
            continue;
        }
        // A lone empty line is indented too, so Tab on a blank line works.
        out.push(format!("{padding}{line}"));
        if i == 0 {
            first_shift = plen;
        }
        total += plen;
    }
    b.replace(from, to, &out.join("\n"));
    b.start = st.start + first_shift;
    b.end = st.end + total;
    b.finish()
}

/// Removes one level of indentation (a tab, or up to 4 spaces) from every
/// selected line (Shift Left / Shift+Tab).
pub fn unindent_selected_lines(st: &TextState) -> TextState {
    let mut b = Buf::new(st);
    let (from, to) = b.line_range();
    let region = b.slice(from, to);
    let (mut first, mut total) = (0, 0);
    let mut out = Vec::new();
    for (i, line) in region.split('\n').enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut shift = 0;
        while shift < 4 && shift < chars.len() {
            match chars[shift] {
                '\t' => {
                    shift += 1;
                    break;
                }
                ' ' => shift += 1,
                _ => break,
            }
        }
        if i == 0 {
            first = shift;
        }
        total += shift;
        out.push(chars[shift..].iter().collect::<String>());
    }
    b.replace(from, to, &out.join("\n"));
    // Original used unsigned arithmetic here and could wrap; clamp instead.
    b.start = st.start.saturating_sub(first).max(from);
    b.end = st.end.saturating_sub(total).max(b.start);
    b.finish()
}

// ---------------------------------------------------------------------------
// Inline markup toggles
// ---------------------------------------------------------------------------

fn surrounded(c: &[char], start: usize, end: usize, prefix: &[char], suffix: &[char]) -> bool {
    if c.len() < end + suffix.len() || start < prefix.len() {
        return false;
    }
    if &c[end..end + suffix.len()] != suffix || &c[start - prefix.len()..start] != prefix {
        return false;
    }
    // `*` needs care: emphasis must not match inside strong (`**`), but
    // strong-emphasis (`***`) still counts as emphasis.
    if prefix != ['*'] || suffix != ['*'] {
        return true;
    }
    if surrounded(c, start, end, &['*'; 3], &['*'; 3]) {
        return true;
    }
    !surrounded(c, start, end, &['*'; 2], &['*'; 2])
}

/// Wraps the selection in `prefix`/`suffix`, or removes them if already
/// there. Returns the new state and whether markup was added.
pub fn toggle_markup(st: &TextState, prefix: &str, suffix: &str) -> (TextState, bool) {
    let mut b = Buf::new(st);
    let (p, s): (Vec<char>, Vec<char>) = (prefix.chars().collect(), suffix.chars().collect());
    if surrounded(&b.c, st.start, st.end, &p, &s) {
        b.replace(st.end, st.end + s.len(), "");
        b.replace(st.start - p.len(), st.start, "");
        b.start = st.start - p.len();
        b.end = st.end - p.len();
        (b.finish(), false)
    } else {
        b.replace(st.end, st.end, suffix);
        b.replace(st.start, st.start, prefix);
        b.start = st.start + p.len();
        b.end = st.end + p.len();
        (b.finish(), true)
    }
}

/// `[text]()` / `![text]()` toggle. When markup is added the caret moves
/// into the parentheses, filled with `clipboard_url` (selected) if given.
pub fn toggle_link(st: &TextState, image: bool, clipboard_url: Option<&str>) -> TextState {
    let (out, inserted) = toggle_markup(st, if image { "![" } else { "[" }, "]()");
    if !inserted {
        return out;
    }
    let mut b = Buf::new(&out);
    let at = out.end + 2;
    b.start = at;
    b.end = at;
    if let Some(url) = clipboard_url {
        b.replace(at, at, url);
        b.end = at + url.chars().count();
    }
    b.finish()
}

// ---------------------------------------------------------------------------
// Block toggles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    OrderedList,
    UnorderedList,
    Blockquote,
}

impl BlockKind {
    /// Regex matching the block marker at line start (with its space).
    fn marker(self) -> &'static Regex {
        static RE: OnceLock<[Regex; 3]> = OnceLock::new();
        let r = RE.get_or_init(|| {
            [
                // The original's pattern was `^[0-9]+ \S` (no dot) and so
                // never recognized `1. foo`; toggling twice stacked markers.
                Regex::new(r"^[0-9]+\. ").unwrap(),
                Regex::new(r"^[*+-] ").unwrap(),
                Regex::new(r"^> ").unwrap(),
            ]
        });
        &r[self as usize]
    }

    /// A line "has" the marker only if real text follows it.
    fn has_marker(self, line: &str) -> bool {
        self.marker().find(line).is_some_and(|m| line[m.end()..].chars().next().is_some_and(|c| !c.is_whitespace()))
    }
}

/// Adds `prefix` (e.g. `"- "`) to each selected line, or removes the marker
/// if every line already has one.
pub fn toggle_block(st: &TextState, kind: BlockKind, prefix: &str) -> TextState {
    let mut b = Buf::new(st);
    let (from, to) = b.line_range();
    let mut region = b.slice(from, to);
    let trailing_newline = region.ends_with('\n');
    if trailing_newline {
        region.pop();
    }
    let lines: Vec<&str> = region.split('\n').collect();
    let marked = lines.iter().all(|l| kind.has_marker(l));
    let plen = prefix.chars().count();

    let mut out = Vec::with_capacity(lines.len());
    let (mut first, mut total) = (0usize, 0usize);
    for (i, line) in lines.iter().enumerate() {
        if marked {
            // Remove the actual marker (the original removed `prefix.len()`
            // chars, which mangles e.g. "10. x").
            let n = kind.marker().find(line).map_or(0, |m| line[..m.end()].chars().count());
            out.push(line.chars().skip(n).collect::<String>());
            if i == 0 {
                first = n;
            }
            total += n;
        } else {
            out.push(format!("{prefix}{line}"));
            if !line.is_empty() {
                total += plen;
            }
            if i == 0 {
                first = plen;
            }
        }
    }
    let mut joined = out.join("\n");
    if trailing_newline {
        joined.push('\n');
    }
    b.replace(from, to, &joined);

    if marked {
        b.start = st.start.saturating_sub(first).max(from);
        b.end = st.end.saturating_sub(total).max(b.start);
    } else {
        // The selection keeps covering the same text, past the new prefixes.
        b.start = st.start + first;
        let added = if st.has_selection() { total } else { total.max(plen) };
        b.end = st.end + added;
    }
    b.finish()
}

/// Converts selected lines to ATX headings of `level` (1-6), or to plain
/// paragraphs for level 0.
pub fn make_header(st: &TextState, level: usize) -> TextState {
    assert!(level <= 6, "level must be 0-6");
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^(?:#+ )*").unwrap());

    let mut b = Buf::new(st);
    let (from, to) = b.line_range();
    let region = b.slice(from, to);
    let header = if level == 0 { String::new() } else { format!("{} ", "#".repeat(level)) };
    let hlen = header.chars().count() as isize;

    let lines: Vec<&str> = region.split('\n').collect();
    let multi = lines.len() > 1;
    let (mut first, mut total) = (0isize, 0isize);
    let mut out = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        // Leave blank lines alone unless it's the only line.
        if multi && line.trim().is_empty() {
            out.push(line.to_string());
            continue;
        }
        let existing = re.find(line).map_or(0, |m| m.end());
        out.push(format!("{header}{}", &line[existing..]));
        let shift = hlen - line[..existing].chars().count() as isize;
        if i == 0 {
            first = shift;
        }
        total += shift;
    }
    b.replace(from, to, &out.join("\n"));
    let shift = |v: usize, by: isize| (v as isize + by).max(from as isize) as usize;
    b.start = shift(st.start, first);
    b.end = shift(st.end, total).max(b.start);
    b.finish()
}

/// Shift+Enter style break: a plain newline on an empty line, otherwise a
/// blank line (`\n\n`) so the next text starts a new paragraph.
pub fn insert_new_paragraph(st: &TextState) -> TextState {
    let mut b = Buf::new(st);
    let on_empty_line =
        !st.has_selection() && b.line_start(st.start) == st.start && b.line_content_end(st.start) == st.start;
    let ins = if on_empty_line { "\n" } else { "\n\n" };
    b.replace(st.start, st.end, ins);
    b.start = st.start + ins.len();
    b.end = b.start;
    b.finish()
}

// ---------------------------------------------------------------------------
// Enter key
// ---------------------------------------------------------------------------

/// Options for [`smart_enter`] (`editorInsertPrefixInBlock`,
/// `editorAutoIncrementNumberedLists`).
#[derive(Debug, Clone, Copy)]
pub struct EnterOptions {
    pub insert_prefix_in_block: bool,
    pub auto_increment_numbered_lists: bool,
}

impl Default for EnterOptions {
    fn default() -> Self {
        Self { insert_prefix_in_block: true, auto_increment_numbered_lists: true }
    }
}

/// What Enter should do, or `None` for a plain newline. Tries, in order:
/// list continuation, blockquote continuation, indent preservation.
pub fn smart_enter(st: &TextState, opts: EnterOptions) -> Option<TextState> {
    if opts.insert_prefix_in_block {
        if let Some(s) = complete_next_list_item(st, opts.auto_increment_numbered_lists) {
            return Some(s);
        }
        if let Some(s) = complete_next_blockquote_line(st) {
            return Some(s);
        }
    }
    complete_next_indented_line(st)
}

fn insert_at_caret(b: &mut Buf, at: usize, text: &str) {
    b.replace(at, at, text);
    b.start = at + text.chars().count();
    b.end = b.start;
}

fn complete_next_list_item(st: &TextState, auto_increment: bool) -> Option<TextState> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^(\s*)((?:[*+-]\s+)?)((?:\d+\.\s+)?)(\S)?").unwrap());

    let mut b = Buf::new(st);
    if st.has_selection() || b.c.is_empty() {
        return None;
    }
    let loc = st.start;
    let start = b.line_start(loc);
    // Nothing but whitespace before the caret: plain newline.
    if b.first_non_ws_before(loc) == loc {
        return None;
    }
    let line = b.slice(start, loc);
    let caps = re.captures(&line)?;
    let indent = caps[1].to_string();
    let ul = caps.get(2).map_or("", |m| m.as_str());
    let ol = caps.get(3).map_or("", |m| m.as_str());
    let line_has_text = caps.get(4).is_some();

    if !line_has_text {
        // Enter on an empty list item ends the list: clear the item and
        // keep the indent on the fresh line.
        if ul.is_empty() && ol.is_empty() {
            return None;
        }
        b.replace(start, loc, "");
        insert_at_caret(&mut b, start, &format!("\n{indent}"));
        return Some(b.finish());
    }

    let marker = if !ul.is_empty() {
        // Drop one trailing whitespace char, re-added below as a single space.
        let mut m: Vec<char> = ul.chars().collect();
        m.pop();
        m.into_iter().collect::<String>()
    } else if !ol.is_empty() {
        let n: u64 = ol.trim().trim_end_matches('.').parse().ok()?;
        format!("{}.", if auto_increment { n + 1 } else { n })
    } else {
        return None;
    };
    insert_at_caret(&mut b, loc, &format!("\n{indent}{marker} "));
    Some(b.finish())
}

fn complete_next_blockquote_line(st: &TextState) -> Option<TextState> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^((?:> ?)+)").unwrap());

    let mut b = Buf::new(st);
    if st.has_selection() || b.c.is_empty() {
        return None;
    }
    let start = b.line_start(st.start);
    let end = b.line_content_end(st.start);
    let line = b.slice(start, end);
    let markers = re.captures(&line)?[1].to_string();
    insert_at_caret(&mut b, st.start, &format!("\n{markers}"));
    Some(b.finish())
}

fn complete_next_indented_line(st: &TextState) -> Option<TextState> {
    let mut b = Buf::new(st);
    if st.has_selection() {
        return None;
    }
    let start = b.line_start(st.start);
    let end = b.first_non_ws_before(st.start);
    if end <= start {
        return None;
    }
    let indent = b.slice(start, end);
    insert_at_caret(&mut b, st.start, &format!("\n{indent}"));
    Some(b.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `‹` and `›` mark the selection (caret = both together as `|`).
    fn st(s: &str) -> TextState {
        let chars: Vec<char> = s.chars().collect();
        if let Some(bar) = chars.iter().position(|&c| c == '|') {
            let text: String = chars.iter().filter(|&&c| c != '|').collect();
            return TextState::caret(text, bar);
        }
        let a = chars.iter().position(|&c| c == '‹').expect("marker");
        let z = chars.iter().position(|&c| c == '›').expect("marker") - 1;
        let text: String = chars.iter().filter(|&&c| c != '‹' && c != '›').collect();
        TextState::new(text, a, z)
    }

    fn show(s: &TextState) -> String {
        let mut c: Vec<char> = s.text.chars().collect();
        if s.start == s.end {
            c.insert(s.start, '|');
        } else {
            c.insert(s.end, '›');
            c.insert(s.start, '‹');
        }
        c.into_iter().collect()
    }

    fn typed(input: &str, ch: &str) -> Option<String> {
        complete_matching_characters(&st(input), ch, true).map(|s| show(&s))
    }

    #[test]
    fn auto_closes_pairs_at_boundaries() {
        assert_eq!(typed("|", "("), Some("(|)".into()));
        assert_eq!(typed("a |", "["), Some("a [|]".into()));
        assert_eq!(typed("|\n", "{"), Some("{|}\n".into()));
        assert_eq!(typed("|", "\""), Some("\"|\"".into()));
    }

    #[test]
    fn does_not_close_before_a_word_or_inside_one() {
        assert_eq!(typed("|abc", "("), None, "next char is a letter");
        // A quote right after a letter is an apostrophe, not an opener.
        assert_eq!(typed("don|", "'"), None);
        assert_eq!(typed("x|", "a"), None);
    }

    #[test]
    fn types_over_closing_character() {
        assert_eq!(typed("(a|)", ")"), Some("(a)|".into()));
        assert_eq!(typed("\"a|\"", "\""), Some("\"a\"|".into()));
        assert_eq!(typed("a|b", ")"), None);
    }

    #[test]
    fn wraps_selection() {
        assert_eq!(typed("a ‹word› b", "("), Some("a (‹word›) b".into()));
        assert_eq!(typed("‹x›", "*"), Some("*‹x›*".into()));
        assert_eq!(typed("‹x›", "`"), Some("`‹x›`".into()));
        assert_eq!(typed("‹x›", "z"), None);
        assert_eq!(typed("‹x›", "~"), Some("~‹x›~".into()));
        assert_eq!(complete_matching_characters(&st("‹x›"), "~", false), None);
        assert_eq!(typed("‹x›", "ab"), None, "multi-char input is never intercepted");
    }

    #[test]
    fn backspace_removes_empty_pairs() {
        let d = |s: &str| delete_matching_characters(&st(s)).map(|r| show(&r));
        assert_eq!(d("(|)"), Some("|".into()));
        assert_eq!(d("a\"|\"b"), Some("a|b".into()));
        assert_eq!(d("(|x)"), None);
        assert_eq!(d("|()"), None);
        assert_eq!(d("(‹›)"), Some("|".into()));
        assert_eq!(d("(‹a›)"), None, "selection: leave to normal delete");
    }

    #[test]
    fn tab_inserts_to_next_stop() {
        assert_eq!(show(&insert_spaces_for_tab(&st("|"))), "    |");
        assert_eq!(show(&insert_spaces_for_tab(&st("ab|"))), "ab  |");
        assert_eq!(show(&insert_spaces_for_tab(&st("abcd|"))), "abcd    |");
        assert_eq!(show(&insert_spaces_for_tab(&st("x\nab|"))), "x\nab  |");
    }

    #[test]
    fn backspace_unindents_spaces() {
        let u = |s: &str| unindent_for_spaces_before(&st(s)).map(|r| show(&r));
        assert_eq!(u("        |"), Some("    |".into()));
        assert_eq!(u("      |"), Some("    |".into()), "6 -> stop at column 4");
        assert_eq!(u("ab  |"), Some("ab|".into()));
        assert_eq!(u("a |"), None, "a single space is deleted normally");
        assert_eq!(u("ab|"), None);
    }

    #[test]
    fn toggles_inline_markup() {
        let (r, on) = toggle_markup(&st("a ‹b› c"), "**", "**");
        assert!(on);
        assert_eq!(show(&r), "a **‹b›** c");
        let (r, on) = toggle_markup(&r, "**", "**");
        assert!(!on);
        assert_eq!(show(&r), "a ‹b› c");

        let (r, _) = toggle_markup(&st("|"), "*", "*");
        assert_eq!(show(&r), "*|*");
    }

    #[test]
    fn emphasis_ignores_strong_but_not_strong_emphasis() {
        // Inside **strong**, toggling emphasis must ADD, not remove.
        let (r, on) = toggle_markup(&st("**‹b›**"), "*", "*");
        assert!(on);
        assert_eq!(show(&r), "***‹b›***");
        // Inside ***both***, toggling emphasis removes one level.
        let (r, on) = toggle_markup(&st("***‹b›***"), "*", "*");
        assert!(!on);
        assert_eq!(show(&r), "**‹b›**");
        let (_, on) = toggle_markup(&st("*‹b›*"), "*", "*");
        assert!(!on);
    }

    #[test]
    fn link_and_image_toggle() {
        assert_eq!(show(&toggle_link(&st("‹site›"), false, None)), "[site](|)");
        assert_eq!(
            show(&toggle_link(&st("‹site›"), false, Some("http://x.y"))),
            "[site](‹http://x.y›)"
        );
        assert_eq!(show(&toggle_link(&st("‹alt›"), true, None)), "![alt](|)");
        // Toggling off removes the brackets and keeps the selection.
        assert_eq!(show(&toggle_link(&st("[‹site›]()"), false, None)), "‹site›");
    }

    #[test]
    fn block_toggle_adds_and_removes() {
        let t = |s: &str, k, p| show(&toggle_block(&st(s), k, p));
        // The selection keeps covering the same text, after the new markers.
        assert_eq!(t("‹one\ntwo›", BlockKind::UnorderedList, "- "), "- ‹one\n- two›");
        assert_eq!(t("- ‹one\n- two›", BlockKind::UnorderedList, "- "), "‹one\ntwo›");
        assert_eq!(t("a|b", BlockKind::Blockquote, "> "), "> a|b");
        assert_eq!(t("> a|b", BlockKind::Blockquote, "> "), "a|b");
        // Mixed: one line unmarked, so everything gets (another) marker.
        assert_eq!(t("‹- a\nb›", BlockKind::UnorderedList, "- "), "- ‹- a\n- b›");
    }

    #[test]
    fn ordered_list_toggle_round_trips() {
        // The original could not remove "1. x" at all.
        let on = toggle_block(&st("‹x\ny›"), BlockKind::OrderedList, "1. ");
        assert_eq!(show(&on), "1. ‹x\n1. y›");
        assert_eq!(show(&toggle_block(&on, BlockKind::OrderedList, "1. ")), "‹x\ny›");
        assert_eq!(show(&toggle_block(&st("10. x|"), BlockKind::OrderedList, "1. ")), "x|");
    }

    #[test]
    fn block_toggle_keeps_trailing_newline() {
        let r = toggle_block(&st("‹a\n›b"), BlockKind::UnorderedList, "* ");
        assert_eq!(r.text, "* a\nb");
    }

    #[test]
    fn headers() {
        let h = |s: &str, l| show(&make_header(&st(s), l));
        assert_eq!(h("ti|tle", 2), "## ti|tle");
        assert_eq!(h("# ti|tle", 3), "### ti|tle");
        assert_eq!(h("### ti|tle", 1), "# ti|tle");
        assert_eq!(h("## ti|tle", 0), "ti|tle");
        assert_eq!(h("‹a\n\nb›", 1), "# ‹a\n\n# b›", "blank lines are left alone");
        assert_eq!(make_header(&st("# # x|"), 2).text, "## x");
    }

    #[test]
    fn indent_and_unindent() {
        assert_eq!(show(&indent_selected_lines(&st("‹a\nb›"), "\t")), "\t‹a\n\tb›");
        assert_eq!(show(&indent_selected_lines(&st("a|b"), "    ")), "    a|b");
        assert_eq!(show(&indent_selected_lines(&st("|"), "  ")), "  |", "blank line");
        assert_eq!(indent_selected_lines(&st("‹a\n›b"), "  ").text, "  a\nb");

        assert_eq!(show(&unindent_selected_lines(&st("\t‹a\n\tb›"))), "‹a\nb›");
        assert_eq!(show(&unindent_selected_lines(&st("      ab|"))), "  ab|");
        assert_eq!(show(&unindent_selected_lines(&st("ab|"))), "ab|", "nothing to remove");
        // Caret inside the indentation must not underflow or leave the line.
        assert_eq!(show(&unindent_selected_lines(&st("\n |  x"))), "\n|x");
    }

    #[test]
    fn new_paragraph() {
        assert_eq!(show(&insert_new_paragraph(&st("ab|"))), "ab\n\n|");
        assert_eq!(show(&insert_new_paragraph(&st("ab\n|"))), "ab\n\n|");
        assert_eq!(show(&insert_new_paragraph(&st("|"))), "\n|");
    }

    fn enter(s: &str) -> Option<String> {
        smart_enter(&st(s), EnterOptions::default()).map(|r| show(&r))
    }

    #[test]
    fn enter_continues_bullets() {
        assert_eq!(enter("- one|"), Some("- one\n- |".into()));
        assert_eq!(enter("* one|"), Some("* one\n* |".into()));
        assert_eq!(enter("+ one|"), Some("+ one\n+ |".into()));
        assert_eq!(enter("  - nested|"), Some("  - nested\n  - |".into()));
        assert_eq!(enter("- one|\n- two"), Some("- one\n- |\n- two".into()));
    }

    #[test]
    fn enter_continues_and_increments_numbers() {
        assert_eq!(enter("1. one|"), Some("1. one\n2. |".into()));
        assert_eq!(enter("9. nine|"), Some("9. nine\n10. |".into()));
        let no_inc = EnterOptions { auto_increment_numbered_lists: false, ..Default::default() };
        assert_eq!(smart_enter(&st("3. x|"), no_inc).map(|r| show(&r)), Some("3. x\n3. |".into()));
    }

    #[test]
    fn enter_on_empty_item_ends_the_list() {
        assert_eq!(enter("- one\n- |"), Some("- one\n\n|".into()));
        assert_eq!(enter("1. one\n2. |"), Some("1. one\n\n|".into()));
        assert_eq!(enter("  - a\n  - |"), Some("  - a\n\n  |".into()));
    }

    #[test]
    fn enter_in_middle_of_item_splits_it() {
        assert_eq!(enter("- foo|bar"), Some("- foo\n- |bar".into()));
    }

    #[test]
    fn enter_continues_blockquotes() {
        assert_eq!(enter("> quote|"), Some("> quote\n> |".into()));
        assert_eq!(enter(">> deep|"), Some(">> deep\n>> |".into()));
        assert_eq!(enter(">tight|"), Some(">tight\n>|".into()));
    }

    #[test]
    fn enter_preserves_indentation_otherwise() {
        assert_eq!(enter("    code|"), Some("    code\n    |".into()));
        assert_eq!(enter("\tcode|"), Some("\tcode\n\t|".into()));
        assert_eq!(enter("plain|"), None, "plain newline");
        assert_eq!(enter("|"), None);
        // Not a list item, but the indent before the caret is carried over.
        assert_eq!(enter("   |x"), Some("   \n   |x".into()));
        assert_eq!(enter("‹a›"), None, "selection: plain newline");
    }

    #[test]
    fn enter_respects_prefix_option() {
        let off = EnterOptions { insert_prefix_in_block: false, ..Default::default() };
        assert_eq!(smart_enter(&st("- one|"), off), None);
        assert_eq!(smart_enter(&st("> q|"), off), None);
        // Indent preservation still applies.
        assert_eq!(smart_enter(&st("  x|"), off).map(|r| show(&r)), Some("  x\n  |".into()));
    }

    #[test]
    fn operations_never_panic_on_odd_input() {
        // Exhaustively poke every operation at every selection of tricky text.
        let texts = ["", "\n", "é\n- ü\n", "> \n\n", "  \t- 9. x\n", "((\"\")))", "😀*a*\r\nb"];
        for t in texts {
            let n = t.chars().count();
            for a in 0..=n {
                for z in a..=n {
                    let s = TextState::new(t, a, z);
                    let _ = complete_matching_characters(&s, "(", true);
                    let _ = complete_matching_characters(&s, ")", true);
                    let _ = delete_matching_characters(&s);
                    let _ = insert_spaces_for_tab(&s);
                    let _ = unindent_for_spaces_before(&s);
                    let _ = indent_selected_lines(&s, "\t");
                    let _ = unindent_selected_lines(&s);
                    let _ = toggle_markup(&s, "**", "**");
                    let _ = toggle_link(&s, true, Some("u"));
                    let _ = toggle_block(&s, BlockKind::OrderedList, "1. ");
                    let _ = toggle_block(&s, BlockKind::Blockquote, "> ");
                    let _ = make_header(&s, 3);
                    let _ = make_header(&s, 0);
                    let _ = insert_new_paragraph(&s);
                    let _ = smart_enter(&s, EnterOptions::default());
                }
            }
        }
    }
}
