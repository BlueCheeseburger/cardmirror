//! The macOS menu bar, as the desktop app builds it (`buildMenu` in its
//! main process): the app menu (About, Settings…, Services, Hide, Quit),
//! File, Speech, Edit, View, Window and Help, with the same items, order,
//! accelerators (from the current key bindings) and links.
//!
//! Most items run the same command their key would. The Edit items replay
//! their keystroke into egui instead (Copy, Paste, Undo…), so they act on
//! whatever has the keyboard, a text field as much as the document.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

/// What a menu click asks for.
pub enum MenuAction {
    Command(&'static str),
    Url(&'static str),
    OpenRecent(PathBuf),
    /// Replay an editing key or clipboard event into egui.
    Edit(egui::Event),
    CheckForUpdates,
    CrashDumps,
    /// Quit, asking about unsaved work first (the system's own doesn't).
    Quit,
}

pub struct MenuBar {
    _menu: Menu,
    actions: HashMap<String, &'static str>,
    recents: HashMap<String, PathBuf>,
}

const MANUAL_URL: &str = "https://github.com/BlueCheeseburger/cardmirror/blob/main/MANUAL.md";
const FORK_FEATURES_URL: &str = "https://github.com/BlueCheeseburger/cardmirror/blob/main/FORK_FEATURES.md";
const PRIVACY_URL: &str = "https://github.com/ant981228/cardmirror/blob/main/PRIVACY.md";
const TERMS_URL: &str = "https://github.com/ant981228/cardmirror/blob/main/TERMS.md";

fn code_for(key: egui::Key) -> Option<Code> {
    use egui::Key as K;
    Some(match key {
        K::A => Code::KeyA, K::B => Code::KeyB, K::C => Code::KeyC, K::D => Code::KeyD, K::E => Code::KeyE,
        K::F => Code::KeyF, K::G => Code::KeyG, K::H => Code::KeyH, K::I => Code::KeyI, K::J => Code::KeyJ,
        K::K => Code::KeyK, K::L => Code::KeyL, K::M => Code::KeyM, K::N => Code::KeyN, K::O => Code::KeyO,
        K::P => Code::KeyP, K::Q => Code::KeyQ, K::R => Code::KeyR, K::S => Code::KeyS, K::T => Code::KeyT,
        K::U => Code::KeyU, K::V => Code::KeyV, K::W => Code::KeyW, K::X => Code::KeyX, K::Y => Code::KeyY,
        K::Z => Code::KeyZ,
        K::Num0 => Code::Digit0, K::Num1 => Code::Digit1, K::Num2 => Code::Digit2, K::Num3 => Code::Digit3,
        K::Num4 => Code::Digit4, K::Num5 => Code::Digit5, K::Num6 => Code::Digit6, K::Num7 => Code::Digit7,
        K::Num8 => Code::Digit8, K::Num9 => Code::Digit9,
        K::Comma => Code::Comma, K::Period => Code::Period, K::Minus => Code::Minus, K::Equals => Code::Equal,
        K::Plus => Code::Equal, K::Slash => Code::Slash, K::Semicolon => Code::Semicolon, K::Backtick => Code::Backquote,
        K::OpenBracket => Code::BracketLeft, K::CloseBracket => Code::BracketRight,
        K::F1 => Code::F1, K::F2 => Code::F2, K::F3 => Code::F3, K::F4 => Code::F4, K::F5 => Code::F5,
        K::F6 => Code::F6, K::F7 => Code::F7, K::F8 => Code::F8, K::F9 => Code::F9, K::F10 => Code::F10,
        K::F11 => Code::F11, K::F12 => Code::F12,
        _ => return None,
    })
}

/// The accelerator for a command: its first key binding, if muda can show it.
fn accel_for(id: &str, overrides: &HashMap<String, Vec<String>>) -> Option<Accelerator> {
    let keys = crate::keymap::keys_for(id, overrides);
    let c = crate::keymap::parse(keys.first()?)?;
    let mut m = Modifiers::empty();
    if c.cmd {
        m |= Modifiers::SUPER;
    }
    if c.ctrl {
        m |= Modifiers::CONTROL;
    }
    if c.alt {
        m |= Modifiers::ALT;
    }
    if c.shift {
        m |= Modifiers::SHIFT;
    }
    Some(Accelerator::new(Some(m), code_for(c.key)?))
}

impl MenuBar {
    /// Build the menu bar and install it as the app's (macOS).
    pub fn install(ctx: &egui::Context, overrides: &HashMap<String, Vec<String>>, recent: &[PathBuf]) -> Option<MenuBar> {
        let menu = Menu::new();
        let mut actions: HashMap<String, &'static str> = HashMap::new();
        let mut recents: HashMap<String, PathBuf> = HashMap::new();
        let mut item = |label: &str, action: &'static str, accel: Option<Accelerator>| {
            let id = format!("cm:{action}:{label}");
            actions.insert(id.clone(), action);
            MenuItem::with_id(id, label, true, accel)
        };
        let cmd = |label: &str, id: &'static str, item: &mut dyn FnMut(&str, &'static str, Option<Accelerator>) -> MenuItem| item(label, id, accel_for(id, overrides));
        let fixed = |m: Modifiers, c: Code| Some(Accelerator::new(Some(m), c));
        let sep = || PredefinedMenuItem::separator();

        // App menu.
        let about = AboutMetadata { name: Some("CardMirror".into()), version: Some(env!("CARGO_PKG_VERSION").into()), ..Default::default() };
        let settings = item("Settings\u{2026}", "openSettings", accel_for("openSettings", overrides).or(fixed(Modifiers::SUPER, Code::Comma)));
        let quit = item("Quit CardMirror", "app:quit", fixed(Modifiers::SUPER, Code::KeyQ));
        let app_menu = Submenu::with_items(
            "CardMirror",
            true,
            &[
                &PredefinedMenuItem::about(None, Some(about)),
                &sep(),
                &settings,
                &sep(),
                &PredefinedMenuItem::services(None),
                &sep(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &sep(),
                &quit,
            ],
        )
        .ok()?;

        // File.
        let open_recent = Submenu::new("Open Recent", !recent.is_empty());
        for (k, p) in recent.iter().take(15).enumerate() {
            let id = format!("cm-recent:{k}");
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = open_recent.append(&MenuItem::with_id(id.clone(), name, true, None));
            recents.insert(id, p.clone());
        }
        let open = cmd("Open\u{2026}", "openFile", &mut item);
        let new_doc = cmd("New Document", "newDocument", &mut item);
        let save = cmd("Save", "save", &mut item);
        let save_as = cmd("Save As\u{2026}", "saveAs", &mut item);
        let print = cmd("Print\u{2026}", "printDocument", &mut item);
        let autosave = cmd("Toggle Autosave", "toggleAutosave", &mut item);
        let close = item("Close", "closeDocOrWindow", accel_for("closeDocOrWindow", overrides).or(fixed(Modifiers::SUPER, Code::KeyW)));
        let file = Submenu::with_items("File", true, &[&open, &open_recent, &new_doc, &sep(), &save, &save_as, &print, &sep(), &autosave, &sep(), &close]).ok()?;

        // Speech.
        let sp_new = cmd("New Speech Document", "newSpeechDocument", &mut item);
        let sp_mark = cmd("Mark / Unmark Active as Speech Doc", "markActiveAsSpeech", &mut item);
        let sp_cur = cmd("Send to Speech (At Cursor)", "sendToSpeechAtCursor", &mut item);
        let sp_end = cmd("Send to Speech (At End)", "sendToSpeechAtEnd", &mut item);
        let sp_sel = cmd("Select Speech Doc\u{2026}", "selectSpeechDoc", &mut item);
        let speech = Submenu::with_items("Speech", true, &[&sp_new, &sp_mark, &sep(), &sp_cur, &sp_end, &sep(), &sp_sel]).ok()?;

        // Edit: the keystrokes themselves.
        let undo = item("Undo", "edit:undo", fixed(Modifiers::SUPER, Code::KeyZ));
        let redo = item("Redo", "edit:redo", fixed(Modifiers::SUPER, Code::KeyY));
        let cut = item("Cut", "edit:cut", fixed(Modifiers::SUPER, Code::KeyX));
        let copy = item("Copy", "edit:copy", fixed(Modifiers::SUPER, Code::KeyC));
        let paste = item("Paste", "edit:paste", fixed(Modifiers::SUPER, Code::KeyV));
        let paste_plain = item("Paste and Match Style", "edit:pastePlain", fixed(Modifiers::SUPER | Modifiers::ALT | Modifiers::SHIFT, Code::KeyV));
        let delete = item("Delete", "edit:delete", None);
        let select_all = item("Select All", "edit:selectAll", fixed(Modifiers::SUPER, Code::KeyA));
        let edit = Submenu::with_items("Edit", true, &[&undo, &redo, &sep(), &cut, &copy, &paste, &paste_plain, &delete, &sep(), &select_all]).ok()?;

        // View.
        let z0 = cmd("Reset Zoom", "chromeScaleReset", &mut item);
        let zin = cmd("Zoom In", "chromeScaleUp", &mut item);
        let zout = cmd("Zoom Out", "chromeScaleDown", &mut item);
        let view = Submenu::with_items("View", true, &[&z0, &zin, &zout, &sep(), &PredefinedMenuItem::fullscreen(None)]).ok()?;

        // Window.
        let window = Submenu::with_items("Window", true, &[&PredefinedMenuItem::minimize(None), &sep(), &PredefinedMenuItem::bring_all_to_front(None)]).ok()?;

        // Help.
        let keys = cmd("Keyboard Shortcuts\u{2026}", "openShortcutsReference", &mut item);
        let manual = item("User Manual", "url:manual", None);
        let fork = item("What This Fork Adds", "url:fork", None);
        let privacy = item("Privacy Policy", "url:privacy", None);
        let terms = item("Terms of Use", "url:terms", None);
        let updates = item("Check for Updates\u{2026}", "app:updates", None);
        let dumps = item("Open Crash Dumps Folder", "app:dumps", None);
        let help = Submenu::with_items("Help", true, &[&keys, &manual, &fork, &privacy, &terms, &sep(), &updates, &dumps]).ok()?;

        menu.append_items(&[&app_menu, &file, &speech, &edit, &view, &window, &help]).ok()?;
        #[cfg(target_os = "macos")]
        {
            menu.init_for_nsapp();
            window.set_as_windows_menu_for_nsapp();
            help.set_as_help_menu_for_nsapp();
        }
        // Clicks arrive between frames: wake egui so they're handled at once.
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            PENDING.lock().map(|mut q| q.push(e.id.0.clone())).ok();
            wake.request_repaint();
        }));
        Some(MenuBar { _menu: menu, actions, recents })
    }

    /// The menu clicks since the last frame, as actions.
    pub fn take(&self) -> Vec<MenuAction> {
        let ids: Vec<String> = PENDING.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        let mut out = Vec::new();
        for id in ids {
            if let Some(p) = self.recents.get(&id) {
                out.push(MenuAction::OpenRecent(p.clone()));
                continue;
            }
            let Some(&a) = self.actions.get(&id) else { continue };
            let key = |k: egui::Key, m: egui::Modifiers| egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m };
            let cmd = egui::Modifiers::COMMAND;
            out.push(match a {
                "edit:undo" => MenuAction::Edit(key(egui::Key::Z, cmd)),
                "edit:redo" => MenuAction::Edit(key(egui::Key::Y, cmd)),
                "edit:cut" => MenuAction::Edit(egui::Event::Cut),
                "edit:copy" => MenuAction::Edit(egui::Event::Copy),
                "edit:paste" => match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    Ok(t) => MenuAction::Edit(egui::Event::Paste(t)),
                    // No text: a screenshot, or HTML alone.
                    Err(_) => MenuAction::Edit(egui::Event::Paste(String::new())),
                },
                "edit:pastePlain" => MenuAction::Command("pasteAsText"),
                "edit:delete" => MenuAction::Edit(key(egui::Key::Delete, egui::Modifiers::NONE)),
                "edit:selectAll" => MenuAction::Edit(key(egui::Key::A, cmd)),
                "url:manual" => MenuAction::Url(MANUAL_URL),
                "url:fork" => MenuAction::Url(FORK_FEATURES_URL),
                "url:privacy" => MenuAction::Url(PRIVACY_URL),
                "url:terms" => MenuAction::Url(TERMS_URL),
                "app:updates" => MenuAction::CheckForUpdates,
                "app:quit" => MenuAction::Quit,
                "app:dumps" => MenuAction::CrashDumps,
                other => MenuAction::Command(other),
            });
        }
        out
    }
}

static PENDING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
