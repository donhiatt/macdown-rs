//! Live preview: a system webview (wry) embedded as a child of the egui
//! window, fed through a custom `macdown://` protocol.
//!
//! Why a protocol instead of `load_html` + `file://`: webviews refuse to load
//! `file://` subresources from an about:blank/data origin, and a protocol
//! lets us serve embedded app resources and the document's own images from
//! one origin.
//!
//! URL layout (see [`origin`]):
//! * `/preview.html`  – the current page
//! * `/res/<path>`    – embedded app resources (styles, scripts)
//! * anything else    – files next to the open document (relative images,
//!   links), confined to the document's directory.

use eframe::egui;
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use wry::{
    NewWindowResponse, Rect, WebView, WebViewBuilder,
    dpi::{LogicalPosition, LogicalSize},
    http::{Request, Response},
};

#[derive(RustEmbed)]
#[folder = "../../resources/"]
pub struct Resources;

const SCHEME: &str = "macdown";

/// Origin that pages and assets are served from. WebView2 maps custom
/// schemes to `http://<scheme>.localhost`; WebKit keeps `<scheme>://localhost`.
pub fn origin() -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.localhost")
    } else {
        format!("{SCHEME}://localhost")
    }
}

/// URL of an embedded resource, e.g. `res_url("Styles/GitHub2.css")`.
pub fn res_url(path: &str) -> String {
    use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
    const SET: &AsciiSet = &CONTROLS.add(b' ').add(b'(').add(b')').add(b'#').add(b'?').add(b'%');
    let encoded: Vec<_> = path.split('/').map(|s| utf8_percent_encode(s, SET).to_string()).collect();
    format!("{}/res/{}", origin(), encoded.join("/"))
}

/// Layout and text statistics reported by the page (see `preview.js`).
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct Report {
    pub headers: Vec<f32>,
    pub content_height: f32,
    pub visible_height: f32,
    pub words: usize,
    pub characters: usize,
    pub characters_no_spaces: usize,
}

impl Report {
    fn parse(json: &str) -> Option<Self> {
        let mut r: Report = serde_json::from_str(json).ok()?;
        // Never trust the page with NaN/inf; they would poison scroll math.
        r.headers.retain(|y| y.is_finite());
        if !r.content_height.is_finite() || !r.visible_height.is_finite() {
            return None;
        }
        Some(r)
    }
}

#[derive(Default)]
struct Shared {
    page: String,
    doc_dir: Option<PathBuf>,
}

/// What the webview should currently show.
struct Content {
    /// Identity of everything outside the body (styles, scripts). A change
    /// forces a full page load; otherwise only the body is swapped in place,
    /// which keeps scroll position and avoids flicker.
    shell_key: String,
    body_html: String,
}

pub struct Preview {
    webview: Option<WebView>,
    shared: Arc<Mutex<Shared>>,
    wanted: Option<Content>,
    loaded_key: Option<String>,
    generation: u64,
    bounds: Option<Rect>,
    visible: bool,
    zoom: f64,
    error: Option<String>,
    inbox: Arc<Mutex<Option<Report>>>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            webview: None,
            shared: Arc::default(),
            wanted: None,
            loaded_key: None,
            generation: 0,
            bounds: None,
            visible: true,
            zoom: 1.0,
            error: None,
            inbox: Arc::default(),
        }
    }
}

impl Preview {
    /// Records the latest rendered page. Applied on the next [`Self::sync`].
    pub fn set_content(
        &mut self,
        page_html: String,
        body_html: String,
        shell_key: String,
        doc_dir: Option<PathBuf>,
    ) {
        {
            let mut s = self.shared.lock().unwrap();
            s.page = page_html;
            s.doc_dir = doc_dir;
        }
        self.wanted = Some(Content { shell_key, body_html });
    }

