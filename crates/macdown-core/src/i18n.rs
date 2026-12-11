//! Translations. Strings are keyed by their English text (gettext style):
//! a missing translation just shows the English, so the UI never breaks.
//!
//! The catalogs in `resources/locales/*.json` are generated from MacDown's
//! original `.lproj` files by `tools/gen_locales.py`.

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    strings: HashMap<String, String>,
    /// `words`, `characters`, `characters_no_spaces` → [singular, plural]
    /// (every shipped language uses MacDown's "one vs. other" rule).
    #[serde(default)]
    plurals: HashMap<String, Vec<String>>,
}

/// Which quantity a count describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Words,
    Characters,
    CharactersNoSpaces,
}

impl Counted {
    fn key(self) -> &'static str {
        match self {
            Self::Words => "words",
            Self::Characters => "characters",
            Self::CharactersNoSpaces => "characters_no_spaces",
        }
    }
    fn english(self, one: bool) -> &'static str {
        match (self, one) {
            (Self::Words, true) => "word",
            (Self::Words, false) => "words",
            (Self::Characters, true) => "character",
            (Self::Characters, false) => "characters",
            (Self::CharactersNoSpaces, true) => "character (no spaces)",
            (Self::CharactersNoSpaces, false) => "characters (no spaces)",
        }
    }
}

impl Catalog {
    pub fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    /// The translation of `english`, or `english` itself.
    pub fn tr<'a>(&'a self, english: &'a str) -> &'a str {
        self.strings.get(english).map_or(english, String::as_str)
    }

    /// "1 word" / "5 words", translated.
    pub fn count(&self, what: Counted, n: usize) -> String {
        let one = n == 1;
        match self.plurals.get(what.key()).and_then(|f| f.get(if one { 0 } else { 1 })) {
            Some(tpl) => tpl.replace("%@", &n.to_string()),
            None => format!("{n} {}", what.english(one)),
        }
    }
}

/// Picks the best of `available` for the user's `requested` locales
/// (e.g. from `LANG` or the OS settings). Accepts `fr_FR.UTF-8`, `pt-BR`,
/// `zh-TW` and so on.
pub fn pick_language(requested: &[String], available: &[String]) -> Option<String> {
    let has = |t: &str| available.iter().any(|a| a == t).then(|| t.to_owned());
    for raw in requested {
        let tag = raw.split(['.', '@']).next().unwrap_or("").replace('_', "-");
        let mut parts = tag.split('-');
        let lang = parts.next().unwrap_or("").to_ascii_lowercase();
        let rest: Vec<&str> = parts.collect();
        let region = rest.iter().find(|p| p.len() == 2).map(|p| p.to_ascii_uppercase());
        let script = rest.iter().find(|p| p.len() == 4).map(|p| p.to_ascii_lowercase());
        if lang.is_empty() || lang == "c" || lang == "posix" {
            continue;
        }
        let found = match lang.as_str() {
            "zh" => {
                let hant = script.as_deref() == Some("hant") || matches!(region.as_deref(), Some("TW" | "HK" | "MO"));
                has(if hant { "zh-Hant" } else { "zh-Hans" })
            }
            "no" | "nb" | "nn" => has("nb"),
            _ => region.as_ref().and_then(|r| has(&format!("{lang}-{r}"))).or_else(|| has(&lang)),
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn av() -> Vec<String> {
        ["fr", "de", "pt-BR", "zh-Hans", "zh-Hant", "nb", "ja"].iter().map(|s| s.to_string()).collect()
    }
    fn pick(s: &str) -> Option<String> {
        pick_language(&[s.to_string()], &av())
    }

    #[test]
    fn language_matching() {
        assert_eq!(pick("fr_FR.UTF-8").as_deref(), Some("fr"));
        assert_eq!(pick("pt_BR").as_deref(), Some("pt-BR"));
        assert_eq!(pick("zh-TW").as_deref(), Some("zh-Hant"));
        assert_eq!(pick("zh_CN.UTF-8").as_deref(), Some("zh-Hans"));
        assert_eq!(pick("zh-Hant-HK").as_deref(), Some("zh-Hant"));
        assert_eq!(pick("nn_NO").as_deref(), Some("nb"));
        assert_eq!(pick("de-AT").as_deref(), Some("de"));
        assert_eq!(pick("C"), None);
        assert_eq!(pick("en_US.UTF-8"), None);
        // First usable preference wins.
        let r = ["en-US".to_string(), "ja-JP".to_string()];
        assert_eq!(pick_language(&r, &av()).as_deref(), Some("ja"));
    }

    #[test]
    fn translation_falls_back_to_english() {
        let c = Catalog::from_json(r#"{"strings":{"Save As…":"Enregistrer sous…"}}"#).unwrap();
        assert_eq!(c.tr("Save As…"), "Enregistrer sous…");
        assert_eq!(c.tr("Unknown"), "Unknown");
        assert_eq!(Catalog::default().tr("x"), "x");
    }

    #[test]
    fn plurals_use_catalog_or_english() {
        let c = Catalog::from_json(r#"{"plurals":{"words":["%@ mot","%@ mots"]}}"#).unwrap();
        assert_eq!(c.count(Counted::Words, 1), "1 mot");
        assert_eq!(c.count(Counted::Words, 5), "5 mots");
        assert_eq!(c.count(Counted::Characters, 1), "1 character");
        assert_eq!(c.count(Counted::CharactersNoSpaces, 0), "0 characters (no spaces)");
    }
}
