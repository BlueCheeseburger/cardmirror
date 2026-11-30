//! CardMirror, native edition.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod display;
mod editor;
mod fonts;
mod persist;

fn main() -> eframe::Result<()> {
    let files: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("CardMirror")
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([640.0, 400.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("CardMirror", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files)))))
}