    /// Places the webview over `rect` (egui points = logical pixels),
    /// creating it on first use. `frame` supplies the parent window handle.
    pub fn layout(&mut self, ctx: &egui::Context, frame: &eframe::Frame, rect: egui::Rect) {
        let bounds = Rect {
            position: LogicalPosition::new(rect.min.x as f64, rect.min.y as f64).into(),
            size: LogicalSize::new(rect.width().max(1.0) as f64, rect.height().max(1.0) as f64).into(),
        };
        if self.webview.is_none() && self.error.is_none() {
            match self.create(ctx, frame, bounds) {
                Ok(wv) => {
                    let _ = wv.zoom(self.zoom);
                    self.webview = Some(wv);
                    self.loaded_key = None;
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        } else if let Some(wv) = &self.webview {
            let changed = self.bounds.as_ref().is_none_or(|b| !same_rect(b, &bounds));
            if changed {
                let _ = wv.set_bounds(bounds);
            }
        }
        self.bounds = Some(bounds);
    }

    /// Scales the page's contents; its reports stay in CSS pixels.
    pub fn set_zoom(&mut self, zoom: f64) {
        if zoom != self.zoom {
            if let Some(wv) = &self.webview {
                let _ = wv.zoom(zoom);
            }
            self.zoom = zoom;
        }
    }

    /// egui popups draw below the native webview; hide it while one is open.
    pub fn set_visible(&mut self, visible: bool) {
        if visible != self.visible {
            if let Some(wv) = &self.webview {
                let _ = wv.set_visible(visible);
            }
            self.visible = visible;
        }
    }

    /// Pushes pending content to the webview.
    pub fn sync(&mut self) {
        // WebKitGTK is driven by the GTK main loop, which eframe doesn't run.
        #[cfg(target_os = "linux")]
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        let (Some(wv), Some(wanted)) = (&self.webview, &self.wanted) else { return };
        if self.loaded_key.as_deref() != Some(wanted.shell_key.as_str()) {
            self.generation += 1;
            let url = format!("{}/preview.html?v={}", origin(), self.generation);
            if wv.load_url(&url).is_ok() {
                self.loaded_key = Some(wanted.shell_key.clone());
                self.wanted = None;
            }
        } else {
            let body = serde_json::to_string(&wanted.body_html).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                "(function(){{var e=document.getElementById('md-body');if(!e)return;\
                 e.innerHTML={body};\
                 if(window.Prism&&Prism.highlightAllUnder)Prism.highlightAllUnder(e);\
                 if(window.MathJax&&MathJax.Hub)MathJax.Hub.Queue(['Typeset',MathJax.Hub,e]);\
                 if(window.__md)__md.report();}})();"
            );
            if wv.evaluate_script(&js).is_ok() {
                self.wanted = None;
            }
        }
    }

    /// Creation failure message, if the platform webview couldn't start.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Latest layout/count report from the page, if a new one arrived.
    pub fn take_report(&mut self) -> Option<Report> {
        self.inbox.lock().unwrap().take()
    }

    /// Shows the platform print dialog (which can save a PDF).
    pub fn print(&self) -> Result<(), String> {
        match &self.webview {
            Some(wv) => wv.print().map_err(|e| e.to_string()),
            None => Err("preview not ready".into()),
        }
    }

    pub fn scroll_to(&self, y: f32) {
        if let Some(wv) = &self.webview {
            let _ = wv.evaluate_script(&format!("window.__md&&__md.scrollTo({})", y.round()));
        }
    }

    fn create(&self, ctx: &egui::Context, frame: &eframe::Frame, bounds: Rect) -> wry::Result<WebView> {
        let shared = Arc::clone(&self.shared);
        let inbox = Arc::clone(&self.inbox);
        let ctx = ctx.clone();
        WebViewBuilder::new()
            .with_initialization_script(include_str!("preview.js"))
            .with_ipc_handler(move |req| {
                if std::env::var_os("MACDOWN_LOG_REQUESTS").is_some() {
                    eprintln!("[preview] ipc {}", req.body().chars().take(200).collect::<String>());
                }
                if let Some(r) = Report::parse(req.body()) {
                    *inbox.lock().unwrap() = Some(r);
                    ctx.request_repaint();
                }
            })
            .with_custom_protocol(SCHEME.into(), move |_id, req| respond(&shared, req))
            .with_url(format!("{}/preview.html?v=0", origin()))
            .with_bounds(bounds)
            .with_navigation_handler(|url| {
                if url.starts_with(&origin()) || url == "about:blank" {
                    true
                } else {
                    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
                        let _ = open::that(&url);
                    }
                    false
                }
            })
            .with_new_window_req_handler(|url, _| {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let _ = open::that(&url);
                }
                NewWindowResponse::Deny
            })
            .build_as_child(frame)
    }
}

