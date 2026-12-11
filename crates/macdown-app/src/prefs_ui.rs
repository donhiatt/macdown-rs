//! Preferences window (port of the MacDown preferences panes).
//!
//! Only settings the app actually honours are shown, so every control does
//! something.

use eframe::egui;
use macdown_core::prefs::{Preferences, UnorderedListMarker};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    General,
    Markdown,
    Editor,
    Rendering,
}

impl Tab {
    const ALL: [(Tab, &'static str); 4] =
        [(Tab::General, "General"), (Tab::Markdown, "Markdown"), (Tab::Editor, "Editor"), (Tab::Rendering, "Rendering")];
}

/// What the user changed this frame.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Changes {
    /// Anything that must be written to disk.
    pub saved: bool,
    /// The preview must be re-rendered.
    pub rerender: bool,
    /// The editor theme changed (reload it).
    pub theme: bool,
}

pub struct Lists<'a> {
    pub styles: &'a [String],
    pub themes: &'a [String],
}

fn check(ui: &mut egui::Ui, flag: &mut bool, label: &str, out: &mut bool) {
    *out |= ui.checkbox(flag, label).changed();
}

fn combo(ui: &mut egui::Ui, id: &str, label: &str, current: &mut String, options: &[String]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id).selected_text(current.as_str()).show_ui(ui, |ui| {
            for o in options {
                changed |= ui.selectable_value(current, o.clone(), o).changed();
            }
        });
    });
    changed
}

/// Draws the tab strip and the active pane.
pub fn show(ui: &mut egui::Ui, tab: &mut Tab, p: &mut Preferences, lists: &Lists) -> Changes {
    let mut c = Changes::default();
    ui.horizontal(|ui| {
        for (t, name) in Tab::ALL {
            ui.selectable_value(tab, t, name);
        }
    });
    ui.separator();

    let (mut edit, mut render) = (false, false);
    match *tab {
        Tab::General => {
            check(ui, &mut p.markdown_manual_render, "Render only on request (manual render)", &mut render);
            check(ui, &mut p.editor_sync_scrolling, "Synchronize editor and preview scrolling", &mut edit);
            check(ui, &mut p.editor_show_word_count, "Show word count", &mut edit);
            ui.add_enabled_ui(p.editor_show_word_count, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Count");
                    for (i, name) in ["words", "characters", "characters without spaces"].iter().enumerate() {
                        edit |= ui.radio_value(&mut p.editor_word_count_type, i as u8, *name).changed();
                    }
                });
            });
        }
        Tab::Markdown => {
            ui.label("Extensions");
            for (label, flag) in [
                ("Tables", &mut p.extension_tables),
                ("Fenced code blocks", &mut p.extension_fenced_code),
                ("Autolink", &mut p.extension_autolink),
                ("Strikethrough", &mut p.extension_strikethrough),
                ("Underline", &mut p.extension_underline),
                ("Superscript", &mut p.extension_superscript),
                ("Highlight", &mut p.extension_highlight),
                ("Footnotes", &mut p.extension_footnotes),
                ("SmartyPants", &mut p.extension_smarty_pants),
            ] {
                check(ui, flag, label, &mut render);
            }
        }
        Tab::Editor => {
            ui.horizontal(|ui| {
                ui.label("Font size");
                edit |= ui.add(egui::Slider::new(&mut p.editor_base_font.size, 8.0..=36.0).suffix(" pt")).changed();
            });
            if combo(ui, "theme", "Theme", &mut p.editor_style_name, lists.themes) {
                c.theme = true;
                edit = true;
            }
            ui.separator();
            for (label, flag) in [
                ("Auto-complete matching characters", &mut p.editor_complete_matching_characters),
                ("Convert tabs to spaces", &mut p.editor_convert_tabs),
                ("Continue lists and quotes on Enter", &mut p.editor_insert_prefix_in_block),
                ("Auto-increment numbered lists", &mut p.editor_auto_increment_numbered_lists),
            ] {
                check(ui, flag, label, &mut edit);
            }
            ui.horizontal(|ui| {
                ui.label("Unordered list marker");
                for (label, m) in [
                    ("*", UnorderedListMarker::Asterisk),
                    ("+", UnorderedListMarker::PlusSign),
                    ("-", UnorderedListMarker::MinusSign),
                ] {
                    edit |= ui.radio_value(&mut p.editor_unordered_list_marker, m, label).changed();
                }
            });
        }
        Tab::Rendering => {
            if combo(ui, "style", "Preview style", &mut p.html_style_name, lists.styles) {
                render = true;
            }
            ui.separator();
            for (label, flag) in [
                ("Task lists", &mut p.html_task_list),
                ("Hard line breaks", &mut p.html_hard_wrap),
                ("Math (MathJax)", &mut p.html_math_jax),
                ("Detect front matter", &mut p.html_detect_front_matter),
                ("Table of contents ([TOC])", &mut p.html_renders_toc),
                ("Code block line numbers", &mut p.html_line_numbers),
                ("Syntax highlighting", &mut p.html_syntax_highlighting),
                ("Mermaid diagrams", &mut p.html_mermaid),
                ("Graphviz diagrams", &mut p.html_graphviz),
            ] {
                check(ui, flag, label, &mut render);
            }
        }
    }
    c.rerender = render;
    c.saved = edit || render;
    c
}
