//! Text lookup helpers (port of `NSString+Lookup`).
//!
//! All locations are **character** (Unicode scalar) indices, which is what
//! egui text widgets use for cursors. Only `\n` terminates a line.

use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

/// `NSCharacterSet.whitespaceCharacterSet`: spaces and tabs, but not newlines.
pub fn is_whitespace(c: char) -> bool {
    c == '\t' || (c.is_whitespace() && !is_newline(c))
}

pub fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// Index of the `\n` ending the previous line, or -1 if `location` is on the
/// first line. `location` is clamped to the text length.
pub fn location_of_first_newline_before(s: &str, location: usize) -> isize {
    let chars: Vec<char> = s.chars().collect();
    line_start(&chars, location.min(chars.len())) as isize - 1
}

/// Index of the end of the line (excluding its `\n`) containing
/// `location + 1`, clamped to the text length.
pub fn location_of_first_newline_after(s: &str, location: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let loc = (location + 1).min(chars.len());
    chars[loc..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(chars.len(), |p| loc + p)
}

/// First non-whitespace character on the line of `location`, but never past
/// `location` itself.
pub fn location_of_first_non_whitespace_in_line_before(s: &str, location: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let loc = location.min(chars.len());
    let mut p = line_start(&chars, loc);
    while p < loc && is_whitespace(chars[p]) {
        p += 1;
    }
    p
}

fn line_start(chars: &[char], loc: usize) -> usize {
    chars[..loc]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1)
}

/// Highest-ranked ATX heading (`#` beats `##` ...), used as the document title.
pub fn title_string(s: &str) -> Option<String> {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    let res = RES.get_or_init(|| {
        (1..=6)
            .map(|n| Regex::new(&format!(r"(?m)^#{{{n}}}\s+(\S.*)$")).unwrap())
            .collect()
    });
    res.iter()
        .find_map(|re| re.captures(s).map(|c| c[1].to_string()))
}

/// Whether the path's last extension equals `extension` (no leading dot).
pub fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e == extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_newline() {
        let s = "123\n45";
        for i in 0..4 {
            assert_eq!(location_of_first_newline_before(s, i), -1, "index {i}");
        }
        for i in 4..s.len() {
            assert_eq!(location_of_first_newline_before(s, i), 3, "index {i}");
        }
        assert_eq!(location_of_first_newline_before(s, 10000), 3);

        let s = "\n1234";
        assert_eq!(location_of_first_newline_before(s, 0), -1);
        for i in 1..s.len() {
            assert_eq!(location_of_first_newline_before(s, i), 0);
        }

        let s = "1234\n";
        assert_eq!(location_of_first_newline_before(s, s.len()), 4);

        for i in 0..6 {
            assert_eq!(location_of_first_newline_before("1234", i), -1);
        }
    }

    #[test]
    fn next_newline() {
        let s = "123\n45";
        for i in 0..3 {
            assert_eq!(location_of_first_newline_after(s, i), 3, "index {i}");
        }
        for i in 3..6 {
            assert_eq!(location_of_first_newline_after(s, i), 6, "index {i}");
        }
        assert_eq!(location_of_first_newline_after(s, 10000), s.len());

        let s = "1234\n";
        for i in 0..4 {
            assert_eq!(location_of_first_newline_after(s, i), 4, "index {i}");
        }
        assert_eq!(location_of_first_newline_after(s, 4), 5);
    }

    #[test]
    fn first_non_whitespace() {
        let f = location_of_first_non_whitespace_in_line_before;
        for i in 0..5 {
            assert_eq!(f("12345", i), 0);
        }

        let s = "  12345";
        assert_eq!(f(s, 0), 0);
        assert_eq!(f(s, 1), 1);
        for i in 2..s.len() {
            assert_eq!(f(s, i), 2);
        }

        let s = "\n12345";
        assert_eq!(f(s, 0), 0);
        for i in 1..s.len() {
            assert_eq!(f(s, i), 1);
        }

        let s = "\n  12345";
        assert_eq!(f(s, 0), 0);
        assert_eq!(f(s, 1), 1);
        assert_eq!(f(s, 2), 2);
        for i in 3..s.len() {
            assert_eq!(f(s, i), 3);
        }

        let s = "\n\n 12";
        assert_eq!(f(s, 1), 1);
        assert_eq!(f(s, 4), 3);
        assert_eq!(f(s, 9), 3, "should clamp to the last line");
        assert_eq!(f("\n\n1\n", 9), 4, "should clamp to the last line");
    }

    #[test]
    fn handles_multibyte_characters() {
        // "é" is 2 bytes but 1 char; indices must be char-based.
        assert_eq!(location_of_first_newline_before("éé\nab", 4), 2);
        assert_eq!(location_of_first_newline_after("éé\nab", 0), 2);
    }

    #[test]
    fn titles() {
        assert_eq!(title_string("# 123").as_deref(), Some("123"));
        assert_eq!(title_string("#123"), None);
        assert_eq!(title_string("\n# 123\n").as_deref(), Some("123"));
        assert_eq!(title_string("## 123\n# 456\n789").as_deref(), Some("456"));
        assert_eq!(title_string("456\n## 123\n\n789\n").as_deref(), Some("123"));
        assert_eq!(title_string("123\n456\n"), None);
        assert_eq!(title_string("####### 123\n"), None);
    }

    #[test]
    fn extensions() {
        assert!(has_extension("foo.css", "css"));
        assert!(has_extension("foo.min.css", "css"));
        assert!(!has_extension("foo.csss", "css"));
    }
}
