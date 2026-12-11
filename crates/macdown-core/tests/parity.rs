//! Compares our HTML with the original MacDown 0.7.3 (hoedown) output for
//! the bundled sample documents. References were exported from the real app
//! with first-launch preferences (see docs/parity.md).

use macdown_core::{
    prefs::Preferences,
    render::{LanguageMap, render_markdown},
};
use std::collections::HashMap;

fn ours(md: &str) -> String {
    render_markdown(md, &Preferences::default().render_options(), &LanguageMap::default()).html
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(|l| l.trim_end().to_owned()).filter(|l| !l.is_empty()).collect()
}

/// Reference lines that don't appear (as a multiset) in our output.
fn missing(reference: &str, ours: &str) -> Vec<String> {
    let mut have: HashMap<String, usize> = HashMap::new();
    for l in lines(ours) {
        *have.entry(l).or_default() += 1;
    }
    lines(reference)
        .into_iter()
        .filter(|l| match have.get_mut(l) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

#[test]
fn demo_matches_macdown_exactly() {
    let md = include_str!("../../../assets/demo.md");
    let reference = include_str!("golden/demo.ref.html");
    let diff = missing(reference, &ours(md));
    assert!(diff.is_empty(), "differs from MacDown:\n{}", diff.join("\n"));
}

/// help.md exercises syntax where hoedown and CommonMark differ (footnote
/// markup, list continuation across marker changes, entity escaping, ...).
/// This only guards against the gap getting wider; see docs/parity.md.
#[test]
fn help_stays_close_to_macdown() {
    let md = include_str!("../../../resources/help.md");
    let reference = include_str!("golden/help.ref.html");
    let diff = missing(reference, &ours(md));
    assert!(diff.len() <= 60, "{} reference lines differ (was ~55):\n{}", diff.len(), diff.join("\n"));
}
