//! Preferences window (port of the MacDown preferences panes).
//!
//! Only settings the app actually honours are shown, so every control does
//! something.

use eframe::egui;
use macdown_core::{
    i18n::Catalog,
    prefs::{CodeBlockAccessory, Preferences, UnorderedListMarker},
};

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
    /// Prism highlighting themes, lowercase, without the `prism-` prefix.
    pub highlight_themes: &'a [String],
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
pub fn show(ui: &mut egui::Ui, tab: &mut Tab, p: &mut Preferences, lists: &Lists, t: &Catalog) -> Changes {
    let mut c = Changes::default();
    ui.horizontal(|ui| {
        for (tab_id, name) in Tab::ALL {
            ui.selectable_value(tab, tab_id, t.tr(name));
        }
    });
    ui.separator();

    let (mut edit, mut render) = (false, false);
    match *tab {
        Tab::General => {
            check(ui, &mut p.markdown_manual_render, t.tr("Render only on request (manual render)"), &mut render);
            check(ui, &mut p.editor_sync_scrolling, t.tr("Synchronize editor and preview scrolling"), &mut edit);
            check(ui, &mut p.editor_show_word_count, t.tr("Show word count"), &mut edit);
            ui.add_enabled_ui(p.editor_show_word_count, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.tr("Count"));
                    for (i, name) in ["words", "characters", "characters without spaces"].iter().enumerate() {
                        edit |= ui.radio_value(&mut p.editor_word_count_type, i as u8, t.tr(name)).changed();
                    }
                });
            });
        }
        Tab::Markdown => {
            ui.label(t.tr("Extensions"));
            for (label, flag) in [
                (t.tr("Tables"), &mut p.extension_tables),
                (t.tr("Fenced code blocks"), &mut p.extension_fenced_code),
                (t.tr("Autolink"), &mut p.extension_autolink),
                (t.tr("Strikethrough"), &mut p.extension_strikethrough),
                (t.tr("Underline"), &mut p.extension_underline),
                (t.tr("Superscript"), &mut p.extension_superscript),
                (t.tr("Highlight"), &mut p.extension_highlight),
                (t.tr("Footnotes"), &mut p.extension_footnotes),
                (t.tr("SmartyPants"), &mut p.extension_smarty_pants),
            ] {
                check(ui, flag, label, &mut render);
            }
        }
        Tab::Editor => {
            ui.horizontal(|ui| {
                ui.label(t.tr("Font size"));
                edit |= ui.add(egui::Slider::new(&mut p.editor_base_font.size, 8.0..=36.0).suffix(" pt")).changed();
            });
            if combo(ui, "theme", t.tr("Theme"), &mut p.editor_style_name, lists.themes) {
                c.theme = true;
                edit = true;
            }
            ui.separator();
            for (label, value, range) in [
                ("Horizontal margin", &mut p.editor_horizontal_inset, 0.0..=200.0),
                ("Vertical margin", &mut p.editor_vertical_inset, 0.0..=200.0),
                ("Line spacing", &mut p.editor_line_spacing, 0.0..=20.0),
            ] {
                ui.horizontal(|ui| {
                    ui.label(t.tr(label));
                    edit |= ui.add(egui::Slider::new(value, range).suffix(" pt")).changed();
                });
            }
            check(ui, &mut p.editor_width_limited, t.tr("Limit editor width"), &mut edit);
            ui.add_enabled_ui(p.editor_width_limited, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.tr("Maximum width"));
                    edit |= ui.add(egui::Slider::new(&mut p.editor_maximum_width, 200.0..=2000.0).suffix(" pt")).changed();
                });
            });
            check(ui, &mut p.open_in_new_window, t.tr("Open files in a new window instead of a tab"), &mut edit);
            check(ui, &mut p.editor_on_right, t.tr("Show editor on the right"), &mut edit);
            check(ui, &mut p.editor_scrolls_past_end, t.tr("Allow scrolling past the end"), &mut edit);
            ui.separator();
            for (label, flag) in [
                (t.tr("Auto-complete matching characters"), &mut p.editor_complete_matching_characters),
                (t.tr("Convert tabs to spaces"), &mut p.editor_convert_tabs),
                (t.tr("Continue lists and quotes on Enter"), &mut p.editor_insert_prefix_in_block),
                (t.tr("Auto-increment numbered lists"), &mut p.editor_auto_increment_numbered_lists),
            ] {
                check(ui, flag, label, &mut edit);
            }
            ui.horizontal(|ui| {
                ui.label(t.tr("Unordered list marker"));
                for (label, m) in [
                    ("*", UnorderedListMarker::Asterisk),
                    ("+", UnorderedListMarker::PlusSign),
                    ("-", UnorderedListMarker::MinusSign),
                ] {
                    edit |= ui.radio_value(&mut p.editor_unordered_list_marker, m, t.tr(label)).changed();
                }
            });
        }
        Tab::Rendering => {
            if combo(ui, "style", t.tr("Preview style"), &mut p.html_style_name, lists.styles) {
                render = true;
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(t.tr("Highlighting theme"));
                let shown = if p.html_highlighting_theme_name.is_empty() { "default" } else { &p.html_highlighting_theme_name };
                egui::ComboBox::from_id_salt("hl-theme").selected_text(shown).show_ui(ui, |ui| {
                    render |= ui.selectable_value(&mut p.html_highlighting_theme_name, String::new(), "default").changed();
                    for n in lists.highlight_themes {
                        render |= ui.selectable_value(&mut p.html_highlighting_theme_name, n.clone(), n).changed();
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(t.tr("Code block label"));
                for (name, v) in [("None", CodeBlockAccessory::None), ("Language name", CodeBlockAccessory::LanguageName)] {
                    render |= ui.radio_value(&mut p.html_code_block_accessory, v, t.tr(name)).changed();
                }
            });
            ui.separator();
            for (label, flag) in [
                (t.tr("Task lists"), &mut p.html_task_list),
                (t.tr("Hard line breaks"), &mut p.html_hard_wrap),
                (t.tr("Math (MathJax)"), &mut p.html_math_jax),
                (t.tr("Detect front matter"), &mut p.html_detect_front_matter),
                (t.tr("Table of contents ([TOC])"), &mut p.html_renders_toc),
                (t.tr("Code block line numbers"), &mut p.html_line_numbers),
                (t.tr("Syntax highlighting"), &mut p.html_syntax_highlighting),
                (t.tr("Mermaid diagrams"), &mut p.html_mermaid),
                (t.tr("Graphviz diagrams"), &mut p.html_graphviz),
            ] {
                check(ui, flag, label, &mut render);
            }
        }
    }
    c.rerender = render;
    c.saved = edit || render;
    c
}
