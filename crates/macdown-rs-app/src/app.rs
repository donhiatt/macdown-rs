use crate::editor::{self, HighlightCache};
use crate::prefs_ui;
use macdown_core::i18n::{Catalog, Counted, pick_language};
use std::rc::Rc;
use crate::preview::{Preview, Report, Resources, res_url};
use crate::scrollsync::{self, EditorMetrics, PreviewMetrics};
use eframe::egui::{self, Id, Key, KeyboardShortcut, Modifiers};
use macdown_core::{
    Asset, AssetKind, AssetOption, AssetSource,
    anchors::{Anchor, anchors},
    openreq::{OpenRequest, char_index_of},
    asset::{TYPE_CSS, TYPE_JAVASCRIPT, TYPE_MATHJAX_CONFIG},
    command::Command,
    page::{DEFAULT_TEMPLATE, render_page},
    prefs::{CodeBlockAccessory, Preferences, UnorderedListMarker},
    render::{LanguageMap, render_markdown},
    text::title_string,
    util::get_object_from_javascript,
    theme::Theme,
};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const RENDER_DEBOUNCE: Duration = Duration::from_millis(150);
const MATHJAX_CDN: &str =
    "https://cdnjs.cloudflare.com/ajax/libs/mathjax/2.7.3/MathJax.js?config=TeX-AMS-MML_HTMLorMML";
const SHORTCUT_OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SHORTCUT_NEW_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::T);
const SHORTCUT_NEW_WINDOW: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::N);
const SHORTCUT_CLOSE_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);
const SHORTCUT_NEXT_TAB: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL, Key::Tab);
const SHORTCUT_PREV_TAB: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::Tab);
// Cmd+=, Cmd+- and Cmd+0 belong to MacDown's Format menu, hence Alt here.
const SHORTCUT_TEXT_BIGGER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus);
const SHORTCUT_TEXT_SMALLER: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::Minus);
const SHORTCUT_TEXT_NORMAL: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::Num0);
const TEXT_SCALE_STEP: f64 = 0.1;
const TEXT_SCALE_RANGE: (f64, f64) = (0.5, 3.0);
const SHORTCUT_SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const SHORTCUT_PREFS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);
const SHORTCUT_PRINT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
const MACDOWN_URL: &str = "https://github.com/MacDownApp/macdown";
const FALLBACK_THEME: &str = "Tomorrow+";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveChoice {
    Save,
    Discard,
    Cancel,
}

fn ask_save_changes(name: &str) -> SaveChoice {
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("MacDown-rs")
        .set_description(format!("Do you want to save the changes you made to “{name}”?\n\nYour changes will be lost if you don't save them."))
        .set_buttons(rfd::MessageButtons::YesNoCancelCustom("Save".into(), "Don't Save".into(), "Cancel".into()))
        .show();
    match answer {
        rfd::MessageDialogResult::Custom(s) if s == "Save" => SaveChoice::Save,
        rfd::MessageDialogResult::Custom(s) if s == "Don't Save" => SaveChoice::Discard,
        rfd::MessageDialogResult::Yes => SaveChoice::Save,
        rfd::MessageDialogResult::No => SaveChoice::Discard,
        _ => SaveChoice::Cancel,
    }
}

fn editor_id(doc: u64) -> Id {
    Id::unique(("macdown-editor", doc))
}

/// One open document (a tab).
struct Doc {
    /// Stable identity, so egui keeps cursor, undo and scroll state per tab.
    id: u64,
    text: String,
    path: Option<PathBuf>,
    dirty: bool,
    /// Editor lines that map to preview headers/images (scroll sync).
    anchors: Vec<Anchor>,
}

impl Doc {
    fn new(id: u64, text: String, path: Option<PathBuf>) -> Self {
        Self { id, text, path, dirty: false, anchors: Vec::new() }
    }

    fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "Untitled".to_owned(), |n| n.to_string_lossy().into_owned())
    }

    /// An untouched untitled document, which opening a file may replace.
    fn is_pristine(&self) -> bool {
        self.path.is_none() && !self.dirty
    }
}

/// Whether an open menu (or submenu) reaches into `rect`. Menus are egui
/// foreground areas, which the native preview would otherwise draw over.
fn menu_overlaps(ctx: &egui::Context, rect: egui::Rect) -> bool {
    ctx.memory(|m| {
        m.areas().visible_layer_ids().iter().any(|layer| {
            layer.order == egui::Order::Foreground && m.area_rect(layer.id).is_some_and(|r| r.intersects(rect))
        })
    })
}

/// One Format-menu entry: label, command and (MacDown's) keyboard shortcut.
struct CommandEntry {
    label: &'static str,
    command: Command,
    shortcut: Option<KeyboardShortcut>,
}

/// Ordered so shortcuts that need Shift are matched before their plain
/// counterparts (egui matches modifiers loosely).
fn command_table() -> Vec<CommandEntry> {
    let cmd = Modifiers::COMMAND;
    let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    let e = |label, command, shortcut| CommandEntry { label, command, shortcut };
    vec![
        e("Link", Command::Link, Some(KeyboardShortcut::new(cmd_shift, Key::K))),
        e("Image", Command::Image, Some(KeyboardShortcut::new(cmd_shift, Key::I))),
        e("Ordered List", Command::OrderedList, Some(KeyboardShortcut::new(cmd_shift, Key::O))),
        e("Unordered List", Command::UnorderedList, Some(KeyboardShortcut::new(cmd_shift, Key::U))),
        e("Blockquote", Command::Blockquote, Some(KeyboardShortcut::new(cmd_shift, Key::B))),
        e("Strong", Command::Strong, Some(KeyboardShortcut::new(cmd, Key::B))),
        e("Emphasis", Command::Emphasis, Some(KeyboardShortcut::new(cmd, Key::I))),
        e("Underline", Command::Underline, Some(KeyboardShortcut::new(cmd, Key::U))),
        e("Strikethrough", Command::Strikethrough, Some(KeyboardShortcut::new(cmd, Key::Minus))),
        e("Highlight", Command::Highlight, Some(KeyboardShortcut::new(cmd, Key::Equals))),
        e("Inline Code", Command::InlineCode, Some(KeyboardShortcut::new(cmd, Key::K))),
        e("Comment", Command::Comment, Some(KeyboardShortcut::new(cmd, Key::Slash))),
        e("Header 1", Command::Header(1), Some(KeyboardShortcut::new(cmd, Key::Num1))),
        e("Header 2", Command::Header(2), Some(KeyboardShortcut::new(cmd, Key::Num2))),
        e("Header 3", Command::Header(3), Some(KeyboardShortcut::new(cmd, Key::Num3))),
        e("Header 4", Command::Header(4), Some(KeyboardShortcut::new(cmd, Key::Num4))),
        e("Header 5", Command::Header(5), Some(KeyboardShortcut::new(cmd, Key::Num5))),
        e("Header 6", Command::Header(6), Some(KeyboardShortcut::new(cmd, Key::Num6))),
        e("Paragraph", Command::Header(0), Some(KeyboardShortcut::new(cmd, Key::Num0))),
        e("Shift Right", Command::Indent, Some(KeyboardShortcut::new(cmd, Key::CloseBracket))),
        e("Shift Left", Command::Unindent, Some(KeyboardShortcut::new(cmd, Key::OpenBracket))),
        e("New Paragraph", Command::NewParagraph, None),
    ]
}

