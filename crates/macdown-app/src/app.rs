use crate::preview::{Preview, Resources, res_url};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use macdown_core::{
    Asset, AssetKind, AssetOption, AssetSource,
    asset::{TYPE_CSS, TYPE_JAVASCRIPT, TYPE_MATHJAX_CONFIG},
    page::{DEFAULT_TEMPLATE, render_page},
    prefs::Preferences,
    render::{LanguageMap, render_markdown},
    text::title_string,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const RENDER_DEBOUNCE: Duration = Duration::from_millis(150);
const MATHJAX_CDN: &str =
    "https://cdnjs.cloudflare.com/ajax/libs/mathjax/2.7.3/MathJax.js?config=TeX-AMS-MML_HTMLorMML";
const SHORTCUT_OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SHORTCUT_SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);

pub struct App {
    prefs: Preferences,
    prefs_path: Option<PathBuf>,
    text: String,
    path: Option<PathBuf>,
    dirty: bool,
    preview: Preview,
    render_at: Option<Instant>,
    styles: Vec<String>,
    languages: LanguageMap,
    status: String,
    shown_title: String,
}

impl App {
    pub fn new(open: Option<PathBuf>) -> Self {
        let prefs_path = directories::ProjectDirs::from("app", "MacDown", "MacDown")
            .map(|d| d.config_dir().join("preferences.json"));
        let (prefs, status) = match prefs_path.as_deref().map(Preferences::load) {
            Some(Ok(p)) => (p, String::new()),
            Some(Err(e)) => (Preferences::default(), format!("Couldn't read preferences: {e}")),
            None => (Preferences::default(), String::new()),
        };

        let mut styles: Vec<String> = Resources::iter()
            .filter_map(|p| p.strip_prefix("Styles/")?.strip_suffix(".css").map(str::to_owned))
            .collect();
        styles.sort();

        let languages = Resources::get("syntax_highlighting.json")
            .and_then(|f| LanguageMap::from_aliases_json(std::str::from_utf8(&f.data).ok()?).ok())
            .unwrap_or_default();

        let mut app = Self {
            prefs,
            prefs_path,
            text: String::new(),
            path: None,
            dirty: false,
            preview: Preview::default(),
            render_at: Some(Instant::now()),
            styles,
            languages,
            status,
            shown_title: String::new(),
        };
        match open {
            Some(p) => app.open_path(p),
            None => {
                app.text = Resources::get("help.md")
                    .and_then(|f| String::from_utf8(f.data.into_owned()).ok())
                    .unwrap_or_default();
            }
        }
        app
    }

