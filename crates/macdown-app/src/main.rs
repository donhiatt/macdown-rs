mod app;
mod editor;
mod instance;
mod prefs_ui;
mod preview;
mod scrollsync;

use macdown_core::openreq::OpenRequest;

/// Starts another process for `req`, with its own window.
pub fn spawn_new_instance(req: &OpenRequest) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .env(instance::NEW_INSTANCE_ENV, "1")
            .arg(&req.path)
            .spawn();
    }
}

fn main() -> eframe::Result {
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut reqs: Vec<OpenRequest> =
        std::env::args().skip(1).filter_map(|a| OpenRequest::from_arg(&a, &cwd)).collect();

    let single = std::env::var_os(instance::NEW_INSTANCE_ENV).is_none();
    // An already-running instance takes the request and we're done.
    if single && !reqs.is_empty() && instance::forward(&reqs) {
        return Ok(());
    }

    // No window per extra file: each gets its own process.
    let first = if reqs.is_empty() { None } else { Some(reqs.remove(0)) };
    for extra in &reqs {
        spawn_new_instance(extra);
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MacDown")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MacDown",
        options,
        Box::new(move |cc| {
            let (tx, rx) = std::sync::mpsc::channel();
            if single {
                let ctx = cc.egui_ctx.clone();
                instance::listen(tx, move || ctx.request_repaint());
            }
            Ok(Box::new(app::App::new(first, rx)))
        }),
    )
}
