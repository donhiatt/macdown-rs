//! Markdown → HTML (replaces hoedown + `hoedown_html_patch.c` + the
//! Markdown half of `MPRenderer`).
//!
//! Output is shaped to match what MacDown's preview CSS/JS expects:
//! * code blocks as `<div><pre><code class="language-x">` (Prism),
//! * headings carry `id="toc_N"` and `[TOC]` expands to `<ul class="toc">`,
//! * task list items use `class="task-list-item"` with enabled checkboxes,
//! * math is emitted as `\(..\)` / `\[..\]` for MathJax.

use crate::frontmatter;
use comrak::{
    adapters::{HeadingAdapter, HeadingMeta},
    nodes::{NodeHtmlBlock, NodeValue},
    options::Plugins, parse_document, Arena, Options,
};
use regex::Regex;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};

/// Markdown/renderer switches (the subset of `MPPreferences` that affects
/// HTML generation).
#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub autolink: bool,
    pub footnotes: bool,
    pub highlight: bool,
    pub superscript: bool,
    pub strikethrough: bool,
    pub tables: bool,
    pub underline: bool,
    pub math: bool,
    pub smartypants: bool,
    pub hard_wrap: bool,
    pub task_list: bool,
    pub line_numbers: bool,
    /// Treat `lang:info` in a fence as language plus extra information.
    pub code_block_info: bool,
    pub toc: bool,
    pub detect_front_matter: bool,
}

impl Default for RenderOptions {
    /// A friendly all-round set (GitHub-flavored features on). MacDown's
    /// actual first-launch values live in `Preferences::default()`.
    fn default() -> Self {
        Self {
            autolink: true,
            footnotes: true,
            highlight: false,
            superscript: false,
            strikethrough: true,
            tables: true,
            underline: true,
            math: false,
            smartypants: false,
            hard_wrap: false,
            task_list: true,
            line_numbers: false,
            code_block_info: false,
            toc: false,
            detect_front_matter: false,
        }
    }
}

/// Prism language alias and dependency data.
#[derive(Debug, Clone, Default)]
pub struct LanguageMap {
    /// e.g. `js` → `javascript` (from `syntax_highlighting.json`).
    pub aliases: HashMap<String, String>,
    /// e.g. `cpp` → [`c`] (from Prism's `components.js`).
    pub requires: HashMap<String, Vec<String>>,
}

impl LanguageMap {
    /// Parses the `aliases` object of `syntax_highlighting.json`.
    pub fn from_aliases_json(json: &str) -> Result<Self, serde_json::Error> {
        #[derive(serde::Deserialize)]
        struct File {
            #[serde(default)]
            aliases: HashMap<String, String>,
        }
        let f: File = serde_json::from_str(json)?;
        Ok(Self { aliases: f.aliases, requires: HashMap::new() })
    }

    /// Fills `requires` from Prism's `components.js` (`components.languages`),
    /// where each language's `require` is a string or an array of strings.
    pub fn with_prism_components(mut self, components: &serde_json::Value) -> Self {
        if let Some(langs) = components.get("languages").and_then(|l| l.as_object()) {
            for (name, info) in langs {
                let reqs: Vec<String> = match info.get("require") {
                    Some(serde_json::Value::String(s)) => vec![s.clone()],
                    Some(serde_json::Value::Array(a)) => {
                        a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
                    }
                    _ => continue,
                };
                self.requires.insert(name.clone(), reqs);
            }
        }
        self
    }

