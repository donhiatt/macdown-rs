//! Glue between egui's `TextEdit` and the pure editing logic in
//! `macdown-core`: highlighting layouter, key-event interception, command
//! application and theme colors.

use eframe::egui::{
    self, Color32, Context, Event, FontFamily, FontId, Id, Key, Stroke, TextFormat,
    text::{CCursor, CCursorRange, LayoutJob},
    text_edit::TextEditState,
};
use macdown_core::{
    Rgba,
    command::{Command, CommandContext, url_from_clipboard},
    edit::{self, EnterOptions, TextState},
    highlight::{self, Segment},
    prefs::Preferences,
    theme::Theme,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub fn color32(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.to_u8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Recomputes highlighting only when the text or theme changes.
#[derive(Default)]
pub struct HighlightCache {
    key: Option<(usize, u64, String)>,
    segments: Vec<Segment>,
}

impl HighlightCache {
    pub fn segments(&mut self, text: &str, theme: &Theme, theme_name: &str) -> &[Segment] {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        let key = (text.len(), h.finish(), theme_name.to_owned());
        if self.key.as_ref() != Some(&key) {
            self.segments = highlight::segments(text, theme);
            self.key = Some(key);
        }
        &self.segments
    }
}

const BOLD_FONT: &str = "Hack-Bold";

/// The bold monospace family (egui's built-in monospace is Hack, which has no
/// bold in egui's bundle, so Hack Bold ships in `resources/Fonts`).
fn bold_family() -> FontFamily {
    FontFamily::Name(BOLD_FONT.into())
}

/// Registers the bold face. Call once at startup.
pub fn install_fonts(ctx: &Context) {
    let Some(file) = crate::preview::Resources::get("Fonts/Hack-Bold.ttf") else { return };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert(BOLD_FONT.into(), std::sync::Arc::new(egui::FontData::from_owned(file.data.into_owned())));
    // Fall back to the regular monospace for glyphs Hack Bold lacks.
    let mut chain = vec![BOLD_FONT.to_owned()];
    chain.extend(fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default());
    fonts.families.insert(bold_family(), chain);
    ctx.set_fonts(fonts);
}

/// Builds the styled layout, using the bold face where the theme asks.
#[allow(clippy::too_many_arguments)] // plain drawing parameters
pub fn layout_job(
    text: &str,
    segments: &[Segment],
    theme: &Theme,
    base_size: f32,
    // Applied to theme-specified sizes (headings) as well as the base size.
    scale: f32,
    line_spacing: f32,
    wrap_width: f32,
    bold_available: bool,
) -> LayoutJob {
    let default_fg = theme.editor.foreground.map_or(Color32::PLACEHOLDER, color32);
    let has_bold = bold_available;
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    for seg in segments {
        let s = &seg.style;
        let color = s.foreground.map_or(default_fg, color32);
        let size = s.size_pt.unwrap_or(base_size) * scale;
        job.append(
            &text[seg.range.clone()],
            0.0,
            TextFormat {
                font_id: FontId::new(size, if s.bold && has_bold { bold_family() } else { FontFamily::Monospace }),
                // Extra leading between lines, like NSParagraphStyle's lineSpacing.
                line_height: Some(size * 1.2 + line_spacing),
                color,
                italics: s.italic,
                underline: if s.underline { Stroke::new(1.0, color) } else { Stroke::NONE },
                background: s.background.map_or(Color32::TRANSPARENT, color32),
                ..Default::default()
            },
        );
    }
    job
}

/// Applies a theme's editor colors to the `ui` that will host the editor.
pub fn apply_theme_visuals(ui: &mut egui::Ui, theme: &Theme) {
    let e = &theme.editor;
    let v = ui.visuals_mut();
    if let Some(bg) = e.background {
        v.extreme_bg_color = color32(bg);
        v.panel_fill = color32(bg);
    }
    if let Some(c) = e.caret {
        v.text_cursor.stroke.color = color32(c);
    }
    if let Some(bg) = e.selection_background {
        v.selection.bg_fill = color32(bg);
    }
    if let Some(fg) = e.selection_foreground {
        v.selection.stroke.color = color32(fg);
    }
}

// ---------------------------------------------------------------------------
// Selection <-> TextState
// ---------------------------------------------------------------------------

/// Current text and selection of the editor `id` as a [`TextState`].
pub fn read_state(ctx: &Context, id: Id, text: &str) -> TextState {
    let end = text.chars().count();
    let range = TextEditState::load(ctx, id).and_then(|s| s.cursor.char_range());
    match range {
        Some(r) => TextState::new(text, r.primary.index.0, r.secondary.index.0),
        None => TextState::caret(text, end),
    }
}

/// Writes `st` back into `text` and the editor's cursor.
pub fn write_state(ctx: &Context, id: Id, text: &mut String, st: TextState) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(st.start), CCursor::new(st.end))));
    state.store(ctx, id);
    *text = st.text;
}