fn same_rect(a: &Rect, b: &Rect) -> bool {
    let key = |r: &Rect| {
        let p = r.position.to_logical::<f64>(1.0);
        let s = r.size.to_logical::<f64>(1.0);
        (p.x, p.y, s.width, s.height)
    };
    key(a) == key(b)
}

fn respond(shared: &Mutex<Shared>, req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = percent_encoding::percent_decode_str(req.uri().path())
        .decode_utf8_lossy()
        .into_owned();

    let log = std::env::var_os("MACDOWN_LOG_REQUESTS").is_some();

    let (status, mime, body): (u16, String, Cow<'static, [u8]>) = if path == "/preview.html" {
        let page = shared.lock().unwrap().page.clone();
        (200, "text/html; charset=utf-8".into(), Cow::Owned(page.into_bytes()))
    } else if let Some(rest) = path.strip_prefix("/res/") {
        match Resources::get(rest) {
            Some(f) => (200, mime_for(rest), f.data),
            None => not_found(),
        }
    } else {
        let dir = shared.lock().unwrap().doc_dir.clone();
        match dir.and_then(|d| read_within(&d, &path)) {
            Some(bytes) => (200, mime_for(&path), Cow::Owned(bytes)),
            None => not_found(),
        }
    };
    if log {
        eprintln!("[preview] {status} {path} ({} bytes)", body.len());
    }
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .body(body)
        .expect("static response parts are valid")
}

fn not_found() -> (u16, String, Cow<'static, [u8]>) {
    (404, "text/plain".into(), Cow::Borrowed(b"not found"))
}

fn mime_for(path: &str) -> String {
    mime_guess::from_path(path).first_or_octet_stream().essence_str().to_owned()
}

/// Reads `url_path` (e.g. `/img/a.png`) from inside `dir`. Refuses anything
/// that would escape it, so a document can't read arbitrary files via the
/// preview (symlinks are resolved before the check).
fn read_within(dir: &Path, url_path: &str) -> Option<Vec<u8>> {
    let rel = Path::new(url_path.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let root = dir.canonicalize().ok()?;
    let full = root.join(rel).canonicalize().ok()?;
    full.starts_with(&root).then(|| std::fs::read(full).ok()).flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn report_parses_and_rejects_garbage() {
        let ok = r#"{"headers":[1.5,20],"content_height":900,"visible_height":400,"words":3,"characters":10,"characters_no_spaces":8}"#;
        let r = super::Report::parse(ok).unwrap();
        assert_eq!((r.headers.len(), r.words), (2, 3));
        assert!(super::Report::parse("{}").is_none());
        assert!(super::Report::parse("nope").is_none());
    }

    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("macdown-rs-app-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("img")).unwrap();
        d
    }

    #[test]
    fn serves_files_inside_the_document_dir() {
        let d = tempdir("inside");
        std::fs::write(d.join("img/a.png"), b"PNG").unwrap();
        assert_eq!(read_within(&d, "/img/a.png").as_deref(), Some(&b"PNG"[..]));
        assert_eq!(read_within(&d, "/img/missing.png"), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn refuses_to_escape_the_document_dir() {
        let d = tempdir("escape");
        let secret = d.parent().unwrap().join(format!("secret-{}.txt", std::process::id()));
        std::fs::write(&secret, b"secret").unwrap();
        let name = secret.file_name().unwrap().to_str().unwrap();
        assert_eq!(read_within(&d, &format!("/../{name}")), None);
        assert_eq!(read_within(&d, "//etc/passwd"), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, d.join("link.txt")).unwrap();
            assert_eq!(read_within(&d, "/link.txt"), None, "symlink out of the dir");
        }
        std::fs::remove_file(secret).unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn resource_urls_are_encoded() {
        assert_eq!(
            res_url("Styles/Solarized (Dark).css"),
            format!("{}/res/Styles/Solarized%20%28Dark%29.css", origin())
        );
    }

    #[test]
    fn embedded_resources_exist() {
        assert!(Resources::get("Styles/GitHub2.css").is_some());
        assert!(Resources::get("Templates/Default.handlebars").is_some());
        assert!(Resources::get("Extensions/tasklist.js").is_some());
    }
}