    fn open_path(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(t) => {
                self.text = t;
                self.path = Some(path);
                self.dirty = false;
                self.status.clear();
                self.render_at = Some(Instant::now());
            }
            Err(e) => self.status = format!("Couldn't open {}: {e}", path.display()),
        }
    }

    fn save_to(&mut self, path: PathBuf) {
        match std::fs::write(&path, &self.text) {
            Ok(()) => {
                self.path = Some(path);
                self.dirty = false;
                self.status.clear();
                self.render_at = Some(Instant::now()); // doc dir may have changed
            }
            Err(e) => self.status = format!("Couldn't save {}: {e}", path.display()),
        }
    }

    fn save(&mut self) {
        match self.path.clone() {
            Some(p) => self.save_to(p),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) {
        let mut dlg = rfd::FileDialog::new().add_filter("Markdown", &["md", "markdown", "txt"]);
        if let Some(dir) = self.path.as_deref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.set_file_name("Untitled.md").save_file() {
            self.save_to(p);
        }
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "txt"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    fn save_prefs(&mut self) {
        if let Some(path) = &self.prefs_path
            && let Err(e) = self.prefs.save(path)
        {
            self.status = format!("Couldn't save preferences: {e}");
        }
    }

    /// Stylesheets and scripts for the page, per the current preferences.
    fn assets(&self) -> (Vec<Asset>, Vec<Asset>) {
        let css = |p: &str| Asset::new(AssetKind::StyleSheet, Some(AssetSource::Remote(res_url(p))), Some(TYPE_CSS));
        let js = |p: &str| Asset::new(AssetKind::Script, Some(AssetSource::Remote(res_url(p))), Some(TYPE_JAVASCRIPT));
        let p = &self.prefs;
        let (mut styles, mut scripts) = (Vec::new(), Vec::new());

        styles.push(css(&format!("Styles/{}.css", p.html_style_name)));
        if p.html_task_list {
            scripts.push(js("Extensions/tasklist.js"));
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

    fn render(&mut self) {
        let out = render_markdown(&self.text, &self.prefs.render_options(), &self.languages);
        let (styles, scripts) = self.assets();

        let tags = |a: &[Asset]| -> String {
            a.iter().filter_map(|a| a.html(AssetOption::FullLink)).collect::<Vec<_>>().join("\n")
        };
        let shell_key = format!("{}|{}", tags(&styles), tags(&scripts));

        let title = title_string(&self.text).unwrap_or_default();
        let body = format!("<div id=\"md-body\">{}</div>", out.html);
        let page = render_page(
            DEFAULT_TEMPLATE, &title, &body, &styles, AssetOption::FullLink, &scripts, AssetOption::FullLink,
        )
        .unwrap_or_else(|e| format!("<pre>Template error: {e}</pre>"));

        let doc_dir = self.path.as_deref().and_then(|p| p.parent()).map(PathBuf::from);
        self.preview.set_content(page, out.html, shell_key, doc_dir);
    }

    fn window_title(&self) -> String {
        let name = self
            .path
            .as_deref()
            .and_then(|p| p.file_name())
            .map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
        format!("{name}{} — MacDown", if self.dirty { " •" } else { "" })
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut prefs_changed = false;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Open…").clicked() {
                    self.open_dialog();
                    ui.close();
                }
                if ui.button("Save").clicked() {
                    self.save();
                    ui.close();
                }
                if ui.button("Save As…").clicked() {
                    self.save_as();
                    ui.close();
                }
            });
            ui.menu_button("Markdown", |ui| {
                let p = &mut self.prefs;
                for (label, flag) in [
                    ("Tables", &mut p.extension_tables),
                    ("Autolink", &mut p.extension_autolink),
                    ("Strikethrough", &mut p.extension_strikethrough),
                    ("Underline", &mut p.extension_underline),
                    ("Superscript", &mut p.extension_superscript),
                    ("Highlight", &mut p.extension_highlight),
                    ("Footnotes", &mut p.extension_footnotes),
                    ("SmartyPants", &mut p.extension_smarty_pants),
                ] {
                    prefs_changed |= ui.checkbox(flag, label).changed();
                }
            });
            ui.menu_button("Rendering", |ui| {
                let p = &mut self.prefs;
                for (label, flag) in [
                    ("Task lists", &mut p.html_task_list),
                    ("Hard wrap", &mut p.html_hard_wrap),
                    ("Math (MathJax)", &mut p.html_math_jax),
                    ("Detect front matter", &mut p.html_detect_front_matter),
                    ("Table of contents ([TOC])", &mut p.html_renders_toc),
                    ("Code line numbers", &mut p.html_line_numbers),
                    ("Syntax highlighting", &mut p.html_syntax_highlighting),
                    ("Mermaid", &mut p.html_mermaid),
                    ("Graphviz", &mut p.html_graphviz),
                ] {
                    prefs_changed |= ui.checkbox(flag, label).changed();
                }
            });
            ui.menu_button("Style", |ui| {
                for s in &self.styles {
                    if ui.radio(self.prefs.html_style_name == *s, s).clicked() {
                        self.prefs.html_style_name = s.clone();
                        prefs_changed = true;
                        ui.close();
                    }
                }
            });
        });
        if prefs_changed {
            self.save_prefs();
            self.render_at = Some(Instant::now());
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_OPEN)) {
            self.open_dialog();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT_SAVE)) {
            self.save();
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));

        if !self.status.is_empty() || self.preview.error().is_some() {
            egui::Panel::bottom("status").show(ui, |ui| {
                if let Some(e) = self.preview.error() {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Preview unavailable: {e}"));
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
            });
        }

        let half = ui.available_width() / 2.0;
        egui::Panel::left("editor").resizable(true).default_size(half).show(ui, |ui| {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                let editor = egui::TextEdit::multiline(&mut self.text)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(40)
                    .lock_focus(true)
                    .frame(egui::Frame::NONE);
                if ui.add_sized(ui.available_size(), editor).changed() {
                    self.dirty = true;
                    self.render_at = Some(Instant::now() + RENDER_DEBOUNCE);
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.preview.layout(frame, rect);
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
        self.preview.set_visible(!ctx.any_popup_open());
        self.preview.sync();

        let title = self.window_title();
        if title != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }
    }
}
