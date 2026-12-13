//! Settings rows named by the desktop's setting key: each takes its title and
//! description from `settings_meta`, so the dialog uses the desktop's words.

use eframe::egui;

use crate::chrome::{self, Probed};
use crate::settings_meta::meta;

fn d(desc: &'static str) -> Option<&'static str> {
    (!desc.is_empty()).then_some(desc)
}

/// While a probe is on (see `chrome::probe_begin`), a row records itself and
/// draws nothing.
fn probed(ui: &egui::Ui, key: &str) -> bool {
    chrome::probe_row(ui.ctx(), key, || Probed::Other).is_some()
}

/// The same for a set of choices, moving to the next one when asked.
fn probed_choice<T: PartialEq + Clone>(ui: &egui::Ui, key: &str, v: &mut T, opts: &[(T, &str)]) -> Option<bool> {
    let at = opts.iter().position(|o| o.0 == *v);
    let next = at.map_or(0, |i| (i + 1) % opts.len().max(1));
    let label = |i: Option<usize>| i.and_then(|i| opts.get(i)).map(|o| o.1.split(" \u{2014} ").next().unwrap_or(o.1).trim_end_matches(" (default)").to_string()).unwrap_or_default();
    let flip = chrome::probe_row(ui.ctx(), key, || Probed::Choice(label(at), label(Some(next))))?;
    if flip {
        if let Some(o) = opts.get(next) {
            *v = o.0.clone();
        }
    }
    Some(flip)
}

/// A checkbox row.
pub fn chk(ui: &mut egui::Ui, key: &str, v: &mut bool) -> egui::Response {
    if let Some(flip) = chrome::probe_row(ui.ctx(), key, || Probed::Toggle(*v)) {
        let mut r = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        if flip {
            *v = !*v;
            r.mark_changed();
        }
        return r;
    }
    let (t, desc) = meta(key);
    chrome::setting_check(ui, v, t, d(desc))
}

/// A checkbox row for a setting stored as its opposite (`no_…`, `…_off`).
pub fn chk_not(ui: &mut egui::Ui, key: &str, v: &mut bool) -> egui::Response {
    let mut on = !*v;
    let r = chk(ui, key, &mut on);
    if r.changed() {
        *v = !on;
    }
    r
}

/// A number-box row.
pub fn num(ui: &mut egui::Ui, key: &str, value: egui::DragValue<'_>) -> egui::Response {
    if probed(ui, key) {
        return ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
    }
    let (t, desc) = meta(key);
    chrome::setting_number(ui, t, d(desc), value)
}

/// A row with its control at the right.
pub fn row<R>(ui: &mut egui::Ui, key: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if probed(ui, key) {
        return None;
    }
    let (t, desc) = meta(key);
    chrome::setting_row(ui, t, d(desc), control)
}

/// A row with a segmented control under its text.
pub fn block<R>(ui: &mut egui::Ui, key: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if probed(ui, key) {
        return None;
    }
    let (t, desc) = meta(key);
    chrome::setting_block(ui, t, d(desc), control)
}

/// A row with any control under its text.
pub fn below<R>(ui: &mut egui::Ui, key: &str, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if probed(ui, key) {
        return None;
    }
    let (t, desc) = meta(key);
    chrome::setting_below(ui, t, d(desc), control)
}

/// A row with radio choices under its text.
pub fn radio<T: PartialEq + Clone>(ui: &mut egui::Ui, key: &str, v: &mut T, opts: &[(T, &str)]) -> bool {
    if let Some(changed) = probed_choice(ui, key, v, opts) {
        return changed;
    }
    below(ui, key, |ui| chrome::radio_list(ui, v, opts)).unwrap_or(false)
}

/// A row with a drop-down at the right.
pub fn select<T: PartialEq + Clone>(ui: &mut egui::Ui, key: &str, v: &mut T, opts: &[(T, &str)]) -> bool {
    if let Some(changed) = probed_choice(ui, key, v, opts) {
        return changed;
    }
    row(ui, key, |ui| combo(ui, key, v, opts)).unwrap_or(false)
}

/// A row with a drop-down under its text.
pub fn select_below<T: PartialEq + Clone>(ui: &mut egui::Ui, key: &str, v: &mut T, opts: &[(T, &str)]) -> bool {
    if let Some(changed) = probed_choice(ui, key, v, opts) {
        return changed;
    }
    below(ui, key, |ui| combo(ui, key, v, opts)).unwrap_or(false)
}

/// A drop-down (the desktop's `<select>`).
pub fn combo<T: PartialEq + Clone>(ui: &mut egui::Ui, id: &str, v: &mut T, opts: &[(T, &str)]) -> bool {
    let mut changed = false;
    let cur = opts.iter().find(|o| o.0 == *v).map_or(opts.first().map_or("", |o| o.1), |o| o.1);
    egui::ComboBox::from_id_salt(("setting-combo", id)).width(192.0).selected_text(cur).show_ui(ui, |ui| {
        for (val, label) in opts {
            if ui.selectable_label(*v == *val, *label).clicked() && *v != *val {
                *v = val.clone();
                changed = true;
            }
        }
    });
    changed
}

/// A row with a text box at the right.
pub fn text(ui: &mut egui::Ui, key: &str, v: &mut String, hint: &str) -> bool {
    row(ui, key, |ui| chrome::settings_text(ui, v, hint, false).changed()).unwrap_or(false)
}

/// A row with a password box at the right.
pub fn secret(ui: &mut egui::Ui, key: &str, v: &mut String) -> bool {
    row(ui, key, |ui| chrome::settings_text(ui, v, "", true).changed()).unwrap_or(false)
}

/// A desktop setting this edition doesn't have yet.
pub fn missing(ui: &mut egui::Ui, key: &str) {
    let (t, desc) = meta(key);
    chrome::setting_missing(ui, t, d(desc));
}

/// A folder setting: the folder (or "(not set)"), Browse… and Clear.
pub fn folder(ui: &mut egui::Ui, key: &str, v: &mut String) {
    below(ui, key, |ui| {
        ui.horizontal(|ui| {
            let t = chrome::tokens_ui(ui);
            if v.is_empty() {
                ui.label(egui::RichText::new("(not set)").color(t.text_muted));
            } else {
                ui.label(v.as_str());
            }
            if ui.button("Browse\u{2026}").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    *v = p.display().to_string();
                }
            }
            if ui.add_enabled(!v.is_empty(), egui::Button::new("Clear")).clicked() {
                v.clear();
            }
        });
    });
}