pub struct App {
    prefs: Preferences,
    prefs_path: Option<PathBuf>,
    docs: Vec<Doc>,
    active: usize,
    next_doc_id: u64,
    preview: Preview,
    render_at: Option<Instant>,
    styles: Vec<String>,
    theme_names: Vec<String>,
    theme: Theme,
    highlight: HighlightCache,
    languages: LanguageMap,
    status: String,
    shown_title: String,
    requests: Option<Receiver<OpenRequest>>,
    /// Caret position (1-based line, column) to apply after opening.
    goto: Option<(usize, Option<usize>)>,
    catalog: Rc<Catalog>,
    highlight_themes: Vec<String>,
    /// The bold face loaded (otherwise bold is just not rendered).
    bold_available: bool,
    prefs_open: bool,
    about_open: bool,
    prefs_tab: prefs_ui::Tab,
    /// Latest layout and counts reported by the preview page.
    report: Option<Report>,
    /// Last scroll position pushed to the preview; `None` forces a resend.
    sent_scroll: Option<f32>,
}

fn list_resources(dir: &str, ext: &str) -> Vec<String> {
    let mut v: Vec<String> = Resources::iter()
        .filter_map(|p| p.strip_prefix(dir)?.strip_prefix('/')?.strip_suffix(ext)?.strip_suffix('.').map(str::to_owned))
        .collect();
    v.sort();
    v
}

/// Prism theme names: `Prism/themes/prism-okaidia.css` → `okaidia`
/// (the plain `prism.css` is the default and is not listed).
fn list_highlight_themes() -> Vec<String> {
    let mut v: Vec<String> = Resources::iter()
        .filter_map(|p| p.strip_prefix("Prism/themes/prism-")?.strip_suffix(".css").map(str::to_owned))
        .collect();
    v.sort();
    v
}

/// Loads the UI language: `MACDOWN_LANG` if set, else the OS preference.
/// Missing languages and strings fall back to English.
fn load_catalog() -> Catalog {
    let available: Vec<String> = Resources::iter()
        .filter_map(|p| p.strip_prefix("locales/")?.strip_suffix(".json").map(str::to_owned))
        .collect();
    let requested: Vec<String> = match std::env::var("MACDOWN_LANG") {
        Ok(l) if !l.is_empty() => vec![l],
        _ => sys_locale::get_locales().collect(),
    };
    pick_language(&requested, &available)
        .and_then(|l| Resources::get(&format!("locales/{l}.json")))
        .and_then(|f| Catalog::from_json(std::str::from_utf8(&f.data).ok()?))
        .unwrap_or_default()
}

/// Loads a bundled editor theme, falling back to the default theme.
fn load_theme(name: &str) -> Theme {
    let read = |n: &str| {
        Resources::get(&format!("Themes/{n}.style")).map(|f| String::from_utf8_lossy(&f.data).into_owned())
    };
    let text = read(name).or_else(|| read(FALLBACK_THEME)).unwrap_or_default();
    Theme::parse(&text).0
}

/// Where preferences live. They moved from a "MacDown" folder when the app
/// was renamed; an existing file is copied across once, and the old one is
/// left alone.
fn prefs_file() -> Option<PathBuf> {
    let file = |name: &str| {
        directories::ProjectDirs::from("app", name, name).map(|d| d.config_dir().join("preferences.json"))
    };
    let new = file("MacDown-rs")?;
    if !new.exists()
        && let Some(old) = file("MacDown")
        && old.exists()
        && let Some(dir) = new.parent()
    {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::copy(&old, &new);
    }
    Some(new)
}

impl App {
    pub fn new(open: Vec<OpenRequest>, requests: Receiver<OpenRequest>) -> Self {
        let prefs_path = prefs_file();
        let (prefs, status) = match prefs_path.as_deref().map(Preferences::load) {
            Some(Ok(p)) => (p, String::new()),
            Some(Err(e)) => (Preferences::default(), format!("Couldn't read preferences: {e}")),
            None => (Preferences::default(), String::new()),
        };

        let mut languages = Resources::get("syntax_highlighting.json")
            .and_then(|f| LanguageMap::from_aliases_json(std::str::from_utf8(&f.data).ok()?).ok())
            .unwrap_or_default();
        // Prism's own dependency table (e.g. cpp needs c).
        if let Some(f) = Resources::get("Prism/components.js")
            && let Some(comps) = get_object_from_javascript(&String::from_utf8_lossy(&f.data), "components")
        {
            languages = languages.with_prism_components(&comps);
        }

        let mut app = Self {
            theme: load_theme(&prefs.editor_style_name),
            prefs,
            prefs_path,
            docs: vec![Doc::new(0, String::new(), None)],
            active: 0,
            next_doc_id: 1,
            preview: Preview::default(),
            render_at: Some(Instant::now()),
            styles: list_resources("Styles", "css"),
            theme_names: list_resources("Themes", "style"),
            highlight: HighlightCache::default(),
            languages,
            status,
            shown_title: String::new(),
            requests: None,
            goto: None,
            catalog: Rc::new(load_catalog()),
            highlight_themes: list_highlight_themes(),
            bold_available: Resources::get("Fonts/Hack-Bold.ttf").is_some(),
            prefs_open: false,
            about_open: false,
            prefs_tab: prefs_ui::Tab::default(),
            report: None,
            sent_scroll: None,
        };
        app.requests = Some(requests);
        if open.is_empty() {
            app.docs[0].text = Resources::get("help.md")
                .and_then(|f| String::from_utf8(f.data.into_owned()).ok())
                .unwrap_or_default();
        }
        for r in open {
            app.open_request(r);
        }
        app
    }

