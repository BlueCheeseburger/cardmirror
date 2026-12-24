//! CardMirror, native edition.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod aliases;
mod app;
mod beep;
mod bench;
mod bridge;
mod clip;
mod collab;
mod damaged;
mod disk;
mod display;
mod dlg;
mod clean;
mod compare;
mod dropzone;
mod editor;
mod file_index;
mod flow;
mod flowsession;
mod sharedtimer;
mod chrome;
mod icons_data;
mod fonts;
mod history;
mod kbmap;
mod keymap;
mod keymap_table;
mod launch;
mod learn;
mod logos;
mod mirror;
#[cfg(target_os = "macos")]
mod menu;
mod pairing;
mod palette;
mod os;
mod placement;
mod persist;
mod plugin_install;
mod plugins;
mod print;
mod cutter;
mod citemodel;
mod quick_cards;
mod reading;
mod round;
mod save_as;
mod settings_meta;
mod selfupdate;
mod settings_rows;
mod sessions;
mod shared;
mod testdrive;
mod theme_picker;
mod update;
mod whatsnew;
mod voice;

fn main() -> eframe::Result<()> {
    // macOS would group a second window into the first as a tab (when the
    // system prefers tabs); the Electron app turns that off, so does this.
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    }
    // `--plugins=community-on` and friends: see `plugin_install::community_command`.
    let (flags, files): (Vec<_>, Vec<_>) = std::env::args_os().skip(1).partition(|a| a.to_string_lossy().starts_with("--plugins="));
    let plugins_cmd = flags.first().and_then(|a| a.to_string_lossy().strip_prefix("--plugins=").map(str::to_string));
    let files: Vec<std::path::PathBuf> = files.into_iter().map(Into::into).collect();
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("CardMirror")
        .with_inner_size([1280.0, 860.0])
        .with_min_inner_size([640.0, 400.0])
        .with_drag_and_drop(true);
    // The Dock / taskbar icon. A packaged Mac app takes it from the bundle's
    // icon.icns, and macOS draws its rounded tile around it (as for the
    // desktop app); an empty icon tells eframe to leave that alone. Run
    // without a bundle (`cargo run`), macOS adds no tile, so the icon as macOS
    // would draw it (tile included) is set instead. Elsewhere it is the folder
    // itself, as the desktop app's is.
    let bundled = cfg!(target_os = "macos") && std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS"));
    let icon = if bundled {
        eframe::egui::IconData::default()
    } else if cfg!(target_os = "macos") {
        icon_from_png(include_bytes!("../../../packaging/icons/macos-dock.png"))
    } else {
        icon_from_png(include_bytes!("../../../packaging/icons/256x256.png"))
    };
    let viewport = viewport.with_icon(icon);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    // One copy at a time uses the data folder. macOS sees to that itself for
    // an installed app; its files come as an event.
    #[cfg(target_os = "macos")]
    launch::mac::install();
    if !cfg!(target_os = "macos") || std::env::var_os("CARDMIRROR_ONE_COPY").is_some() {
        if let Some(dir) = eframe::storage_dir("CardMirror") {
            if !launch::claim(&dir, &files) {
                return Ok(());
            }
        }
    }
    shared::adopt_folders();
    eframe::run_native("CardMirror", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files, plugins_cmd)))))
}

fn icon_from_png(png: &[u8]) -> eframe::egui::IconData {
    match image::load_from_memory(png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            eframe::egui::IconData { rgba: rgba.into_raw(), width, height }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}
