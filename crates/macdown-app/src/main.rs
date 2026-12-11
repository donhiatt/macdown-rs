mod app;
mod editor;
mod preview;
mod prefs_ui;
mod scrollsync;

fn main() -> eframe::Result {
    let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MacDown")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native("MacDown", options, Box::new(move |_cc| Ok(Box::new(app::App::new(open)))))
}
