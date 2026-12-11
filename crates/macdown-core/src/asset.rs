//! CSS/JS assets that are either linked or embedded in the generated HTML
//! (port of `MPAsset`, `MPStyleSheet`, `MPScript`, `MPEmbeddedScript`).

use handlebars::html_escape;
use std::path::PathBuf;
use url::Url;

pub const TYPE_PLAIN: &str = "text/plain";
pub const TYPE_CSS: &str = "text/css";
pub const TYPE_JAVASCRIPT: &str = "text/javascript";
pub const TYPE_MATHJAX_CONFIG: &str = "text/x-mathjax-config";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetOption {
    /// Produce nothing.
    None,
    /// Inline the file content (remote URLs fall back to a link).
    Embedded,
    /// Reference by URL.
    FullLink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetSource {
    File(PathBuf),
    Remote(String),
    /// Literal content, always embedded (it has no URL to link to).
    Inline(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Plain,
    StyleSheet,
    Script,
    /// A script that is always embedded, even when a link is requested.
    EmbeddedScript,
}

#[derive(Debug, Clone)]
pub struct Asset {
    kind: AssetKind,
    source: Option<AssetSource>,
    type_name: Option<String>,
}

impl Asset {
    pub fn new(kind: AssetKind, source: Option<AssetSource>, type_name: Option<&str>) -> Self {
        Self { kind, source, type_name: type_name.map(str::to_owned) }
    }

    pub fn css(path: impl Into<PathBuf>) -> Self {
        Self::new(AssetKind::StyleSheet, Some(AssetSource::File(path.into())), Some(TYPE_CSS))
    }

    pub fn script(path: impl Into<PathBuf>) -> Self {
        Self::new(AssetKind::Script, Some(AssetSource::File(path.into())), Some(TYPE_JAVASCRIPT))
    }

    pub fn remote_script(url: impl Into<String>) -> Self {
        Self::new(AssetKind::Script, Some(AssetSource::Remote(url.into())), Some(TYPE_JAVASCRIPT))
    }

    /// A script whose source text is given directly (e.g. a MathJax config).
    pub fn inline_script(content: impl Into<String>, type_name: &str) -> Self {
        Self::new(AssetKind::Script, Some(AssetSource::Inline(content.into())), Some(type_name))
    }

    pub fn embedded_script(path: impl Into<PathBuf>, type_name: &str) -> Self {
        Self::new(
            AssetKind::EmbeddedScript,
            Some(AssetSource::File(path.into())),
            Some(type_name),
        )
    }

    pub fn type_name(&self) -> &str {
        if let Some(t) = &self.type_name {
            return t;
        }
        match self.kind {
            AssetKind::Plain => TYPE_PLAIN,
            AssetKind::StyleSheet => TYPE_CSS,
            AssetKind::Script | AssetKind::EmbeddedScript => TYPE_JAVASCRIPT,
        }
    }

    /// URL string for linking. File paths become `file://` URLs.
    pub fn url_string(&self) -> Option<String> {
        match self.source.as_ref()? {
            AssetSource::File(p) => Url::from_file_path(p).ok().map(String::from),
            AssetSource::Remote(u) => Some(u.clone()),
            AssetSource::Inline(_) => None,
        }
    }

    /// Renders the HTML tag for this asset, or `None` if nothing should be
    /// emitted (`AssetOption::None`, no source, or an unreadable plain asset).
    pub fn html(&self, option: AssetOption) -> Option<String> {
        let mut option = option;
        if self.kind == AssetKind::EmbeddedScript && option == AssetOption::FullLink {
            option = AssetOption::Embedded;
        }
        let source = self.source.as_ref()?;
        if matches!(source, AssetSource::Inline(_)) && option == AssetOption::FullLink {
            option = AssetOption::Embedded;
        }
        let type_name = html_escape(self.type_name());

        let link = || -> Option<String> {
            let url = html_escape(&self.url_string()?);
            match self.kind {
                AssetKind::Plain => None,
                AssetKind::StyleSheet => Some(format!(
                    "<link rel=\"stylesheet\" type=\"{type_name}\" href=\"{url}\">"
                )),
                AssetKind::Script | AssetKind::EmbeddedScript => Some(format!(
                    "<script type=\"{type_name}\" src=\"{url}\"></script>"
                )),
            }
        };

        match option {
            AssetOption::None => None,
            AssetOption::FullLink => link(),
            AssetOption::Embedded => match source {
                AssetSource::File(_) | AssetSource::Inline(_) => {
                    let mut content = match source {
                        // Like MPReadFileOfPath: unreadable files embed as empty.
                        AssetSource::File(path) => std::fs::read_to_string(path).unwrap_or_default(),
                        AssetSource::Inline(s) => s.clone(),
                        AssetSource::Remote(_) => unreachable!(),
                    };
                    if content.ends_with('\n') {
                        content.pop();
                    }
                    match self.kind {
                        AssetKind::Plain => None,
                        AssetKind::StyleSheet => {
                            Some(format!("<style type=\"{type_name}\">\n{content}\n</style>"))
                        }
                        AssetKind::Script | AssetKind::EmbeddedScript => {
                            Some(format!("<script type=\"{type_name}\">\n{content}\n</script>"))
                        }
                    }
                }
                AssetSource::Remote(_) => link(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    fn file_url(p: &Path) -> String {
        Url::from_file_path(p).unwrap().to_string()
    }

    #[test]
    fn default_asset_type() {
        assert_eq!(Asset::new(AssetKind::Plain, None, None).type_name(), "text/plain");
        assert_eq!(Asset::new(AssetKind::StyleSheet, None, None).type_name(), "text/css");
        assert_eq!(Asset::new(AssetKind::Script, None, None).type_name(), "text/javascript");
    }

    #[test]
    fn asset_none() {
        let s = Asset::new(AssetKind::Script, None, None);
        assert_eq!(s.html(AssetOption::None), None);
    }

    #[test]
    fn embedded_plain_text_script() {
        let s = Asset::new(
            AssetKind::Script,
            Some(AssetSource::File(fixture("test.txt"))),
            Some("text/plain"),
        );
        assert_eq!(
            s.html(AssetOption::Embedded).unwrap(),
            "<script type=\"text/plain\">\nFoobar\n</script>"
        );
    }

    #[test]
    fn full_link() {
        let p = fixture("test.txt");
        let s = Asset::new(AssetKind::Script, Some(AssetSource::File(p.clone())), Some("text/plain"));
        assert_eq!(
            s.html(AssetOption::FullLink).unwrap(),
            format!("<script type=\"text/plain\" src=\"{}\"></script>", file_url(&p))
        );
    }

    #[test]
    fn css() {
        let p = fixture("test.css");
        let ss = Asset::css(&p);
        assert_eq!(ss.html(AssetOption::None), None);
        assert_eq!(
            ss.html(AssetOption::Embedded).unwrap(),
            "<style type=\"text/css\">\nbody { font-size: 15px; }\n</style>"
        );
        assert_eq!(
            ss.html(AssetOption::FullLink).unwrap(),
            format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{}\">", file_url(&p))
        );
    }

    #[test]
    fn javascript() {
        let p = fixture("test.js");
        let s = Asset::script(&p);
        assert_eq!(s.html(AssetOption::None), None);
        assert_eq!(
            s.html(AssetOption::Embedded).unwrap(),
            "<script type=\"text/javascript\">\nconsole.log('test');\n</script>"
        );
        assert_eq!(
            s.html(AssetOption::FullLink).unwrap(),
            format!("<script type=\"text/javascript\" src=\"{}\"></script>", file_url(&p))
        );
    }

    #[test]
    fn embedded_script_is_never_linked() {
        let s = Asset::embedded_script(fixture("test.js"), TYPE_MATHJAX_CONFIG);
        let tag = "<script type=\"text/x-mathjax-config\">\nconsole.log('test');\n</script>";
        assert_eq!(s.html(AssetOption::None), None);
        assert_eq!(s.html(AssetOption::Embedded).unwrap(), tag);
        assert_eq!(s.html(AssetOption::FullLink).unwrap(), tag);
    }

    #[test]
    fn inline_scripts_are_always_embedded() {
        let s = Asset::inline_script("MathJax.Hub.Config({});\n", TYPE_MATHJAX_CONFIG);
        let tag = "<script type=\"text/x-mathjax-config\">\nMathJax.Hub.Config({});\n</script>";
        assert_eq!(s.html(AssetOption::Embedded).unwrap(), tag);
        assert_eq!(s.html(AssetOption::FullLink).unwrap(), tag);
        assert_eq!(s.html(AssetOption::None), None);
    }

    #[test]
    fn remote_assets_embed_as_links() {
        let s = Asset::remote_script("https://example.com/a.js?x=1&y=2");
        assert_eq!(
            s.html(AssetOption::Embedded).unwrap(),
            "<script type=\"text/javascript\" src=\"https://example.com/a.js?x&#x3D;1&amp;y&#x3D;2\"></script>"
        );
    }
}
