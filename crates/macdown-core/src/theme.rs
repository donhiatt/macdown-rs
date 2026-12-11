//! Editor themes in Mou's `.style` format (port of `pmh_styleparser.c`).
//!
//! ```text
//! editor
//! foreground: cccccc
//! background: 2d2d2d
//! caret: cc99cc
//!
//! H1
//! foreground: 66cccc
//! font-style: bold
//! font-size: 24px
//! ```
//!
//! A bare line starts a section; `name: value` lines set its attributes.
//! Unknown sections and attributes are ignored so themes written for other
//! versions still load.

use crate::color::Rgba;
use std::collections::HashMap;

/// Markdown constructs a theme can style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    Emph,
    Strong,
    Hrule,
    ListBullet,
    ListEnumerator,
    Link,
    AutoLinkUrl,
    AutoLinkEmail,
    Reference,
    Image,
    Code,
    Verbatim,
    HtmlEntity,
    Comment,
    Blockquote,
}

impl Element {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().as_str() {
            "H1" => Self::H1,
            "H2" => Self::H2,
            "H3" => Self::H3,
            "H4" => Self::H4,
            "H5" => Self::H5,
            "H6" => Self::H6,
            "EMPH" => Self::Emph,
            "STRONG" => Self::Strong,
            "HRULE" => Self::Hrule,
            "LIST_BULLET" => Self::ListBullet,
            "LIST_ENUMERATOR" => Self::ListEnumerator,
            "LINK" => Self::Link,
            "AUTO_LINK_URL" => Self::AutoLinkUrl,
            "AUTO_LINK_EMAIL" => Self::AutoLinkEmail,
            "REFERENCE" => Self::Reference,
            "IMAGE" => Self::Image,
            "CODE" => Self::Code,
            "VERBATIM" => Self::Verbatim,
            "HTML_ENTITY" => Self::HtmlEntity,
            "COMMENT" => Self::Comment,
            "BLOCKQUOTE" => Self::Blockquote,
            _ => return None,
        })
    }

    pub fn heading(level: u8) -> Self {
        match level {
            1 => Self::H1,
            2 => Self::H2,
            3 => Self::H3,
            4 => Self::H4,
            5 => Self::H5,
            _ => Self::H6,
        }
    }
}

/// Visual attributes. `None`/`false` means "inherit".
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub foreground: Option<Rgba>,
    pub background: Option<Rgba>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Absolute size in points.
    pub size_pt: Option<f32>,
}

impl Style {
    /// Layers `other` on top: its colors and size win, flags accumulate
    /// (so bold text inside a heading stays bold *and* heading-sized).
    pub fn merge(&mut self, other: &Style) {
        self.foreground = other.foreground.or(self.foreground);
        self.background = other.background.or(self.background);
        self.size_pt = other.size_pt.or(self.size_pt);
        self.bold |= other.bold;
        self.italic |= other.italic;
        self.underline |= other.underline;
    }
}

/// Whole-editor colors from the `editor` and `editor-selection` sections.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EditorColors {
    pub foreground: Option<Rgba>,
    pub background: Option<Rgba>,
    pub caret: Option<Rgba>,
    pub selection_foreground: Option<Rgba>,
    pub selection_background: Option<Rgba>,
    pub current_line: Option<Rgba>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Theme {
    pub editor: EditorColors,
    styles: HashMap<Element, Style>,
}

impl Theme {
    pub fn style(&self, e: Element) -> Option<&Style> {
        self.styles.get(&e)
    }