/// A list of folders: each with × to remove it, then "+ Add folder".
pub fn folder_list(ui: &mut egui::Ui, key: &str, list: &mut Vec<String>) {
    below(ui, key, |ui| {
        let mut remove = None;
        for (i, p) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(p.as_str());
                if ui.small_button("\u{d7}").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            list.remove(i);
        }
        if ui.button("+ Add folder").clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                let p = p.display().to_string();
                if !list.contains(&p) {
                    list.push(p);
                }
            }
        }
    });
}

/// A color setting (`#rrggbb`): a swatch that opens the color picker.
pub fn color(ui: &mut egui::Ui, key: &str, v: &mut String) {
    row(ui, key, |ui| {
        let n = u32::from_str_radix(v.trim_start_matches('#'), 16).unwrap_or(0);
        let mut rgb = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        ui.spacing_mut().interact_size = egui::vec2(44.0, 24.0);
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            *v = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        }
    });
}

/// A row with a segmented control under its text.
pub fn segments<T: PartialEq + Clone>(ui: &mut egui::Ui, key: &str, v: &mut T, opts: &[(T, &str)]) -> bool {
    if let Some(changed) = probed_choice(ui, key, v, opts) {
        return changed;
    }
    let before = v.clone();
    block(ui, key, |ui| {
        for (val, label) in opts {
            ui.selectable_value(v, val.clone(), *label);
        }
    });
    before != *v
}