    /// Opens a request from the command line or another launch: in a new tab,
    /// or in its own window if that is the preference. A path that doesn't
    /// exist yet starts an empty document there (as MacDown does).
    fn open_request(&mut self, req: OpenRequest) {
        if std::env::var_os("MACDOWN_LOG_REQUESTS").is_some() {
            eprintln!("[app] open {req:?}");
        }
        // The first document of a launch fills the untouched start-up tab.
        let fresh_window = self.docs.len() == 1 && self.docs[0].is_pristine();
        if self.prefs.open_in_new_window && !fresh_window {
            crate::spawn_new_instance(Some(&req));
            return;
        }
        self.open_in_tab(req.path.clone());
        self.goto = req.line.map(|l| (l, req.column));
    }

    /// Takes requests forwarded by later launches.
    fn poll_requests(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.requests else { return };
        let pending: Vec<OpenRequest> = rx.try_iter().collect();
        for req in pending {
            self.open_request(req);
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn switch_to(&mut self, index: usize) {
        if index < self.docs.len() && index != self.active {
            self.active = index;
            // The shared preview now shows another document.
            self.report = None;
            self.sent_scroll = None;
            self.render_at = Some(Instant::now());
        }
    }

    /// Adds a document and makes it the active tab.
    fn add_tab(&mut self, text: String, path: Option<PathBuf>) {
        // An untouched untitled tab is replaced rather than left behind.
        if self.docs[self.active].is_pristine() {
            let id = self.docs[self.active].id;
            self.docs[self.active] = Doc::new(id, text, path);
            self.report = None;
            self.sent_scroll = None;
            self.render_at = Some(Instant::now());
            return;
        }
        let id = self.next_doc_id;
        self.next_doc_id += 1;
        self.docs.push(Doc::new(id, text, path));
        let last = self.docs.len() - 1;
        self.switch_to(last);
    }

    fn new_tab(&mut self) {
        let id = self.next_doc_id;
        self.next_doc_id += 1;
        self.docs.push(Doc::new(id, String::new(), None));
        let last = self.docs.len() - 1;
        self.switch_to(last);
    }

    /// Opens `path` in a tab, or switches to the tab that already has it.
    /// A path that doesn't exist yet starts an empty document there.
    fn open_in_tab(&mut self, path: PathBuf) {
        let same = |a: &std::path::Path, b: &std::path::Path| {
            a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
        };
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref().is_some_and(|p| same(p, &path))) {
            self.switch_to(i);
            return;
        }
        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(t) => {
                    self.remember(&path);
                    self.add_tab(t, Some(path));
                    self.status.clear();
                }
                Err(e) => self.status = format!("Couldn't open {}: {e}", path.display()),
            }
        } else {
            self.status = format!("New file {}", path.display());
            self.add_tab(String::new(), Some(path));
        }
    }

    /// Closes tab `index` after asking about unsaved changes. Returns false
    /// if the user cancelled. Closing the last tab closes the window.
    fn close_tab(&mut self, ctx: &egui::Context, index: usize) -> bool {
        if index >= self.docs.len() {
            return false;
        }
        // Save and the dialog act on the active tab, so show the one at stake.
        self.switch_to(index);
        if !self.confirm_discard() {
            return false;
        }
        if self.docs.len() == 1 {
            self.docs[0].dirty = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        self.docs.remove(index);
        // Keep showing the neighbour that slid into place.
        let next = index.min(self.docs.len() - 1);
        self.active = next;
        self.report = None;
        self.sent_scroll = None;
        self.render_at = Some(Instant::now());
        true
    }

    /// Asks about every document with unsaved changes. False if cancelled.
    fn confirm_close_window(&mut self) -> bool {
        let dirty: Vec<usize> = (0..self.docs.len()).filter(|&i| self.docs[i].dirty).collect();
        for i in dirty {
            self.switch_to(i);
            if !self.confirm_discard() {
                return false;
            }
        }
        true
    }

    /// Moves the caret to a requested line/column once the text is loaded.
    fn apply_goto(&mut self, ctx: &egui::Context) {
        let Some((line, column)) = self.goto.take() else { return };
        let at = char_index_of(&self.docs[self.active].text, line, column);
        let st = macdown_core::edit::TextState::caret(&self.docs[self.active].text, at);
        editor::write_state(ctx, editor_id(self.docs[self.active].id), &mut self.docs[self.active].text, st);
        ctx.memory_mut(|m| m.request_focus(editor_id(self.docs[self.active].id)));
    }

    fn save_to(&mut self, path: PathBuf) {
        match std::fs::write(&path, &self.docs[self.active].text) {
            Ok(()) => {
                self.remember(&path);
                self.docs[self.active].path = Some(path);
                self.docs[self.active].dirty = false;
                self.status.clear();
                self.render_at = Some(Instant::now()); // doc dir may have changed
            }
            Err(e) => self.status = format!("Couldn't save {}: {e}", path.display()),
        }
    }

    fn save(&mut self) {
        match self.docs[self.active].path.clone() {
            Some(p) => self.save_to(p),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) {
        let mut dlg = rfd::FileDialog::new().add_filter("Markdown", &["md", "markdown", "txt"]);
        if let Some(dir) = self.docs[self.active].path.as_deref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.set_file_name("Untitled.md").save_file() {
            self.save_to(p);
        }
    }

    /// File > Open: a tab, or a new window if `new_window` (or the
    /// preference) says so.
    fn open_dialog(&mut self, new_window: bool) {
        let Some(p) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "txt"])
            .pick_file()
        else {
            return;
        };
        self.open_file(p, new_window);
    }

    fn open_file(&mut self, path: PathBuf, new_window: bool) {
        if new_window {
            crate::spawn_new_instance(Some(&OpenRequest { path, line: None, column: None }));
        } else {
            self.open_request(OpenRequest { path, line: None, column: None });
        }
    }

    /// Whether it's OK to replace or close the current document. With
    /// unsaved changes, asks Save / Don't Save / Cancel.
    fn confirm_discard(&mut self) -> bool {
        self.confirm_discard_with(ask_save_changes)
    }

    fn confirm_discard_with(&mut self, ask: impl FnOnce(&str) -> SaveChoice) -> bool {
        if !self.docs[self.active].dirty {
            return true;
        }
        let name = self.docs[self.active].name();
        match ask(&name) {
            SaveChoice::Save => {
                self.save();
                // A cancelled Save As leaves the document dirty: stay put.
                !self.docs[self.active].dirty
            }
            SaveChoice::Discard => true,
            SaveChoice::Cancel => false,
        }
    }

    /// Adds `path` to the Open Recent list.
    fn remember(&mut self, path: &std::path::Path) {
        self.prefs.add_recent(path);
        self.save_prefs();
    }

    fn save_prefs(&mut self) {
        if let Some(path) = &self.prefs_path
            && let Err(e) = self.prefs.save(path)
        {
            self.status = format!("Couldn't save preferences: {e}");
        }
    }

    fn text_changed(&mut self) {
        self.docs[self.active].dirty = true;
        self.docs[self.active].anchors = anchors(&self.docs[self.active].text);
        self.render_at = Some(Instant::now() + RENDER_DEBOUNCE);
    }

    fn run_command(&mut self, ctx: &egui::Context, cmd: Command) {
        editor::run_command(ctx, editor_id(self.docs[self.active].id), &mut self.docs[self.active].text, cmd, &self.prefs);
        ctx.memory_mut(|m| m.request_focus(editor_id(self.docs[self.active].id)));
        self.text_changed();
    }

    /// Stylesheets and scripts for the page, per the current preferences.
    /// Styles and scripts for the page. With `export`, bundled files are
    /// inlined so the result doesn't depend on the `macdown://` protocol.
    fn assets(&self, export: bool, languages: &[String]) -> (Vec<Asset>, Vec<Asset>) {
        let source = |p: &str| {
            if export && let Some(f) = Resources::get(p) {
                AssetSource::Inline(String::from_utf8_lossy(&f.data).into_owned())
            } else {
                AssetSource::Remote(res_url(p))
            }
        };
        let css = |p: &str| Asset::new(AssetKind::StyleSheet, Some(source(p)), Some(TYPE_CSS));
        let js = |p: &str| Asset::new(AssetKind::Script, Some(source(p)), Some(TYPE_JAVASCRIPT));
        let p = &self.prefs;
        let (mut styles, mut scripts) = (Vec::new(), Vec::new());

        styles.push(css(&format!("Styles/{}.css", p.html_style_name)));
        if p.html_task_list {
            scripts.push(js("Extensions/tasklist.js"));
        }
        if p.html_syntax_highlighting {
            self.prism_assets(&css, &js, languages, &mut styles, &mut scripts);
        }
        // As in MacDown, diagrams are gated on syntax highlighting being on.
        if p.html_syntax_highlighting {
            if p.html_mermaid {
                styles.push(css("Extensions/mermaid.forest.css"));
                scripts.push(js("Extensions/mermaid.min.js"));
                scripts.push(js("Extensions/mermaid.init.js"));
            }
            if p.html_graphviz {
                scripts.push(js("Extensions/viz.js"));
                scripts.push(js("Extensions/viz.init.js"));
            }
        }
        if p.html_math_jax {
            if let Some(f) = Resources::get("MathJax/init.js") {
                let init = String::from_utf8_lossy(&f.data).into_owned();
                scripts.push(Asset::inline_script(init, TYPE_MATHJAX_CONFIG));
            }
            scripts.push(Asset::remote_script(MATHJAX_CDN));
        }
        (styles, scripts)
    }

    /// Prism: theme, core, one script per language used (plus `-extras`),
    /// and the optional line-number / language-label plugins. Mirrors
    /// `prismStylesheets` / `prismScripts` in MPRenderer.m.
    fn prism_assets(
        &self,
        css: &dyn Fn(&str) -> Asset,
        js: &dyn Fn(&str) -> Asset,
        languages: &[String],
        styles: &mut Vec<Asset>,
        scripts: &mut Vec<Asset>,
    ) {
        let p = &self.prefs;
        let exists = |path: &str| Resources::get(path).is_some();
        let theme = format!("Prism/themes/prism-{}.css", p.html_highlighting_theme_name.to_lowercase());
        styles.push(css(if exists(&theme) { &theme } else { "Prism/themes/prism.css" }));
        let labels = p.html_code_block_accessory == CodeBlockAccessory::LanguageName;
        if p.html_line_numbers {
            styles.push(css("Prism/plugins/line-numbers/prism-line-numbers.css"));
        }
        if labels {
            styles.push(css("Prism/plugins/toolbar/prism-toolbar.css"));
        }

        scripts.push(js("Prism/components/prism-core.min.js"));
        for lang in languages {
            let lang = lang.to_lowercase();
            // Names come from user documents; keep them to plain identifiers.
            if !lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                continue;
            }
            for name in [format!("prism-{lang}"), format!("prism-{lang}-extras")] {
                let path = format!("Prism/components/{name}.min.js");
                if exists(&path) {
                    scripts.push(js(&path));
                }
            }
        }
        if p.html_line_numbers {
            scripts.push(js("Prism/plugins/line-numbers/prism-line-numbers.min.js"));
        }
        if labels {
            scripts.push(js("Prism/plugins/toolbar/prism-toolbar.min.js"));
            scripts.push(js("Prism/plugins/show-language/prism-show-language.min.js"));
        }
    }

    /// The preferences window. The native preview draws above egui, so the
    /// preview is hidden while this is open (see `ui`).
    fn prefs_window(&mut self, ctx: &egui::Context) {
        if !self.prefs_open {
            return;
        }
        let mut open = true;
        let mut changes = prefs_ui::Changes::default();
        let lists = prefs_ui::Lists { styles: &self.styles, themes: &self.theme_names, highlight_themes: &self.highlight_themes };
        let t = Rc::clone(&self.catalog);
        egui::Window::new(t.tr("Preferences")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            changes = prefs_ui::show(ui, &mut self.prefs_tab, &mut self.prefs, &lists, &t);
        });
        self.prefs_open = open;
        if changes.theme {
            self.theme = load_theme(&self.prefs.editor_style_name);
        }
        if changes.rerender {
            self.render_at = Some(Instant::now());
        }
        if changes.saved {
            self.save_prefs();
        }
    }

    /// Help > About: version, and credit to the MacDown this is based on.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let mut open = true;
        egui::Window::new(self.catalog.tr("About MacDown-rs"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.heading("MacDown-rs");
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.add_space(8.0);
                    ui.label("A Markdown editor with live preview,");
                    ui.label("written in Rust for macOS, Windows and Linux.");
                    ui.add_space(8.0);
                    ui.label("Based on MacDown by Tzu-ping Chung:");
                    ui.hyperlink_to(MACDOWN_URL, MACDOWN_URL);
                    ui.add_space(8.0);
                    ui.label("Released under the MIT License.");
                });
            });
        self.about_open = open;
    }

    /// The View menu's text scale, kept in range even if the file was edited.
    fn text_scale(&self) -> f64 {
        self.prefs.view_text_scale.clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1)
    }

    /// Makes text `steps` steps bigger (negative: smaller); 0 is normal size.
    fn resize_text(&mut self, steps: i32) {
        let scale = if steps == 0 { 1.0 } else { self.text_scale() + f64::from(steps) * TEXT_SCALE_STEP };
        // Rounded so repeated steps land back on exactly 1.0.
        self.prefs.view_text_scale = ((scale * 10.0).round() / 10.0).clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1);
        self.sent_scroll = None;
        self.save_prefs();
    }

    fn title(&self) -> String {
        title_string(&self.docs[self.active].text).unwrap_or_default()
    }

    /// A standalone HTML document (styles and bundled scripts inlined).
    fn export_html(&self) -> String {
        let out = render_markdown(&self.docs[self.active].text, &self.prefs.render_options(), &self.languages);
        let (styles, scripts) = self.assets(true, &out.languages);
        let body = format!("<div id=\"md-body\">{}</div>", out.html);
        render_page(
            DEFAULT_TEMPLATE, &self.title(), &body, &styles, AssetOption::Embedded, &scripts, AssetOption::Embedded,
        )
        .unwrap_or_else(|e| format!("<pre>Template error: {e}</pre>"))
    }

    fn export_html_dialog(&mut self) {
        let stem = self.docs[self.active].path.as_deref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let name = format!("{}.html", stem.as_deref().unwrap_or("Untitled"));
        let mut dlg = rfd::FileDialog::new().add_filter("HTML", &["html", "htm"]);
        if let Some(dir) = self.docs[self.active].path.as_deref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.set_file_name(name).save_file() {
            self.status = match std::fs::write(&p, self.export_html()) {
                Ok(()) => format!("Exported {}", p.display()),
                Err(e) => format!("Couldn't export {}: {e}", p.display()),
            };
        }
    }

    /// Copies the rendered body HTML (not a full page), like Copy HTML.
    fn copy_html(&mut self, ctx: &egui::Context) {
        let out = render_markdown(&self.docs[self.active].text, &self.prefs.render_options(), &self.languages);
        ctx.copy_text(out.html);
        self.status = "Copied HTML to the clipboard".into();
    }

    /// Opens the system print dialog for the preview; "Save as PDF" is in
    /// that dialog on macOS, Windows and Linux.
    fn print_preview(&mut self) {
        if let Err(e) = self.preview.print() {
            self.status = format!("Couldn't print: {e}");
        }
    }

    /// Status-bar text for the word/character count, if enabled.
    fn count_label(&self) -> Option<String> {
        if !self.prefs.editor_show_word_count {
            return None;
        }
        let r = self.report.as_ref()?;
        Some(match self.prefs.editor_word_count_type {
            1 => self.catalog.count(Counted::Characters, r.characters),
            2 => self.catalog.count(Counted::CharactersNoSpaces, r.characters_no_spaces),
            _ => self.catalog.count(Counted::Words, r.words),
        })
    }

    /// Scrolls the preview to match the editor (see `scrollsync`).
    fn sync_scroll(&mut self, header_ys: Vec<f32>, content_h: f32, visible_h: f32, scroll_y: f32) {
        if !self.prefs.editor_sync_scrolling {
            return;
        }
        let Some(report) = &self.report else { return };
        let ys = scrollsync::filter_header_ys(header_ys, content_h, visible_h);
        let target = scrollsync::preview_scroll_y(
            &EditorMetrics { header_ys: &ys, content_height: content_h, visible_height: visible_h, scroll_y },
            &PreviewMetrics {
                header_ys: &report.headers,
                content_height: report.content_height,
                visible_height: report.visible_height,
            },
        );
        if self.sent_scroll.is_none_or(|s| (s - target).abs() >= 1.0) {
            self.preview.scroll_to(target);
            self.sent_scroll = Some(target);
        }
    }

    fn render(&mut self) {
        self.docs[self.active].anchors = anchors(&self.docs[self.active].text);
        let out = render_markdown(&self.docs[self.active].text, &self.prefs.render_options(), &self.languages);
        let (styles, scripts) = self.assets(false, &out.languages);

        let tags = |a: &[Asset]| -> String {
            a.iter().filter_map(|a| a.html(AssetOption::FullLink)).collect::<Vec<_>>().join("\n")
        };
        let shell_key = format!("{}|{}", tags(&styles), tags(&scripts));

        let title = title_string(&self.docs[self.active].text).unwrap_or_default();
        let body = format!("<div id=\"md-body\">{}</div>", out.html);
        let page = render_page(
            DEFAULT_TEMPLATE, &title, &body, &styles, AssetOption::FullLink, &scripts, AssetOption::FullLink,
        )
        .unwrap_or_else(|e| format!("<pre>Template error: {e}</pre>"));

        let doc_dir = self.docs[self.active].path.as_deref().and_then(|p| p.parent()).map(PathBuf::from);
        self.preview.set_content(page, out.html, shell_key, doc_dir);
    }

    fn window_title(&self) -> String {
        let doc = &self.docs[self.active];
        format!("{}{} — MacDown-rs", doc.name(), if doc.dirty { " •" } else { "" })
    }

    /// One selectable label per document, each with a close button;
    /// middle-click closes too.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (mut switch, mut close) = (None, None);
        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, doc) in self.docs.iter().enumerate() {
                    let label = format!("{}{}", doc.name(), if doc.dirty { " •" } else { "" });
                    let mut tab = ui.selectable_label(i == self.active, label);
                    if let Some(p) = &doc.path {
                        tab = tab.on_hover_text(p.display().to_string());
                    }
                    if tab.clicked() {
                        switch = Some(i);
                    }
                    if tab.middle_clicked() {
                        close = Some(i);
                    }
                    if ui.small_button("×").on_hover_text(self.catalog.tr("Close Tab")).clicked() {
                        close = Some(i);
                    }
                    ui.add_space(6.0);
                }
            });
        });
        if let Some(i) = switch {
            self.switch_to(i);
        }
        if let Some(i) = close {
            self.close_tab(&ctx, i);
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let t = Rc::clone(&self.catalog);
        let (mut prefs_changed, mut rerender) = (false, false);
        let mut command = None;
        let mut close_tab = None;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t.tr("File"), |ui| {
                if ui.add(egui::Button::new(t.tr("New Tab")).shortcut_text(ctx.format_shortcut(&SHORTCUT_NEW_TAB))).clicked() {
                    self.new_tab();
                    ui.close();
                }
                if ui.add(egui::Button::new(t.tr("New Window")).shortcut_text(ctx.format_shortcut(&SHORTCUT_NEW_WINDOW))).clicked() {
                    crate::spawn_new_instance(None);
                    ui.close();
                }
                ui.separator();
                if ui.add(egui::Button::new(t.tr("Open…")).shortcut_text(ctx.format_shortcut(&SHORTCUT_OPEN))).clicked() {
                    self.open_dialog(self.prefs.open_in_new_window);
                    ui.close();
                }
                let other = if self.prefs.open_in_new_window { t.tr("Open in New Tab…") } else { t.tr("Open in New Window…") };
                if ui.button(other).clicked() {
                    self.open_dialog(!self.prefs.open_in_new_window);
                    ui.close();
                }
                let mut recent_pick = None;
                ui.add_enabled_ui(!self.prefs.recent_files.is_empty(), |ui| {
                    ui.menu_button(t.tr("Open Recent"), |ui| {
                        for path in &self.prefs.recent_files {
                            let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                            let exists = path.exists();
                            let item = ui.add_enabled(exists, egui::Button::new(name)).on_hover_text(path.display().to_string());
                            if item.clicked() {
                                recent_pick = Some(path.clone());
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button(t.tr("Clear Menu")).clicked() {
                            self.prefs.recent_files.clear();
                            prefs_changed = true;
                            ui.close();
                        }
                    });
                });
                if let Some(p) = recent_pick {
                    self.open_file(p, self.prefs.open_in_new_window);
                }
                if ui.add(egui::Button::new(t.tr("Close Tab")).shortcut_text(ctx.format_shortcut(&SHORTCUT_CLOSE_TAB))).clicked() {
                    close_tab = Some(self.active);
                    ui.close();
                }
                if ui.button(t.tr("Save")).clicked() {
                    self.save();
                    ui.close();
                }
                if ui.button(t.tr("Save As…")).clicked() {
                    self.save_as();
                    ui.close();
                }
                ui.separator();
                if ui.button(t.tr("Export HTML…")).clicked() {
                    self.export_html_dialog();
                    ui.close();
                }
                if ui.button(t.tr("Copy HTML")).clicked() {
                    self.copy_html(&ctx);
                    ui.close();
                }
                if ui.add(egui::Button::new(t.tr("Print / Save as PDF…")).shortcut_text(ctx.format_shortcut(&SHORTCUT_PRINT))).clicked() {
                    self.print_preview();
                    ui.close();
                }
                ui.separator();
                let sc = ctx.format_shortcut(&SHORTCUT_PREFS);
                if ui.add(egui::Button::new(t.tr("Preferences…")).shortcut_text(sc)).clicked() {
                    self.prefs_open = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(t.tr("Exit")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });
            ui.menu_button(t.tr("Format"), |ui| {
                for entry in command_table() {
                    let mut button = egui::Button::new(t.tr(entry.label));
                    if let Some(sc) = &entry.shortcut {
                        button = button.shortcut_text(ctx.format_shortcut(sc));
                    }
                    if ui.add(button).clicked() {
                        command = Some(entry.command);
                        ui.close();
                    }
                }
            });
            ui.menu_button(t.tr("View"), |ui| {
                for (label, steps, shortcut) in [
                    (t.tr("Make Text Bigger"), 1, SHORTCUT_TEXT_BIGGER),
                    (t.tr("Make Text Smaller"), -1, SHORTCUT_TEXT_SMALLER),
                    (t.tr("Normal Size"), 0, SHORTCUT_TEXT_NORMAL),
                ] {
                    let button = egui::Button::new(label).shortcut_text(ctx.format_shortcut(&shortcut));
                    if ui.add(button).clicked() {
                        self.resize_text(steps);
                        ui.close();
                    }
                }
            });
            ui.menu_button(t.tr("Editor"), |ui| {
                let p = &mut self.prefs;
                for (label, flag) in [
                    (t.tr("Auto-complete matching characters"), &mut p.editor_complete_matching_characters),
                    (t.tr("Convert tabs to spaces"), &mut p.editor_convert_tabs),
                    (t.tr("Continue lists and quotes on Enter"), &mut p.editor_insert_prefix_in_block),
                    (t.tr("Auto-increment numbered lists"), &mut p.editor_auto_increment_numbered_lists),
                ] {
                    prefs_changed |= ui.checkbox(flag, label).changed();
                }
                ui.separator();
                ui.label(t.tr("Unordered list marker"));
                for (label, m) in [
                    ("* asterisk", UnorderedListMarker::Asterisk),
                    ("+ plus", UnorderedListMarker::PlusSign),
                    ("- minus", UnorderedListMarker::MinusSign),
                ] {
                    if ui.radio(p.editor_unordered_list_marker == m, label).clicked() {
                        p.editor_unordered_list_marker = m;
                        prefs_changed = true;
                    }
                }
                ui.separator();
                ui.menu_button(t.tr("Theme"), |ui| {
                    for name in &self.theme_names {
                        if ui.radio(self.prefs.editor_style_name == *name, name).clicked() {
                            self.prefs.editor_style_name = name.clone();
                            self.theme = load_theme(name);
                            prefs_changed = true;
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button(t.tr("Markdown"), |ui| {
                let p = &mut self.prefs;
                for (label, flag) in [
                    (t.tr("Tables"), &mut p.extension_tables),
                    (t.tr("Autolink"), &mut p.extension_autolink),
                    (t.tr("Strikethrough"), &mut p.extension_strikethrough),
                    (t.tr("Underline"), &mut p.extension_underline),
                    (t.tr("Superscript"), &mut p.extension_superscript),
                    (t.tr("Highlight"), &mut p.extension_highlight),
                    (t.tr("Footnotes"), &mut p.extension_footnotes),
                    (t.tr("SmartyPants"), &mut p.extension_smarty_pants),
                ] {
                    rerender |= ui.checkbox(flag, label).changed();
                }
            });
            ui.menu_button(t.tr("Rendering"), |ui| {
                let p = &mut self.prefs;
                for (label, flag) in [
                    (t.tr("Task lists"), &mut p.html_task_list),
                    (t.tr("Hard wrap"), &mut p.html_hard_wrap),
                    (t.tr("Math (MathJax)"), &mut p.html_math_jax),
                    (t.tr("Detect front matter"), &mut p.html_detect_front_matter),
                    (t.tr("Table of contents ([TOC])"), &mut p.html_renders_toc),
                    (t.tr("Code line numbers"), &mut p.html_line_numbers),
                    (t.tr("Syntax highlighting"), &mut p.html_syntax_highlighting),
                    (t.tr("Mermaid"), &mut p.html_mermaid),
                    (t.tr("Graphviz"), &mut p.html_graphviz),
                ] {
                    rerender |= ui.checkbox(flag, label).changed();
                }
            });
            ui.menu_button(t.tr("Style"), |ui| {
                for s in &self.styles {
                    if ui.radio(self.prefs.html_style_name == *s, s).clicked() {
                        self.prefs.html_style_name = s.clone();
                        rerender = true;
                        ui.close();
                    }
                }
            });
            ui.menu_button(t.tr("Help"), |ui| {
                if ui.button(t.tr("About MacDown-rs")).clicked() {
                    self.about_open = true;
                    ui.close();
                }
                if ui.button(t.tr("MacDown on GitHub")).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(MACDOWN_URL));
                    ui.close();
                }
            });
        });
        if let Some(cmd) = command {
            self.run_command(&ctx, cmd);
        }
        if let Some(i) = close_tab {
            self.close_tab(&ctx, i);
        }
        if rerender {
            self.render_at = Some(Instant::now());
        }
        if prefs_changed || rerender {
            self.save_prefs();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Cmd+Q bypasses the window; macOS asks us via the app delegate.
        #[cfg(target_os = "macos")]
        {
            crate::macos_open::set_dirty(self.docs.iter().any(|d| d.dirty));
            if crate::macos_open::take_quit_request() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        // Window close button, File > Exit and the OS quit all arrive here.
        if self.docs.iter().any(|d| d.dirty) && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.confirm_close_window() {
                for d in &mut self.docs {
                    d.dirty = false;
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.poll_requests(&ctx);
        self.apply_goto(&ctx);

        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_OPEN)) {
            self.open_dialog(self.prefs.open_in_new_window);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_NEW_WINDOW)) {
            crate::spawn_new_instance(None);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_NEW_TAB)) {
            self.new_tab();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_CLOSE_TAB)) {
            self.close_tab(&ctx, self.active);
        }
        let n = self.docs.len();
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_PREV_TAB)) {
            self.switch_to((self.active + n - 1) % n);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_NEXT_TAB)) {
            self.switch_to((self.active + 1) % n);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_PRINT)) {
            self.print_preview();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_PREFS)) {
            self.prefs_open = true;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_SAVE)) {
            self.save();
        }
        // Must precede the Format shortcuts, which also match with Alt held.
        for (shortcut, steps) in [(SHORTCUT_TEXT_BIGGER, 1), (SHORTCUT_TEXT_SMALLER, -1), (SHORTCUT_TEXT_NORMAL, 0)] {
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                self.resize_text(steps);
            }
        }
        for entry in command_table() {
            if let Some(sc) = &entry.shortcut
                && ctx.input_mut(|i| i.consume_shortcut(sc))
            {
                self.run_command(&ctx, entry.command);
            }
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        if self.docs.len() > 1 {
            egui::Panel::top("tabs").show(ui, |ui| self.tab_bar(ui));
        }

        if let Some(r) = self.preview.take_report() {
            self.report = Some(r);
            self.sent_scroll = None;
        }
        let counts = self.count_label();

        if !self.status.is_empty() || self.preview.error().is_some() || counts.is_some() {
            egui::Panel::bottom("status").show(ui, |ui| {
                if let Some(c) = &counts {
                    ui.label(c);
                }
                if let Some(e) = self.preview.error() {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Preview unavailable: {e}"));
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
            });
        }

        let half = ui.available_width() / 2.0;
        let editor_panel =
            if self.prefs.editor_on_right { egui::Panel::right("editor") } else { egui::Panel::left("editor") };
        editor_panel.resizable(true).default_size(half).show(ui, |ui| {
            editor::apply_theme_visuals(ui, &self.theme);
            let keys_changed = editor::intercept_events(&ctx, editor_id(self.docs[self.active].id), &mut self.docs[self.active].text, &self.prefs);

            let text_scale = self.text_scale() as f32;
            let base_size = self.prefs.editor_base_font.size as f32;
            let line_spacing = self.prefs.editor_line_spacing as f32;
            let bold_ok = self.bold_available;
            let vinset = self.prefs.editor_vertical_inset as f32;
            let mut hinset = self.prefs.editor_horizontal_inset as f32;
            if self.prefs.editor_width_limited {
                // Centre a column of at most the maximum width.
                hinset = hinset.max((ui.available_width() - self.prefs.editor_maximum_width as f32) / 2.0);
            }
            let past_end = self.prefs.editor_scrolls_past_end.then(|| ui.available_height() / 2.0);
            let theme_name = self.prefs.editor_style_name.clone();
            let (theme, cache) = (&self.theme, &mut self.highlight);
            let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                let text = buf.as_str();
                let segs = cache.segments(text, theme, &theme_name);
                ui.painter().layout_job(editor::layout_job(text, segs, theme, base_size, text_scale, line_spacing, wrap, bold_ok))
            };

            let doc_id = self.docs[self.active].id;
            let mut typed = false;
            let mut header_ys = Vec::new();
            let area = egui::ScrollArea::both().id_salt(doc_id).auto_shrink(false).show(ui, |ui| {
                let origin_y = ui.min_rect().min.y;
                ui.add_space(vinset);
                let margin = egui::Margin { left: hinset as i8, right: hinset as i8, top: 0, bottom: 0 };
                egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                    let id = editor_id(doc_id);
                    let editor = egui::TextEdit::multiline(&mut self.docs[self.active].text)
                        .id(id)
                        .layouter(&mut layouter)
                        .desired_width(f32::INFINITY)
                        .desired_rows(40)
                        .lock_focus(true)
                        .frame(egui::Frame::NONE);
                    let out = editor.show(ui);
                    typed = out.response.changed();
                    // Galley-local y -> scroll-content y (accounts for the top inset).
                    let shift = out.galley_pos.y - origin_y;
                    header_ys = scrollsync::editor_header_ys(&out.galley, &self.docs[self.active].anchors)
                        .into_iter()
                        .map(|y| y + shift)
                        .collect();
                });
                if let Some(h) = past_end {
                    ui.add_space(h);
                }
            });
            if typed || keys_changed {
                self.text_changed();
            }
            self.sync_scroll(header_ys, area.content_size.y, area.inner_rect.height(), area.state.clamped_offset().y);
        });

        let mut preview_rect = egui::Rect::NOTHING;
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            preview_rect = rect;
            self.preview.layout(&ctx, frame, rect);
        });

        // Debounced render, then push to the webview.
        if let Some(at) = self.render_at {
            let now = Instant::now();
            if now >= at {
                self.render_at = None;
                self.render();
            } else {
                ctx.request_repaint_after(at - now);
            }
        }
        self.prefs_window(&ctx);
        self.about_window(&ctx);
        let covered = ctx.any_popup_open() && menu_overlaps(&ctx, preview_rect);
        self.preview.set_visible(!covered && !self.prefs_open && !self.about_open);
        self.preview.set_zoom(self.text_scale());
        self.preview.sync();

        let title = self.window_title();
        if title != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_is_standalone() {
        let mut app = App::new(Vec::new(), std::sync::mpsc::channel().1);
        app.prefs = Preferences::default();
        app.prefs.html_task_list = true;
        app.docs[app.active].text = "# Hi\n\n- [x] done\n".into();
        let html = app.export_html();
        assert!(html.contains("<style"), "styles inlined");
        assert!(html.contains("<h1"), "body rendered");
        assert!(!html.contains("macdown://") && !html.contains("macdown.localhost"), "no app-protocol URLs");
    }

    #[test]
    fn every_bundled_locale_loads() {
        let mut n = 0;
        for p in Resources::iter().filter(|p| p.starts_with("locales/")) {
            let f = Resources::get(&p).unwrap();
            let c = Catalog::from_json(std::str::from_utf8(&f.data).unwrap());
            assert!(c.is_some(), "{p} should parse");
            n += 1;
        }
        assert!(n >= 15, "expected the generated locales, found {n}");
    }

    #[test]
    fn french_translates_known_labels() {
        let f = Resources::get("locales/fr.json").unwrap();
        let c = Catalog::from_json(std::str::from_utf8(&f.data).unwrap()).unwrap();
        assert_eq!(c.tr("Save As…"), "Enregistrer sous…");
        assert_eq!(c.count(Counted::Words, 2), "2 mots");
    }

    #[test]
    fn highlighting_embeds_prism_for_used_languages_only() {
        let mut app = App::new(Vec::new(), std::sync::mpsc::channel().1);
        app.prefs = Preferences::default();
        app.prefs.html_syntax_highlighting = true;
        app.docs[app.active].text = "```cpp\nint x;\n```\n".into();
        let html = app.export_html();
        assert!(html.contains("alignas"), "cpp grammar");
        assert!(html.contains("Prism.languages.c=Prism.languages.extend"), "cpp depends on c");
        assert!(!html.contains("Prism.languages.rust"), "unused languages are not loaded");
        assert!(!html.contains("macdown://"));
    }

    #[test]
    fn highlighting_off_loads_no_prism() {
        let mut app = App::new(Vec::new(), std::sync::mpsc::channel().1);
        app.prefs = Preferences::default();
        app.prefs.html_syntax_highlighting = false;
        app.docs[app.active].text = "```cpp\nint x;\n```\n".into();
        assert!(!app.export_html().contains("Prism.languages"));
    }

    fn app_with(text: &str, dirty: bool, path: Option<PathBuf>) -> App {
        let mut app = App::new(Vec::new(), std::sync::mpsc::channel().1);
        app.prefs = Preferences::default();
        app.prefs_path = None; // never touch the real preferences file
        app.docs[app.active].text = text.into();
        app.docs[app.active].dirty = dirty;
        app.docs[app.active].path = path;
        app
    }

    #[test]
    fn clean_document_never_asks() {
        let mut app = app_with("x", false, None);
        assert!(app.confirm_discard_with(|_| panic!("must not ask")));
    }

    #[test]
    fn cancel_keeps_the_document_and_discard_allows_closing() {
        let mut app = app_with("x", true, Some("/tmp/a.md".into()));
        assert!(!app.confirm_discard_with(|name| {
            assert_eq!(name, "a.md");
            SaveChoice::Cancel
        }));
        assert!(app.docs[app.active].dirty);
        assert!(app.confirm_discard_with(|_| SaveChoice::Discard));
    }

    #[test]
    fn save_writes_the_file_then_allows_closing() {
        let path = std::env::temp_dir().join(format!("macdown-rs-save-test-{}.md", std::process::id()));
        let mut app = app_with("hello", true, Some(path.clone()));
        assert!(app.confirm_discard_with(|_| SaveChoice::Save));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        assert!(!app.docs[app.active].dirty);
        let _ = std::fs::remove_file(&path);
    }

    fn temp_md(name: &str, text: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("macdown-rs-tab-{}-{name}.md", std::process::id()));
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn files_open_in_tabs_and_reopening_switches() {
        let (a, b) = (temp_md("a", "A"), temp_md("b", "B"));
        let mut app = app_with("", false, None);
        app.open_in_tab(a.clone());
        assert_eq!(app.docs.len(), 1, "the untouched start-up tab is reused");
        app.open_in_tab(b.clone());
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.docs[app.active].text, "B");
        app.open_in_tab(a.clone());
        assert_eq!(app.docs.len(), 2, "already open: just switch");
        assert_eq!(app.docs[app.active].text, "A");
        let _ = (std::fs::remove_file(a), std::fs::remove_file(b));
    }

    #[test]
    fn closing_tabs_keeps_a_neighbour_and_the_last_one_closes_the_window() {
        let (a, b) = (temp_md("c", "A"), temp_md("d", "B"));
        let mut app = app_with("", false, None);
        app.open_in_tab(a.clone());
        app.open_in_tab(b.clone());
        let ctx = egui::Context::default();
        assert!(app.close_tab(&ctx, 1));
        assert_eq!((app.docs.len(), app.docs[app.active].text.as_str()), (1, "A"));
        assert!(app.close_tab(&ctx, 0));
        assert_eq!(app.docs.len(), 1, "the last tab stays; the window is told to close");
        let _ = (std::fs::remove_file(a), std::fs::remove_file(b));
    }

    #[test]
    fn a_dirty_tab_is_not_replaced_by_opening() {
        let a = temp_md("e", "A");
        let mut app = app_with("typed", true, None);
        app.open_in_tab(a.clone());
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.docs[0].text, "typed");
        let _ = std::fs::remove_file(a);
    }

    #[test]
    fn text_size_steps_clamps_and_resets() {
        let mut app = app_with("", false, None);
        app.resize_text(1);
        app.resize_text(1);
        assert_eq!(app.text_scale(), 1.2);
        app.resize_text(-1);
        app.resize_text(-1);
        assert_eq!(app.text_scale(), 1.0);
        for _ in 0..40 {
            app.resize_text(1);
        }
        assert_eq!(app.text_scale(), 3.0);
        app.resize_text(0);
        assert_eq!(app.text_scale(), 1.0);
    }

    #[test]
    fn only_a_menu_over_the_preview_counts_as_covering_it() {
        let ctx = egui::Context::default();
        let preview = egui::Rect::from_min_max(egui::pos2(400.0, 50.0), egui::pos2(800.0, 600.0));
        let menu_at = |x: f32| {
            // Two passes: an area's size is only known after its first.
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    egui::Area::new(Id::unique("menu"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(x, 60.0))
                        .show(ui.ctx(), |ui| ui.allocate_space(egui::vec2(150.0, 100.0)));
                });
                out.textures_delta.clear(); // nothing is painted here
            }
            menu_overlaps(&ctx, preview)
        };
        assert!(!menu_at(10.0), "a menu over the editor leaves the preview shown");
        assert!(menu_at(350.0), "a menu reaching the preview hides it");
    }
}
