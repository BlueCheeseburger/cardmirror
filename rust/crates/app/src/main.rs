//! CardMirror, native edition.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod beep;
mod clip;
mod collab;
mod damaged;
mod disk;
mod display;
mod clean;
mod compare;
mod dropzone;
mod editor;
mod file_index;
mod flow;
mod chrome;
mod icons_data;
mod fonts;
mod history;
mod kbmap;
mod keymap;
mod keymap_table;
mod learn;
mod logos;
mod pairing;
mod palette;
mod placement;
mod persist;
mod plugin_install;
mod plugins;
mod print;
mod cutter;
mod quick_cards;
mod reading;
mod save_as;
mod sessions;
mod update;
mod voice;

fn main() -> eframe::Result<()> {
    let files: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("CardMirror")
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([640.0, 400.0])
            .with_drag_and_drop(true)
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native("CardMirror", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files)))))
}

fn window_icon() -> eframe::egui::IconData {
    let png = include_bytes!("../../../packaging/icons/256x256.png");
    match image::load_from_memory(png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            eframe::egui::IconData { rgba: rgba.into_raw(), width, height }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}