/// Runs a Format command on the editor's current selection.
pub fn run_command(ctx: &Context, id: Id, text: &mut String, cmd: Command, prefs: &Preferences) {
    let st = read_state(ctx, id, text);
    // Only links and images use the clipboard; don't touch it otherwise.
    let clip = matches!(cmd, Command::Link | Command::Image)
        .then(|| arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok())
        .flatten()
        .and_then(|t| url_from_clipboard(&t));
    let cx = CommandContext {
        convert_tabs: prefs.editor_convert_tabs,
        unordered_list_marker: prefs.editor_unordered_list_marker_str(),
        clipboard_url: clip.as_deref(),
    };
    write_state(ctx, id, text, cmd.run(&st, &cx));
}

// ---------------------------------------------------------------------------
// Key interception
// ---------------------------------------------------------------------------

/// Events that change the text; interception only proceeds while it has
/// handled every such event before the one under consideration, so egui
/// never sees them out of order.
fn is_edit_event(e: &Event) -> bool {
    match e {
        Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) => true,
        Event::Key { key, pressed: true, .. } => {
            matches!(key, Key::Enter | Key::Tab | Key::Backspace | Key::Delete)
        }
        _ => false,
    }
}

/// Applies MacDown's smart-editing rules to this frame's key events.
/// Handled events are removed so `TextEdit` doesn't process them again.
/// Returns true if the text changed.
pub fn intercept_events(ctx: &Context, id: Id, text: &mut String, prefs: &Preferences) -> bool {
    if !ctx.memory(|m| m.has_focus(id)) {
        return false;
    }
    let mut st = read_state(ctx, id, text);
    let mut changed = false;

    loop {
        // Re-find the first edit event each round: handled ones were removed.
        let found = ctx.input(|i| {
            i.events.iter().enumerate().find(|(_, e)| is_edit_event(e)).map(|(idx, e)| (idx, e.clone()))
        });
        let Some((idx, event)) = found else { break };
        let Some(new) = handle(&st, &event, prefs) else { break };
        ctx.input_mut(|i| {
            i.events.remove(idx);
        });
        st = new;
        changed = true;
    }
    if changed {
        write_state(ctx, id, text, st);
    }
    changed
}

