//! Named editor commands (the Format menu / toolbar actions of `MPDocument`).

use crate::edit::{self, BlockKind, TextState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Strong,
    Emphasis,
    Underline,
    Strikethrough,
    Highlight,
    InlineCode,
    Comment,
    Link,
    Image,
    OrderedList,
    UnorderedList,
    Blockquote,
    /// 1-6 for headings, 0 to convert back to a paragraph.
    Header(u8),
    Indent,
    Unindent,
    NewParagraph,
}

/// Settings and context a command may need.
#[derive(Debug, Clone, Copy)]
pub struct CommandContext<'a> {
    /// Indent with four spaces instead of a tab.
    pub convert_tabs: bool,
    /// Marker for unordered lists, with trailing space (`"* "`, `"- "`...).
    pub unordered_list_marker: &'a str,
    /// URL to pre-fill into a new link or image.
    pub clipboard_url: Option<&'a str>,
}

/// A URL worth pre-filling into a new link, taken from clipboard text:
/// a single line with a recognised scheme. (MacDown asks the pasteboard for
/// a URL; being strict here avoids pasting prose into `[]()`.)
pub fn url_from_clipboard(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    let u = url::Url::parse(t).ok()?;
    matches!(u.scheme(), "http" | "https" | "ftp" | "mailto" | "file").then(|| t.to_owned())
}

impl Default for CommandContext<'_> {
    fn default() -> Self {
        Self { convert_tabs: false, unordered_list_marker: "* ", clipboard_url: None }
    }
}

impl Command {
    pub fn run(self, st: &TextState, cx: &CommandContext) -> TextState {
        let markup = |p, s| edit::toggle_markup(st, p, s).0;
        match self {
            Self::Strong => markup("**", "**"),
            Self::Emphasis => markup("*", "*"),
            Self::Underline => markup("_", "_"),
            Self::Strikethrough => markup("~~", "~~"),
            Self::Highlight => markup("==", "=="),
            Self::InlineCode => markup("`", "`"),
            Self::Comment => markup("<!--", "-->"),
            Self::Link => edit::toggle_link(st, false, cx.clipboard_url),
            Self::Image => edit::toggle_link(st, true, cx.clipboard_url),
            Self::OrderedList => edit::toggle_block(st, BlockKind::OrderedList, "1. "),
            Self::UnorderedList => {
                edit::toggle_block(st, BlockKind::UnorderedList, cx.unordered_list_marker)
            }
            Self::Blockquote => edit::toggle_block(st, BlockKind::Blockquote, "> "),
            Self::Header(level) => edit::make_header(st, level.min(6) as usize),
            Self::Indent => {
                edit::indent_selected_lines(st, if cx.convert_tabs { "    " } else { "\t" })
            }
            Self::Unindent => edit::unindent_selected_lines(st),
            Self::NewParagraph => edit::insert_new_paragraph(st),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_url_filtering() {
        assert_eq!(url_from_clipboard(" https://a.b/c?d=1 \n").as_deref(), Some("https://a.b/c?d=1"));
        assert_eq!(url_from_clipboard("mailto:a@b.c").as_deref(), Some("mailto:a@b.c"));
        assert_eq!(url_from_clipboard("hello world"), None);
        assert_eq!(url_from_clipboard("hello"), None);
        assert_eq!(url_from_clipboard("https://a.b and more"), None);
        assert_eq!(url_from_clipboard("javascript:alert(1)"), None);
        assert_eq!(url_from_clipboard(""), None);
    }

    #[test]
    fn commands_apply_macdown_markup() {
        let cx = CommandContext::default();
        let sel = TextState::new("word", 0, 4);
        assert_eq!(Command::Strong.run(&sel, &cx).text, "**word**");
        assert_eq!(Command::Emphasis.run(&sel, &cx).text, "*word*");
        assert_eq!(Command::Underline.run(&sel, &cx).text, "_word_");
        assert_eq!(Command::Strikethrough.run(&sel, &cx).text, "~~word~~");
        assert_eq!(Command::Highlight.run(&sel, &cx).text, "==word==");
        assert_eq!(Command::InlineCode.run(&sel, &cx).text, "`word`");
        assert_eq!(Command::Comment.run(&sel, &cx).text, "<!--word-->");
        assert_eq!(Command::Link.run(&sel, &cx).text, "[word]()");
        assert_eq!(Command::Image.run(&sel, &cx).text, "![word]()");
        assert_eq!(Command::Header(2).run(&sel, &cx).text, "## word");
        assert_eq!(Command::Blockquote.run(&sel, &cx).text, "> word");
        assert_eq!(Command::OrderedList.run(&sel, &cx).text, "1. word");
    }

    #[test]
    fn commands_toggle_off_again() {
        let cx = CommandContext::default();
        let on = Command::Strong.run(&TextState::new("word", 0, 4), &cx);
        assert_eq!(Command::Strong.run(&on, &cx).text, "word");
    }

    #[test]
    fn context_controls_markers_and_indentation() {
        let sel = TextState::new("a", 0, 1);
        let dash = CommandContext { unordered_list_marker: "- ", ..Default::default() };
        assert_eq!(Command::UnorderedList.run(&sel, &dash).text, "- a");
        assert_eq!(Command::Indent.run(&sel, &CommandContext::default()).text, "\ta");
        let spaces = CommandContext { convert_tabs: true, ..Default::default() };
        assert_eq!(Command::Indent.run(&sel, &spaces).text, "    a");
        let url = CommandContext { clipboard_url: Some("http://x.y"), ..Default::default() };
        let linked = Command::Link.run(&sel, &url);
        assert_eq!(linked.text, "[a](http://x.y)");
        assert_eq!((linked.start, linked.end), (4, 14), "URL is selected");
    }
}
