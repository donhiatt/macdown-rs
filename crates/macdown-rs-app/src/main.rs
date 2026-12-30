mod app;
mod editor;
mod instance;
#[cfg(target_os = "macos")]
mod macos_open;
mod prefs_ui;
mod preview;
mod scrollsync;

use macdown_core::openreq::OpenRequest;

/// Starts another process with its own window, for `req` or empty.
pub fn spawn_new_instance(req: Option<&OpenRequest>) {
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        cmd.env(instance::NEW_INSTANCE_ENV, "1");
        if let Some(req) = req {
            cmd.arg(&req.path);
        }
        let _ = cmd.spawn();
    }
}

/// Linux: wry's child webview only works on X11 and needs GTK initialised.
/// Under Wayland we ask winit for XWayland by hiding the Wayland socket.
#[cfg(target_os = "linux")]
fn prepare_platform() {
    if std::env::var_os("DISPLAY").is_some() {
        // SAFETY: called first thing in main, before any other thread exists.
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
    }
    if let Err(e) = gtk::init() {
        eprintln!("macdown: GTK init failed, the preview may be unavailable: {e}");
    }
}

#[cfg(not(target_os = "linux"))]
fn prepare_platform() {}

fn main() -> eframe::Result {
    prepare_platform();
    let cwd = std::env::current_dir().unwrap_or_default();
    let reqs: Vec<OpenRequest> =
        std::env::args().skip(1).filter_map(|a| OpenRequest::from_arg(&a, &cwd)).collect();

    let single = std::env::var_os(instance::NEW_INSTANCE_ENV).is_none();
    // An already-running instance takes the request and we're done.
    if single && !reqs.is_empty() && instance::forward(&reqs) {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MacDown-rs")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    let (tx, rx) = std::sync::mpsc::channel();
    // Finder double-clicks and x-macdown:// links arrive as Apple Events.
    #[cfg(target_os = "macos")]
    macos_open::install(tx.clone());
    eframe::run_native(
        "MacDown-rs",
        options,
        Box::new(move |cc| {
            editor::install_fonts(&cc.egui_ctx);
            // View > text size replaces egui's whole-UI zoom, which would
            // misplace the native preview.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            #[cfg(target_os = "macos")]
            macos_open::set_context(cc.egui_ctx.clone());
            if single {
                let ctx = cc.egui_ctx.clone();
                instance::listen(tx, move || ctx.request_repaint());
            }
            Ok(Box::new(app::App::new(reqs, rx)))
        }),
    )
}