    /// Parses theme text. Never fails; returns warnings for lines it skipped.
    pub fn parse(text: &str) -> (Theme, Vec<String>) {
        enum Section {
            None,
            Editor,
            EditorSelection,
            EditorCurrentLine,
            Element(Element),
            Unknown,
        }
        let mut theme = Theme::default();
        let mut warnings = Vec::new();
        let mut section = Section::None;

        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                section = match line.to_ascii_lowercase().as_str() {
                    "editor" => Section::Editor,
                    "editor-selection" => Section::EditorSelection,
                    "editor-current-line" => Section::EditorCurrentLine,
                    _ => match Element::from_name(line) {
                        Some(e) => Section::Element(e),
                        None => Section::Unknown,
                    },
                };
                continue;
            };
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            let line_no = i + 1;
            let mut color = |v: &str| -> Option<Rgba> {
                let c = parse_color(v);
                if c.is_none() {
                    warnings.push(format!("line {line_no}: invalid color '{v}'"));
                }
                c
            };
            match &section {
                Section::None | Section::Unknown => {}
                Section::Editor => match name.as_str() {
                    "foreground" => theme.editor.foreground = color(value),
                    "background" => theme.editor.background = color(value),
                    "caret" => theme.editor.caret = color(value),
                    _ => {}
                },
                Section::EditorSelection => match name.as_str() {
                    "foreground" => theme.editor.selection_foreground = color(value),
                    "background" => theme.editor.selection_background = color(value),
                    _ => {}
                },
                Section::EditorCurrentLine => {
                    if name == "background" {
                        theme.editor.current_line = color(value);
                    }
                }
                Section::Element(e) => {
                    let st = theme.styles.entry(*e).or_default();
                    match name.as_str() {
                        "foreground" => st.foreground = color(value),
                        "background" => st.background = color(value),
                        "font-size" => match parse_size(value) {
                            Some(s) => st.size_pt = Some(s),
                            None => warnings.push(format!("line {line_no}: invalid font-size '{value}'")),
                        },
                        "font-style" => {
                            for part in value.split(',') {
                                match part.trim().to_ascii_lowercase().as_str() {
                                    "bold" => st.bold = true,
                                    "italic" => st.italic = true,
                                    "underlined" | "underline" => st.underline = true,
                                    other => warnings
                                        .push(format!("line {line_no}: invalid font-style '{other}'")),
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        (theme, warnings)
    }
}

fn parse_color(v: &str) -> Option<Rgba> {
    let v = v.trim();
    if !v.starts_with('#') && matches!(v.len(), 3 | 6) && v.chars().all(|c| c.is_ascii_hexdigit()) {
        return Rgba::from_hex(v);
    }
    Rgba::from_html(v)
}

/// Leading integer of values like `24px`, `13pt` or `13`. Relative sizes
/// (`+2`, `-1`) are not used by any bundled theme and are rejected.
fn parse_size(v: &str) -> Option<f32> {
    let v = v.trim();
    if v.starts_with(['+', '-']) {
        return None;
    }
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_theme() {
        let (t, warnings) = Theme::parse(
            "editor\nforeground: cccccc\nbackground: 2d2d2d\ncaret: cc99cc\n\n\
             editor-selection\nforeground: ffffff\nbackground: 515151\n\n\
             H1\nforeground: 66cccc\nfont-style: bold\nfont-size: 24px\n\n\
             EMPH\nfont-style: italic, underlined\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(t.editor.background, Rgba::from_hex("2d2d2d"));
        assert_eq!(t.editor.caret, Rgba::from_hex("cc99cc"));
        assert_eq!(t.editor.selection_background, Rgba::from_hex("515151"));
        let h1 = t.style(Element::H1).unwrap();
        assert_eq!((h1.bold, h1.size_pt), (true, Some(24.0)));
        assert_eq!(h1.foreground, Rgba::from_hex("66cccc"));
        let em = t.style(Element::Emph).unwrap();
        assert!(em.italic && em.underline && !em.bold);
    }

    #[test]
    fn tolerates_crlf_unknown_sections_and_bad_values() {
        let (t, warnings) = Theme::parse(
            "editor\r\nbackground: 000000\r\n\r\nFUTURE_THING\r\nforeground: ff0000\r\n\r\n\
             H2\r\nfont-size: huge\r\nforeground: zzzzzz\r\nfont-style: sparkly\r\n",
        );
        assert_eq!(t.editor.background, Rgba::from_hex("000000"));
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert_eq!(t.style(Element::H2).unwrap().foreground, None);
    }

    #[test]
    fn merge_layers_styles() {
        let mut base = Style { size_pt: Some(24.0), bold: true, ..Default::default() };
        base.merge(&Style { italic: true, foreground: Rgba::from_hex("ff0000"), ..Default::default() });
        assert!(base.bold && base.italic);
        assert_eq!(base.size_pt, Some(24.0));
        assert_eq!(base.foreground, Rgba::from_hex("ff0000"));
    }

    #[test]
    fn every_bundled_theme_parses_cleanly() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/Themes");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let (theme, warnings) = Theme::parse(&std::fs::read_to_string(&path).unwrap());
            assert!(warnings.is_empty(), "{}: {warnings:?}", path.display());
            assert!(theme.editor.background.is_some(), "{}: no editor background", path.display());
            assert!(theme.editor.foreground.is_some(), "{}", path.display());
            for e in [Element::H1, Element::Emph, Element::Strong, Element::Code, Element::Link] {
                assert!(theme.style(e).is_some(), "{}: missing {e:?}", path.display());
            }
            count += 1;
        }
        assert_eq!(count, 15);
    }
}
