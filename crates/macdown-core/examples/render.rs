//! `cargo run -p macdown-core --example render -- file.md` prints the body
//! HTML MacDown-rs produces, with MacDown's first-launch options. Used to
//! diff against the original app's output (see tools/compare_html.py).

use macdown_core::{prefs::Preferences, render::{LanguageMap, render_markdown}};

fn main() {
    let path = std::env::args().nth(1).expect("usage: render FILE.md");
    let text = std::fs::read_to_string(&path).expect("readable file");
    let out = render_markdown(&text, &Preferences::default().render_options(), &LanguageMap::default());
    print!("{}", out.html);
}
