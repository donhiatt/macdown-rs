//! "Open this file" requests, from the command line or an
//! `x-macdown://open?url=file:///path&line=12&column=3` URL (see
//! `handleUrlEvent:` in MPMainController.m).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use url::Url;

pub const URL_SCHEME: &str = "x-macdown";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequest {
    pub path: PathBuf,
    /// 1-based, when given.
    pub line: Option<usize>,
    /// 1-based, when given.
    pub column: Option<usize>,
}

impl OpenRequest {
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), line: None, column: None }
    }

    /// Parses a command-line argument: an `x-macdown://` URL, or a path.
    /// Relative paths are resolved against `cwd`.
    pub fn from_arg(arg: &str, cwd: &Path) -> Option<Self> {
        if arg.len() > URL_SCHEME.len()
            && arg[..URL_SCHEME.len()].eq_ignore_ascii_case(URL_SCHEME)
            && arg[URL_SCHEME.len()..].starts_with(':')
        {
            return Self::from_url(arg);
        }
        if arg.is_empty() {
            return None;
        }
        let p = Path::new(arg);
        Some(Self::file(if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) }))
    }

    /// Parses an `x-macdown://open?url=file:///…` URL. Only `file:` targets
    /// are accepted, so a link can't make the app fetch anything remote.
    pub fn from_url(s: &str) -> Option<Self> {
        let u = Url::parse(s).ok()?;
        if !u.scheme().eq_ignore_ascii_case(URL_SCHEME) || u.host_str() != Some("open") {
            return None;
        }
        let (mut target, mut line, mut column) = (None, None, None);
        for (k, v) in u.query_pairs() {
            match k.as_ref() {
                "url" => target = Some(v.into_owned()),
                "line" => line = v.parse().ok().filter(|n| *n > 0),
                "column" => column = v.parse().ok().filter(|n| *n > 0),
                _ => {}
            }
        }
        let file = Url::parse(&target?).ok()?;
        if file.scheme() != "file" {
            return None;
        }
        Some(Self { path: file.to_file_path().ok()?, line, column })
    }
}

/// Char index of 1-based `line`/`column` in `text`, clamped to the document
/// and to the line's length (so a stale position never panics).
pub fn char_index_of(text: &str, line: usize, column: Option<usize>) -> usize {
    let mut start = 0usize;
    for (i, l) in text.split('\n').enumerate() {
        let len = l.chars().count();
        if i + 1 == line.max(1) {
            return start + column.unwrap_or(1).saturating_sub(1).min(len);
        }
        start += len + 1;
    }
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_map_to_char_indexes() {
        let t = "ab\ncdé\n\nlast";
        assert_eq!(char_index_of(t, 1, None), 0);
        assert_eq!(char_index_of(t, 2, Some(3)), 5);
        assert_eq!(char_index_of(t, 2, Some(99)), 6, "clamped to line end");
        assert_eq!(char_index_of(t, 99, None), t.chars().count(), "past the end");
        assert_eq!(char_index_of(t, 0, None), 0);
    }

    #[test]
    fn parses_url_with_position() {
        let r = OpenRequest::from_url("x-macdown://open?url=file:///tmp/a%20b.md&line=12&column=3").unwrap();
        assert_eq!(r, OpenRequest { path: "/tmp/a b.md".into(), line: Some(12), column: Some(3) });
    }

    #[test]
    fn position_is_optional_and_validated() {
        let r = OpenRequest::from_url("x-macdown://open?url=file:///tmp/a.md&line=0&column=x").unwrap();
        assert_eq!((r.line, r.column), (None, None));
    }

    #[test]
    fn rejects_non_file_and_wrong_host() {
        assert!(OpenRequest::from_url("x-macdown://open?url=https://example.com/a.md").is_none());
        assert!(OpenRequest::from_url("x-macdown://save?url=file:///tmp/a.md").is_none());
        assert!(OpenRequest::from_url("x-macdown://open").is_none());
    }

    #[test]
    fn paths_resolve_against_cwd() {
        let cwd = Path::new("/work");
        assert_eq!(OpenRequest::from_arg("n.md", cwd).unwrap().path, Path::new("/work/n.md"));
        assert_eq!(OpenRequest::from_arg("/abs/n.md", cwd).unwrap().path, Path::new("/abs/n.md"));
        assert!(OpenRequest::from_arg("", cwd).is_none());
        let u = OpenRequest::from_arg("X-MacDown://open?url=file:///t.md", cwd).unwrap();
        assert_eq!(u.path, Path::new("/t.md"));
    }
}
