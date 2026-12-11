//! Scroll-sync anchors: the editor lines that correspond to the preview's
//! `h1..h6, img:only-child` elements (port of `updateHeaderLocations` in
//! MPDocument.m).

use regex::Regex;
use std::sync::LazyLock;

static DASHES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-+$").unwrap());
static HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#+\s").unwrap());
static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^!\[[^\]]*\]\([^)]*\)$").unwrap());

/// A line that maps to a preview element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    /// Char index of the line start.
    pub start: usize,
    /// Line length in chars.
    pub len: usize,
}

/// Finds ATX headers, setext underlines (`---` after a non-empty line) and
/// lines holding only an image.
pub fn anchors(text: &str) -> Vec<Anchor> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut prev_had_content = false;
    for line in text.split('\n') {
        let len = line.chars().count();
        let dashes = DASHES.is_match(line);
        if (prev_had_content && dashes) || IMAGE.is_match(line) || HEADER.is_match(line) {
            out.push(Anchor { start, len });
        }
        prev_had_content = len > 0 && !dashes;
        start += len + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_headers_setext_and_images() {
        let t = "# One\ntext\n---\n\n---\n![a](b.png)\nx ![a](b.png)\n## Two";
        let a = anchors(t);
        let starts: Vec<_> = a.iter().map(|a| a.start).collect();
        // "# One"=0, "---" after text=11, image line, "## Two"
        assert_eq!(starts[0], 0);
        assert_eq!(starts[1], 11);
        assert_eq!(a.len(), 4, "{a:?}");
        assert_eq!(a[2].len, "![a](b.png)".len());
        assert_eq!(a[3].len, "## Two".len());
    }

    #[test]
    fn hash_without_space_is_not_header() {
        assert!(anchors("#nope\n#").is_empty());
    }

    #[test]
    fn counts_chars_not_bytes() {
        let a = anchors("é\n# é");
        assert_eq!(a, vec![Anchor { start: 2, len: 3 }]);
    }
}