fn handle(st: &TextState, event: &Event, prefs: &Preferences) -> Option<TextState> {
    match event {
        Event::Text(s) if prefs.editor_complete_matching_characters => {
            edit::complete_matching_characters(st, s, prefs.extension_strikethrough)
        }
        Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none() => {
            edit::smart_enter(
                st,
                EnterOptions {
                    insert_prefix_in_block: prefs.editor_insert_prefix_in_block,
                    auto_increment_numbered_lists: prefs.editor_auto_increment_numbered_lists,
                },
            )
        }
        Event::Key { key: Key::Tab, pressed: true, modifiers, .. } => {
            let cx = CommandContext {
                convert_tabs: prefs.editor_convert_tabs,
                ..CommandContext::default()
            };
            if modifiers.shift {
                Some(Command::Unindent.run(st, &cx))
            } else if modifiers.is_none() {
                if st.has_selection() {
                    Some(Command::Indent.run(st, &cx))
                } else if prefs.editor_convert_tabs {
                    Some(edit::insert_spaces_for_tab(st))
                } else {
                    None // a literal tab, handled by TextEdit
                }
            } else {
                None
            }
        }
        Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } if modifiers.is_none() => {
            if prefs.editor_complete_matching_characters
                && let Some(s) = edit::delete_matching_characters(st)
            {
                return Some(s);
            }
            if prefs.editor_convert_tabs { edit::unindent_for_spaces_before(st) } else { None }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn prefs() -> Preferences {
        Preferences { editor_complete_matching_characters: true, ..Preferences::default() }
    }

    #[test]
    fn typed_open_bracket_is_completed() {
        let st = TextState::caret("", 0);
        let out = handle(&st, &Event::Text("(".into()), &prefs()).unwrap();
        assert_eq!((out.text.as_str(), out.start), ("()", 1));
    }

    #[test]
    fn completion_respects_the_preference() {
        let st = TextState::caret("", 0);
        assert!(handle(&st, &Event::Text("(".into()), &Preferences::default()).is_none());
    }

    #[test]
    fn enter_continues_a_list() {
        let st = TextState::caret("- a", 3);
        let out = handle(&st, &key(Key::Enter, Modifiers::NONE), &prefs()).unwrap();
        assert_eq!(out.text, "- a\n- ");
        // Shift+Enter is left alone.
        assert!(handle(&st, &key(Key::Enter, Modifiers::SHIFT), &prefs()).is_none());
    }

    #[test]
    fn tab_behavior() {
        let p = prefs();
        let sel = TextState::new("a\nb", 0, 3);
        assert_eq!(handle(&sel, &key(Key::Tab, Modifiers::NONE), &p).unwrap().text, "\ta\n\tb");
        assert_eq!(
            handle(&TextState::new("\ta", 0, 2), &key(Key::Tab, Modifiers::SHIFT), &p).unwrap().text,
            "a"
        );
        // Plain tab at a caret is a literal tab unless tabs convert to spaces.
        let caret = TextState::caret("ab", 2);
        assert!(handle(&caret, &key(Key::Tab, Modifiers::NONE), &p).is_none());
        let spaces = Preferences { editor_convert_tabs: true, ..p };
        assert_eq!(handle(&caret, &key(Key::Tab, Modifiers::NONE), &spaces).unwrap().text, "ab  ");
    }

    #[test]
    fn backspace_deletes_empty_pair() {
        let st = TextState::caret("()", 1);
        assert_eq!(handle(&st, &key(Key::Backspace, Modifiers::NONE), &prefs()).unwrap().text, "");
    }

    #[test]
    fn layout_covers_the_whole_text() {
        let (theme, _) = Theme::parse("editor\nforeground: cccccc\n\nH1\nfont-size: 24px\n");
        let text = "# Title\nbody\n";
        let segs = highlight::segments(text, &theme);
        let job = layout_job(text, &segs, &theme, 14.0, 1.0, 3.0, 500.0, true);
        assert_eq!(job.text, text);
        assert!(job.sections.iter().any(|s| s.format.font_id.size == 24.0));
        // Line spacing adds to every size's line height.
        assert!(job.sections.iter().all(|s| s.format.line_height.is_some_and(|h| h > s.format.font_id.size + 3.0)));
    }

    #[test]
    fn strong_text_uses_the_bold_face() {
        let (theme, _) = Theme::parse("STRONG\nfont-style: bold\n");
        let text = "a **b** c";
        let segs = highlight::segments(text, &theme);
        let bold = |avail| layout_job(text, &segs, &theme, 14.0, 1.0, 0.0, 500.0, avail);
        let is_bold = |s: &egui::text::LayoutSection| s.format.font_id.family == bold_family();
        assert!(bold(true).sections.iter().any(is_bold));
        assert!(!bold(false).sections.iter().any(is_bold), "falls back when the face is missing");
    }

    #[test]
    fn cache_reuses_until_text_changes() {
        let (theme, _) = Theme::parse("");
        let mut c = HighlightCache::default();
        let a = c.segments("# a", &theme, "t").len();
        assert_eq!(c.segments("# a", &theme, "t").len(), a);
        assert!(c.key.is_some());
        let before = c.key.clone();
        c.segments("# ab", &theme, "t");
        assert_ne!(c.key, before);
    }
}