    /// Moves `lang` to the root of the dependency list, then does the same for
    /// everything it requires (mirrors `add_to_languages` in `MPRenderer.m`).
    fn add(&self, lang: &str, out: &mut Vec<String>) {
        out.retain(|l| l != lang);
        out.insert(0, lang.to_owned());
        if let Some(reqs) = self.requires.get(lang) {
            for r in reqs {
                self.add(r, out);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RenderOutput {
    /// Body HTML (front matter table first, if any).
    pub html: String,
    /// Prism languages used by code blocks, dependencies first.
    pub languages: Vec<String>,
}

struct TocAdapter {
    headings: Mutex<Vec<(u8, String)>>,
}

impl HeadingAdapter for TocAdapter {
    fn enter(&self, out: &mut dyn std::fmt::Write, h: &HeadingMeta) -> std::fmt::Result {
        let mut hs = self.headings.lock().unwrap();
        write!(out, "<h{} id=\"toc_{}\">", h.level, hs.len())?;
        hs.push((h.level, h.content.clone()));
        Ok(())
    }
    fn exit(&self, out: &mut dyn std::fmt::Write, h: &HeadingMeta) -> std::fmt::Result {
        write!(out, "</h{}>", h.level)
    }
}

pub fn escape_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

fn comrak_options(o: &RenderOptions) -> Options<'static> {
    let mut c = Options::default();
    c.extension.autolink = o.autolink;
    c.extension.footnotes = o.footnotes;
    c.extension.highlight = o.highlight;
    c.extension.superscript = o.superscript;
    c.extension.strikethrough = o.strikethrough;
    c.extension.table = o.tables;
    c.extension.underline = o.underline;
    c.extension.tasklist = o.task_list;
    c.extension.math_dollars = o.math;
    c.parse.smart = o.smartypants;
    c.render.hardbreaks = o.hard_wrap;
    c.render.tasklist_classes = o.task_list;
    // Users write raw HTML in Markdown; hoedown passed it through.
    c.render.r#unsafe = true;
    c
}

/// Splits `lang[:info]` and resolves aliases. Returns `(language, info)`.
fn split_info(info_string: &str, o: &RenderOptions, map: &LanguageMap) -> (Option<String>, String) {
    let first = info_string.split_whitespace().next().unwrap_or("");
    let (lang, extra) = if o.code_block_info {
        match first.split_once(':') {
            Some((l, e)) => (l, e.to_owned()),
            None => (first, String::new()),
        }
    } else {
        (first, String::new())
    };
    if lang.is_empty() {
        return (None, extra);
    }
    let lang = map.aliases.get(lang).map_or(lang, String::as_str);
    (Some(lang.to_owned()), extra)
}

fn code_block_html(
    literal: &str,
    info_string: &str,
    o: &RenderOptions,
    map: &LanguageMap,
    languages: &mut Vec<String>,
) -> String {
    let (lang, extra) = split_info(info_string, o, map);
    if let Some(l) = &lang {
        map.add(l, languages);
    }
    let mut h = String::from("<div><pre");
    if o.line_numbers {
        h.push_str(" class=\"line-numbers\"");
    }
    if !extra.is_empty() {
        let _ = write!(h, " data-information=\"{extra}\"");
    }
    let _ = write!(
        h,
        "><code class=\"language-{}\">",
        lang.as_deref().map_or("none".into(), escape_html)
    );
    // Drop the final newline so Prism doesn't render a blank last line.
    h.push_str(&escape_html(&expand_tabs(literal.strip_suffix('\n').unwrap_or(literal))));
    h.push_str("</code></pre></div>\n");
    h
}

/// Expands tabs to 4-column stops, as hoedown does, so tab-indented code
/// looks the same in the preview.
fn expand_tabs(text: &str) -> String {
    if !text.contains('\t') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut col = 0usize;
    for ch in text.chars() {
        match ch {
            '\t' => {
                let n = 4 - col % 4;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\n' => {
                out.push('\n');
                col = 0;
            }
            c => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// Small output-shape fixes so styles written for hoedown's HTML keep
/// working: void elements without the XHTML slash, and table alignment as
/// an inline `text-align` style.
fn hoedown_compat(html: &str) -> String {
    static VOID: OnceLock<Regex> = OnceLock::new();
    static ALIGN: OnceLock<Regex> = OnceLock::new();
    let void = VOID.get_or_init(|| Regex::new(r"(<(?:br|hr|img)\b[^<>]*?)\s*/>").unwrap());
    let align = ALIGN.get_or_init(|| Regex::new(r#"<(th|td) align="(left|center|right)""#).unwrap());
    let html = void.replace_all(html, "$1>");
    align.replace_all(&html, r#"<$1 style="text-align: $2""#).into_owned()
}

/// Builds the `[TOC]` replacement (port of `hoedown_patch_render_toc_header`).
fn toc_html(headings: &[(u8, String)]) -> String {
    let mut out = String::new();
    let (mut current, mut offset) = (0i32, 0i32);
    for (i, (level, text)) in headings.iter().enumerate() {
        let mut level = *level as i32;
        if current == 0 {
            offset = level - 1;
        }
        level -= offset;
        if level > current {
            while level > current {
                out.push_str(if current == 0 { "<ul class=\"toc\">\n<li>\n" } else { "<ul>\n<li>\n" });
                current += 1;
            }
        } else if level < current {
            out.push_str("</li>\n");
            while level < current {
                out.push_str("</ul>\n</li>\n");
                current -= 1;
            }
            out.push_str("<li>\n");
        } else {
            out.push_str("</li>\n<li>\n");
        }
        let _ = writeln!(out, "<a href=\"#toc_{i}\">{}</a>", escape_html(text));
    }
    while current > 0 {
        out.push_str("</li>\n</ul>\n");
        current -= 1;
    }
    out
}

/// Rewrites comrak's math spans to the delimiters MathJax scans for.
fn rewrite_math(html: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?s)<span data-math-style="(inline|display)">(.*?)</span>"#).unwrap()
    });
    re.replace_all(html, |c: &regex::Captures| {
        if &c[1] == "display" {
            format!("\\[{}\\]", &c[2])
        } else {
            format!("\\({}\\)", &c[2])
        }
    })
    .into_owned()
}

/// Hoedown emitted clickable checkboxes (tasklist.js wires them up); comrak
/// emits `disabled` ones.
fn enable_checkboxes(html: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"<input type="checkbox" class="task-list-item-checkbox"( checked="")? disabled="" />"#)
            .unwrap()
    });
    re.replace_all(html, |c: &regex::Captures| {
        if c.get(1).is_some() { r#"<input type="checkbox" checked>"# } else { r#"<input type="checkbox">"# }
    })
    .into_owned()
}

pub fn render_markdown(text: &str, opts: &RenderOptions, langs: &LanguageMap) -> RenderOutput {
    let mut front = String::new();
    let mut body = text;
    if opts.detect_front_matter
        && let Some((value, offset)) = frontmatter::parse(text)
    {
        front = frontmatter::html_table(&value);
        body = &text[offset..];
    }

    let copts = comrak_options(opts);
    let arena = Arena::new();
    let root = parse_document(&arena, body, &copts);

    let mut languages = Vec::new();
    for node in root.descendants() {
        let mut data = node.data.borrow_mut();
        let replacement = match &data.value {
            NodeValue::CodeBlock(cb) => {
                Some(code_block_html(&cb.literal, &cb.info, opts, langs, &mut languages))
            }
            _ => None,
        };
        if let Some(literal) = replacement {
            let mut block = NodeHtmlBlock::default();
            block.block_type = 6;
            block.literal = literal;
            data.value = NodeValue::HtmlBlock(block);
        }
    }

    let adapter = TocAdapter { headings: Mutex::new(Vec::new()) };
    let mut plugins = Plugins::default();
    plugins.render.heading_adapter = Some(&adapter);
    let mut html = String::new();
    comrak::format_html_with_plugins(root, &copts, &mut html, &plugins)
        .expect("writing to a String cannot fail");

    html = hoedown_compat(&html);
    if opts.math {
        html = rewrite_math(&html);
    }
    if opts.task_list {
        html = enable_checkboxes(&html);
    }
    if opts.toc {
        static RE: OnceLock<Regex> = OnceLock::new();
        let re = RE.get_or_init(|| Regex::new(r"(?i)<p.*?>\s*\[TOC\]\s*</p>").unwrap());
        let toc = toc_html(&adapter.headings.lock().unwrap());
        html = re.replace_all(&html, regex::NoExpand(&toc)).into_owned();
    }
    if !front.is_empty() {
        html = format!("{front}\n{html}");
    }
    RenderOutput { html, languages }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(md: &str, o: &RenderOptions) -> RenderOutput {
        let map = LanguageMap::from_aliases_json(include_str!("../../../resources/syntax_highlighting.json")).unwrap();
        render_markdown(md, o, &map)
    }

    fn html(md: &str) -> String {
        render(md, &RenderOptions::default()).html
    }

    #[test]
    fn basic_markdown() {
        assert_eq!(html("# Hi\n\nSome *text*.\n"), "<h1 id=\"toc_0\">Hi</h1>\n<p>Some <em>text</em>.</p>\n");
    }

    #[test]
    fn output_matches_hoedown_shapes() {
        let o = RenderOptions::default();
        let html = render("a  \nb\n\n---\n\n![x](y.png)\n", &o).html;
        assert!(html.contains("<br>") && !html.contains("<br />"), "{html}");
        assert!(html.contains("<hr>") && html.contains("<img src=\"y.png\" alt=\"x\">"), "{html}");
        let t = render("|a|b|\n|:-|-:|\n|1|2|\n", &o).html;
        assert!(t.contains("<th style=\"text-align: left\">") && t.contains("<td style=\"text-align: right\">"), "{t}");
        assert!(!t.contains("align=\""), "{t}");
    }

    #[test]
    fn tabs_in_code_expand_to_four_column_stops() {
        assert_eq!(expand_tabs("\tx"), "    x");
        assert_eq!(expand_tabs("ab\tc"), "ab  c");
        assert_eq!(expand_tabs("abcd\te\n\tf"), "abcd    e\n    f");
        let html = render("```\n\tx\n```\n", &RenderOptions::default()).html;
        assert!(html.contains("    x") && !html.contains('\t'), "{html}");
    }

    #[test]
    fn code_block_matches_prism_shape() {
        let out = render("```js\nlet a = 1 < 2;\n```\n", &RenderOptions::default());
        assert_eq!(
            out.html,
            "<div><pre><code class=\"language-javascript\">let a = 1 &lt; 2;</code></pre></div>\n"
        );
        assert_eq!(out.languages, ["javascript"]);
    }

    #[test]
    fn code_block_without_language() {
        assert_eq!(
            html("```\nx\n```\n"),
            "<div><pre><code class=\"language-none\">x</code></pre></div>\n"
        );
    }

    #[test]
    fn code_block_line_numbers_and_info() {
        let o = RenderOptions { line_numbers: true, code_block_info: true, ..Default::default() };
        assert_eq!(
            render("```py:main.py\nx\n```\n", &o).html,
            "<div><pre class=\"line-numbers\" data-information=\"main.py\">\
             <code class=\"language-python\">x</code></pre></div>\n"
        );
    }

    #[test]
    fn language_dependencies_come_first() {
        let mut map = LanguageMap::default();
        map.requires.insert("cpp".into(), vec!["c".into()]);
        let out = render_markdown("```cpp\n1\n```\n\n```js\n2\n```\n", &RenderOptions::default(), &map);
        // Dependencies load before their dependents: c, then cpp.
        assert_eq!(out.languages, ["js", "c", "cpp"]);
    }

    #[test]
    fn task_lists() {
        let out = html("- [ ] a\n- [x] b\n");
        assert!(out.contains("<li class=\"task-list-item\"><input type=\"checkbox\"> a</li>"), "{out}");
        assert!(out.contains("<input type=\"checkbox\" checked> b"), "{out}");
    }

    #[test]
    fn extensions_toggle() {
        let on = RenderOptions { highlight: true, superscript: true, ..Default::default() };
        // Known delta vs hoedown: comrak needs a closing caret (`x^2^`).
        let out = render("==hi== x^2^", &on).html;
        assert!(out.contains("<mark>hi</mark>") && out.contains("<sup>2</sup>"), "{out}");
        let off = html("==hi== x^2^");
        assert!(!off.contains("<mark>") && !off.contains("<sup>"), "{off}");
    }

    #[test]
    fn math_uses_mathjax_delimiters() {
        let o = RenderOptions { math: true, ..Default::default() };
        let out = render("inline $a_1$ and $$b^2$$\n", &o).html;
        assert!(out.contains("\\(a_1\\)"), "{out}");
        assert!(out.contains("\\[b^2\\]") || out.contains("\\(b^2\\)"), "{out}");
    }

    #[test]
    fn toc_expands() {
        let o = RenderOptions { toc: true, ..Default::default() };
        let out = render("[TOC]\n\n# A\n\n## B\n\n# C\n", &o).html;
        assert!(out.starts_with("<ul class=\"toc\">\n<li>\n<a href=\"#toc_0\">A</a>\n<ul>\n<li>\n<a href=\"#toc_1\">B</a>\n"), "{out}");
        assert!(out.contains("<a href=\"#toc_2\">C</a>"), "{out}");
        assert!(out.contains("<h1 id=\"toc_0\">A</h1>"), "{out}");
        assert!(!out.contains("[TOC]"));
    }

    #[test]
    fn front_matter_becomes_table() {
        let o = RenderOptions { detect_front_matter: true, ..Default::default() };
        let out = render("---\ntitle: Hi\n---\n# Body\n", &o).html;
        assert!(out.starts_with("<table><thead><tr><th>title</th></tr></thead><tbody><tr><td>Hi</td>"), "{out}");
        assert!(out.contains("<h1"), "{out}");
        // Disabled: the front matter stays visible as Markdown.
        assert!(!html("---\ntitle: Hi\n---\n").starts_with("<table>"));
    }

    #[test]
    fn raw_html_passes_through() {
        assert_eq!(html("<div class=\"x\">hi</div>\n"), "<div class=\"x\">hi</div>\n");
    }

    #[test]
    fn prism_components_supply_dependencies() {
        let code = r#"var components = { "languages": { "cpp": { "require": "c" },
            "php": { "require": ["markup", "clike"] }, "c": {} } };"#;
        let comps = crate::util::get_object_from_javascript(code, "components").unwrap();
        let map = LanguageMap::default().with_prism_components(&comps);
        let out = render_markdown("```php\n1\n```\n", &RenderOptions::default(), &map);
        assert_eq!(out.languages, ["clike", "markup", "php"]);
        assert_eq!(map.requires["cpp"], ["c"]);
    }

    /// Regression snapshot of the full demo document. Regenerate after an
    /// intentional output change with `UPDATE_SNAPSHOTS=1 cargo test`.
    #[test]
    fn demo_document_snapshot() {
        let md = include_str!("../../../assets/demo.md");
        let o = RenderOptions { math: true, highlight: true, superscript: true, toc: true, ..Default::default() };
        let out = render(md, &o).html;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/demo.html");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &out).unwrap();
        }
        let expected = std::fs::read_to_string(&path)
            .expect("missing snapshot; run with UPDATE_SNAPSHOTS=1");
        assert_eq!(out, expected, "demo.md output changed");
        assert!(out.contains("<h1"));
    }
}
