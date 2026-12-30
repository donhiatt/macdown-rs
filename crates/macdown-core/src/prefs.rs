//! User preferences (port of `MPPreferences`), persisted as JSON.
//!
//! Defaults follow MacDown's real first-launch behavior: most extension
//! flags start **off**; only tables, fenced code, footnotes and intra-word
//! emphasis are on.

use crate::render::RenderOptions;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FontInfo {
    pub name: String,
    pub size: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UnorderedListMarker {
    #[default]
    Asterisk,
    PlusSign,
    MinusSign,
}

impl UnorderedListMarker {
    pub fn marker(self) -> &'static str {
        match self {
            Self::Asterisk => "* ",
            Self::PlusSign => "+ ",
            Self::MinusSign => "- ",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodeBlockAccessory {
    #[default]
    None,
    LanguageName,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    // Markdown extensions.
    pub extension_intra_emphasis: bool,
    pub extension_tables: bool,
    pub extension_fenced_code: bool,
    pub extension_autolink: bool,
    pub extension_strikethrough: bool,
    pub extension_underline: bool,
    pub extension_superscript: bool,
    pub extension_highlight: bool,
    pub extension_footnotes: bool,
    pub extension_quote: bool,
    pub extension_smarty_pants: bool,
    pub markdown_manual_render: bool,

    // Editor.
    pub editor_base_font: FontInfo,
    pub editor_auto_increment_numbered_lists: bool,
    pub editor_convert_tabs: bool,
    pub editor_insert_prefix_in_block: bool,
    pub editor_complete_matching_characters: bool,
    pub editor_sync_scrolling: bool,
    pub editor_smart_home: bool,
    pub editor_style_name: String,
    pub editor_horizontal_inset: f64,
    pub editor_vertical_inset: f64,
    pub editor_line_spacing: f64,
    pub editor_width_limited: bool,
    pub editor_maximum_width: f64,
    pub editor_on_right: bool,
    pub editor_show_word_count: bool,
    pub editor_word_count_type: u8,
    pub editor_scrolls_past_end: bool,
    pub editor_ensures_newline_at_end_of_file: bool,
    pub editor_unordered_list_marker: UnorderedListMarker,

    pub preview_zoom_relative_to_base_font_size: bool,

    // HTML / preview.
    pub html_template_name: String,
    pub html_style_name: String,
    pub html_detect_front_matter: bool,
    pub html_task_list: bool,
    pub html_hard_wrap: bool,
    pub html_math_jax: bool,
    pub html_math_jax_inline_dollar: bool,
    pub html_syntax_highlighting: bool,
    pub html_highlighting_theme_name: String,
    pub html_line_numbers: bool,
    pub html_graphviz: bool,
    pub html_mermaid: bool,
    pub html_code_block_accessory: CodeBlockAccessory,
    pub html_renders_toc: bool,

    // General.
    pub update_includes_pre_releases: bool,
    pub suppresses_untitled_document_on_launch: bool,
    pub create_file_for_link_target: bool,

    /// Most recently opened or saved files, newest first.
    pub recent_files: Vec<PathBuf>,
    /// Open files in their own window instead of a tab (MacDown-rs addition).
    pub open_in_new_window: bool,
    /// View > text size: multiplies editor and preview text (MacDown-rs addition).
    pub view_text_scale: f64,
}

/// How many files "Open Recent" remembers.
pub const MAX_RECENT_FILES: usize = 10;

impl Preferences {
    /// Moves `path` to the front of the recent list, dropping duplicates and
    /// anything past [`MAX_RECENT_FILES`].
    pub fn add_recent(&mut self, path: &Path) {
        self.recent_files.retain(|p| p != path);
        self.recent_files.insert(0, path.to_path_buf());
        self.recent_files.truncate(MAX_RECENT_FILES);
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            extension_intra_emphasis: true,
            extension_tables: true,
            extension_fenced_code: true,
            extension_autolink: false,
            extension_strikethrough: false,
            extension_underline: false,
            extension_superscript: false,
            extension_highlight: false,
            extension_footnotes: true,
            extension_quote: false,
            extension_smarty_pants: false,
            markdown_manual_render: false,

            editor_base_font: FontInfo { name: "Menlo-Regular".into(), size: 14.0 },
            editor_auto_increment_numbered_lists: true,
            editor_convert_tabs: false,
            editor_insert_prefix_in_block: true,
            editor_complete_matching_characters: false,
            editor_sync_scrolling: true,
            editor_smart_home: false,
            editor_style_name: "Tomorrow+".into(),
            editor_horizontal_inset: 15.0,
            editor_vertical_inset: 30.0,
            editor_line_spacing: 3.0,
            editor_width_limited: false,
            editor_maximum_width: 1000.0,
            editor_on_right: false,
            editor_show_word_count: false,
            editor_word_count_type: 0,
            editor_scrolls_past_end: false,
            editor_ensures_newline_at_end_of_file: false,
            editor_unordered_list_marker: UnorderedListMarker::Asterisk,

            preview_zoom_relative_to_base_font_size: false,

            html_template_name: "Default".into(),
            html_style_name: "GitHub2".into(),
            html_detect_front_matter: false,
            html_task_list: false,
            html_hard_wrap: false,
            html_math_jax: false,
            html_math_jax_inline_dollar: false,
            html_syntax_highlighting: false,
            html_highlighting_theme_name: String::new(),
            html_line_numbers: false,
            html_graphviz: false,
            html_mermaid: false,
            html_code_block_accessory: CodeBlockAccessory::None,
            html_renders_toc: false,

            update_includes_pre_releases: false,
            suppresses_untitled_document_on_launch: false,
            create_file_for_link_target: false,
            recent_files: Vec::new(),
            open_in_new_window: false,
            view_text_scale: 1.0,
        }
    }
}

impl Preferences {
    pub fn editor_unordered_list_marker_str(&self) -> &'static str {
        self.editor_unordered_list_marker.marker()
    }

    /// The renderer switches implied by these preferences.
    pub fn render_options(&self) -> RenderOptions {
        RenderOptions {
            autolink: self.extension_autolink,
            footnotes: self.extension_footnotes,
            highlight: self.extension_highlight,
            superscript: self.extension_superscript,
            strikethrough: self.extension_strikethrough,
            tables: self.extension_tables,
            underline: self.extension_underline,
            math: self.html_math_jax,
            smartypants: self.extension_smarty_pants,
            hard_wrap: self.html_hard_wrap,
            task_list: self.html_task_list,
            line_numbers: self.html_line_numbers,
            code_block_info: self.html_code_block_accessory == CodeBlockAccessory::Custom,
            toc: self.html_renders_toc,
            detect_front_matter: self.html_detect_front_matter,
        }
    }

    /// Loads preferences from `path`. A missing file yields defaults; unknown
    /// or missing keys are tolerated so older/newer files keep working.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    /// Saves atomically (write to a temp file, then rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recent_files_are_deduped_newest_first_and_capped() {
        let mut p = Preferences::default();
        for i in 0..12 {
            p.add_recent(Path::new(&format!("/d/{i}.md")));
        }
        assert_eq!(p.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(p.recent_files[0], Path::new("/d/11.md"));
        assert_eq!(p.recent_files[9], Path::new("/d/2.md"));
        // Reopening an older file moves it to the front without duplicating.
        p.add_recent(Path::new("/d/5.md"));
        assert_eq!(p.recent_files[0], Path::new("/d/5.md"));
        assert_eq!(p.recent_files.iter().filter(|f| *f == Path::new("/d/5.md")).count(), 1);
        assert_eq!(p.recent_files.len(), MAX_RECENT_FILES);
    }

    #[test]
    fn old_preference_files_load_without_recent_files() {
        let p: Preferences = serde_json::from_str(r#"{"html_style_name":"X"}"#).unwrap();
        assert!(p.recent_files.is_empty());
    }
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("macdown-core-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("prefs.json")
    }

    #[test]
    fn font_survives_save_and_load() {
        let path = temp_path("font");
        let p = Preferences {
            editor_base_font: FontInfo { name: "SF Mono".into(), size: 13.5 },
            ..Default::default()
        };
        p.save(&path).unwrap();
        assert_eq!(Preferences::load(&path).unwrap().editor_base_font, p.editor_base_font);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(Preferences::load(&temp_path("missing")).unwrap(), Preferences::default());
    }

    #[test]
    fn partial_files_fill_in_defaults() {
        let path = temp_path("partial");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"html_style_name": "Clearness", "future_key": 1}"#).unwrap();
        let p = Preferences::load(&path).unwrap();
        assert_eq!(p.html_style_name, "Clearness");
        assert_eq!(p.editor_style_name, "Tomorrow+");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn matches_macdown_first_launch_defaults() {
        let p = Preferences::default();
        assert!(p.extension_tables && p.extension_fenced_code && p.extension_footnotes);
        assert!(!p.extension_autolink && !p.html_task_list);
        assert_eq!((p.editor_base_font.name.as_str(), p.editor_base_font.size), ("Menlo-Regular", 14.0));
        assert_eq!(p.editor_maximum_width, 1000.0);
        assert_eq!(p.html_template_name, "Default");
    }

    #[test]
    fn list_marker_strings() {
        let mut p = Preferences::default();
        assert_eq!(p.editor_unordered_list_marker_str(), "* ");
        p.editor_unordered_list_marker = UnorderedListMarker::PlusSign;
        assert_eq!(p.editor_unordered_list_marker_str(), "+ ");
        p.editor_unordered_list_marker = UnorderedListMarker::MinusSign;
        assert_eq!(p.editor_unordered_list_marker_str(), "- ");
    }

    #[test]
    fn maps_to_render_options() {
        let p = Preferences {
            html_task_list: true,
            html_code_block_accessory: CodeBlockAccessory::Custom,
            ..Default::default()
        };
        let o = p.render_options();
        assert!(o.task_list && o.code_block_info && o.tables && !o.autolink);
    }
}
