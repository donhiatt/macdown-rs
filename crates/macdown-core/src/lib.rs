//! Platform-independent core of MacDown: Markdown rendering, HTML page
//! assembly, front matter, color parsing and text helpers.
//!
//! This crate has no GUI dependencies so it can be tested everywhere.

pub mod anchors;
pub mod asset;
pub mod color;
pub mod command;
pub mod edit;
mod color_names;
pub mod frontmatter;
pub mod highlight;
pub mod i18n;
pub mod openreq;
pub mod page;
pub mod prefs;
pub mod render;
pub mod text;
pub mod theme;
pub mod util;

pub use asset::{Asset, AssetKind, AssetOption, AssetSource};
pub use color::Rgba;
pub use render::{render_markdown, RenderOptions, RenderOutput};
