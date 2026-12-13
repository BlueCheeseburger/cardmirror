//! The keyboard map (`keyboard-map.ts`, the fork's): a picture of the
//! keyboard where each key shows the command it runs on the current
//! modifier layer. The modifier buttons switch the layer (or hold the real
//! keys). A dot: the key is used on another layer; a red "!": two commands
//! share it. Click a key for its details, a "Use this key for" picker, and
//! the same key on other layers. Read from the live bindings, so a rebind
//! shows straight away.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Key, RichText, Sense, Stroke, Vec2};

use crate::keymap::{self, Combo, Macro};

const MAC: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, PartialEq)]
enum Cap {
    K(Key),
    Mod(M),
    Inert,
    Arrows,
}

#[derive(Clone, Copy, PartialEq)]
enum M {
    Mod,
    Ctrl,
    Alt,
    Shift,
}

/// (legend, width in key units, what it is).
fn rows() -> Vec<Vec<(&'static str, f32, Cap)>> {
    use Cap::*;
    let k = |c: &str| Key::from_name(&c.to_uppercase()).map(K).unwrap_or(Inert);
    let mut fnrow = vec![("esc", 1.2, K(Key::Escape))];
    for (i, n) in ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"].iter().enumerate() {
        let _ = i;
        fnrow.push((*n, 1.0, K(Key::from_name(n).unwrap())));
    }
    let digits: Vec<(&str, f32, Cap)> = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"].iter().map(|d| (*d, 1.0, k(d))).collect();
    let row = |s: &'static [&'static str]| s.iter().map(|c| (*c, 1.0, k(c))).collect::<Vec<_>>();
    let mut r1 = vec![("`", 1.0, K(Key::Backtick))];
    r1.extend(digits);
    r1.extend([("-", 1.0, K(Key::Minus)), ("=", 1.0, K(Key::Equals)), ("delete", 1.6, K(Key::Backspace))]);
    let mut r2 = vec![("tab", 1.5, K(Key::Tab))];
    r2.extend(row(&["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"]));
    r2.extend([("[", 1.0, K(Key::OpenBracket)), ("]", 1.0, K(Key::CloseBracket)), ("\\", 1.1, K(Key::Backslash))]);
    let mut r3 = vec![("caps", 1.8, Inert)];
    r3.extend(row(&["a", "s", "d", "f", "g", "h", "j", "k", "l"]));
    r3.extend([(";", 1.0, K(Key::Semicolon)), ("'", 1.0, K(Key::Quote)), ("return", 2.2, K(Key::Enter))]);
    let mut r4 = vec![("shift", 2.3, Mod(M::Shift))];
    r4.extend(row(&["z", "x", "c", "v", "b", "n", "m"]));
    r4.extend([(",", 1.0, K(Key::Comma)), (".", 1.0, K(Key::Period)), ("/", 1.0, K(Key::Slash)), ("shift", 2.7, Mod(M::Shift))]);
    let bottom = if MAC {
        vec![("fn", 1.1, Inert), ("control", 1.3, Mod(M::Ctrl)), ("option", 1.3, Mod(M::Alt)), ("command", 1.5, Mod(M::Mod)), ("space", 5.4, K(Key::Space)), ("command", 1.5, Mod(M::Mod)), ("option", 1.3, Mod(M::Alt)), ("", 3.0, Arrows)]
    } else {
        vec![("ctrl", 1.4, Mod(M::Mod)), ("win", 1.2, Inert), ("alt", 1.3, Mod(M::Alt)), ("space", 6.0, K(Key::Space)), ("alt", 1.3, Mod(M::Alt)), ("ctrl", 1.4, Mod(M::Mod)), ("", 3.0, Arrows)]
    };
    vec![fnrow, r1, r2, r3, r4, bottom]
}

/// Short names for the key caps (`SHORT`); anything else uses its label.
fn short(label: &str) -> &str {
    match label {
        "Apply Pocket Style" => "Pocket",
        "Apply Hat Style" => "Hat",
        "Apply Block Style" => "Block",
        "Apply Tag Style" => "Tag",
        "Apply Analytic Style" => "Analytic",
        "Apply Undertag Style" => "Undertag",
        "Superscript" => "Super",
        "Subscript" => "Sub",
        "Apply Cite Style" => "Cite",
        "Toggle Underline" | "Underline (toggle while typing)" => "Underline",
        "Reading-position marker (toggle)" => "Marker",
        "Apply Emphasis Style" => "Emphasis",
        "Highlight with Selected Color" => "Highlight",
        "Highlight with White" => "White hl",
        "Background Color" => "Background",
        "Condense Without Paragraph Integrity" => "Condense*",
        "Condense Without Paragraph Integrity (With Pilcrows)" => "Cond. ¶",
        "Toggle Case" => "Case",
        "Copy Previous Cite" => "Prev cite",
        "Paste Plain Text" => "Paste text",
        "Shrink Card Text" => "Shrink",
        "Smart Shrink (Deeper for Unmarked Paragraphs)" => "Smart shrink",
        "Restore Card Text Size" => "Regrow",
        "Mark Card (Marked Doc / Unmark)" => "Mark card",
        "Reload From Disk" => "Reload",
        "Print…" => "Print",
        "Cut card with AI…" => "Cut card",
        "Add / Remove Hyperlink" => "Link",
        "Open File" => "Open",
        "Save As…" => "Save as",
        "Save Send Doc" => "Send doc",
        "Save Marked Cards" => "Marked doc",
        "Save Starred Doc" => "Starred doc",
        "Send to Speech (At Cursor)" => "To speech",
        "Send to Speech (At End)" => "To speech end",
        "Send to Dropzone" => "Dropzone",
        "Insert Received Card (At Cursor)" => "Insert card",
        "Insert Received Card (At End)" => "Insert end",
        "Search Everything" => "Search all",
        "Zoom In" => "Zoom in",
        "Zoom Out" => "Zoom out",
        "Find and Replace" => "Replace",
        "Open Settings" => "Settings",
        "Close Doc or Window" => "Close",
        "New Document" => "New",
        "Extract Card" => "Extract",
        "Number: Toggle Number Role" => "Number",
        "Number: Toggle Substructure Role" => "Sub-number",
        "Number: Toggle Start-Over-Here" => "Restart #",
        "Toggle Read Mode" => "Read mode",
        "Reset Zoom to 100%" => "Zoom 100%",
        "Next Tab" => "Next tab",
        l => l,
    }
}

/// One binding in force: command id (or `macro:<id>`), label, stored key.
struct Binding {
    id: String,
    label: String,
    raw: String,
    combo: Combo,
}

fn collect(overrides: &HashMap<String, Vec<String>>, macros: &[Macro], styles: &[cardmirror_core::custom_styles::CustomStyle]) -> Vec<Binding> {
    let mut out = Vec::new();
    for st in styles {
        for raw in keymap::keys_for(&st.command_id(), overrides) {
            if let Some(combo) = keymap::parse(&raw) {
                out.push(Binding { id: st.command_id(), label: format!("Style: {}", st.name), raw, combo });
            }
        }
    }
    for c in keymap::commands() {
        for raw in keymap::keys_for(c.0, overrides) {
            if let Some(combo) = keymap::parse(&raw) {
                out.push(Binding { id: c.0.to_string(), label: c.1.to_string(), raw, combo });
            }
        }
    }
    for m in macros {
        if let Some(combo) = keymap::parse(&m.key) {
            let t: String = m.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let t = if t.chars().count() > 28 { format!("{}…", t.chars().take(27).collect::<String>()) } else { t };
            out.push(Binding { id: format!("macro:{}", m.id), label: format!("Types “{t}”"), raw: m.key.clone(), combo });
        }
    }
    out
}

fn combo_at(layer: (bool, bool, bool, bool), key: Key) -> Combo {
    Combo { key, cmd: layer.0, ctrl: layer.1, alt: layer.2, shift: layer.3 }
}

pub struct KeyboardMap {
    modk: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    sel: Key,
    note: String,
}

impl Default for KeyboardMap {
    fn default() -> Self {
        KeyboardMap { modk: false, ctrl: false, alt: false, shift: false, sel: Key::Num8, note: String::new() }
    }
}

fn mod_word(m: M) -> &'static str {
    match m {
        M::Mod => {
            if MAC {
                "⌘ command"
            } else {
                "ctrl"
            }
        }
        M::Ctrl => "⌃ control",
        M::Alt => {
            if MAC {
                "⌥ option"
            } else {
                "alt"
            }
        }
        M::Shift => {
            if MAC {
                "⇧ shift"
            } else {
                "shift"
            }
        }
    }
}

impl KeyboardMap {
    fn layer(&self, ui: &egui::Ui) -> (bool, bool, bool, bool) {
        // Holding the real keys shows their layer.
        let m = ui.input(|i| i.modifiers);
        let held = if MAC { m.mac_cmd || m.ctrl || m.alt || m.shift } else { m.ctrl || m.alt || m.shift };
        if held {
            if MAC {
                (m.mac_cmd, m.ctrl, m.alt, m.shift)
            } else {
                (m.ctrl, false, m.alt, m.shift)
            }
        } else {
            (self.modk, self.ctrl, self.alt, self.shift)
        }
    }


    /// Draw it; changes go straight into the overrides and macros.
    pub fn ui(&mut self, ui: &mut egui::Ui, overrides: &mut HashMap<String, Vec<String>>, macros: &mut Vec<Macro>, styles: &[cardmirror_core::custom_styles::CustomStyle]) {
        let all = collect(overrides, macros, styles);
        let layer = self.layer(ui);
        let on = |l: (bool, bool, bool, bool), m: M| match m {
            M::Mod => l.0,
            M::Ctrl => l.1,
            M::Alt => l.2,
            M::Shift => l.3,
        };
        let here = |key: Key| -> Vec<&Binding> { all.iter().filter(|b| b.combo == combo_at(layer, key)).collect() };
        // The layer buttons.
        let mut toggle: Option<M> = None;
        let mut bound = 0;
        let mut free = 0;
        let rows = rows();
        for r in &rows {
            for (_, _, cap) in r {
                if let Cap::K(k) = cap {
                    let n = k.name();
                    if n.len() == 1 || n.starts_with('F') && n.len() <= 3 {
                        if here(*k).is_empty() {
                            free += 1;
                        } else {
                            bound += 1;
                        }
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label("Hold");
            let mods: &[M] = if MAC { &[M::Mod, M::Ctrl, M::Alt, M::Shift] } else { &[M::Mod, M::Alt, M::Shift] };
            for m in mods {
                if ui.selectable_label(on(layer, *m), mod_word(*m)).clicked() {
                    toggle = Some(*m);
                }
            }
            ui.label(RichText::new(format!("{bound} keys in use · {free} free on this layer")).small().weak());
        });
        // The board.
        let unit = ((ui.available_width() - 20.0) / 15.6).clamp(28.0, 52.0);
        let gap = 3.0;
        let h = unit * 0.95;
        let text = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        let accent = ui.visuals().selection.bg_fill;
        let mut clicked: Option<Key> = None;
        for (ri, r) in rows.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (legend, w, cap) in r {
                    let width = unit * w - gap;
                    if let Cap::Arrows = cap {
                        for (sym, k) in [("◀", Key::ArrowLeft), ("⏶", Key::ArrowUp), ("⏷", Key::ArrowDown), ("▶", Key::ArrowRight)] {
                            if self.key_cap(ui, Vec2::new(unit * 0.75 - gap, h), sym, &here(k), all.iter().any(|b| b.combo.key == k), k == self.sel, accent, text, weak) {
                                clicked = Some(k);
                            }
                        }
                        continue;
                    }
                    let size = Vec2::new(width, if ri == 0 { h * 0.75 } else { h });
                    match cap {
                        Cap::Mod(m) => {
                            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                            let fill = if on(layer, *m) { accent } else { ui.visuals().faint_bg_color };
                            ui.painter().rect(rect, 4.0, fill, Stroke::new(1.0_f32, weak), egui::StrokeKind::Inside);
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, mod_word(*m), egui::FontId::proportional(11.0), text);
                            if resp.clicked() {
                                toggle = Some(*m);
                            }
                        }
                        Cap::Inert => {
                            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                            ui.painter().rect(rect, 4.0, Color32::TRANSPARENT, Stroke::new(1.0_f32, weak.gamma_multiply(0.4)), egui::StrokeKind::Inside);
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *legend, egui::FontId::proportional(10.0), weak.gamma_multiply(0.6));
                        }
                        Cap::K(k) => {
                            let lg = if legend.len() == 1 { legend.to_uppercase() } else { legend.to_string() };
                            if self.key_cap(ui, size, &lg, &here(*k), all.iter().any(|b| b.combo.key == *k && b.combo != combo_at(layer, *k)), *k == self.sel, accent, text, weak) {
                                clicked = Some(*k);
                            }
                        }
                        Cap::Arrows => {}
                    }
                }
            });
        }
        if let Some(m) = toggle {
            match m {
                M::Mod => self.modk = !self.modk,
                M::Ctrl => self.ctrl = !self.ctrl,
                M::Alt => self.alt = !self.alt,
                M::Shift => self.shift = !self.shift,
            }
            self.note.clear();
        }
        if let Some(k) = clicked {
            self.sel = k;
            self.note.clear();
        }
        // The selected key.
        let combo = combo_at(layer, self.sel);
        let spec = keymap::spec(&combo);
        let name = keymap::display(&spec);
        let now = here(self.sel);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&name).monospace().strong());
            match now.as_slice() {
                [] => {
                    ui.label(RichText::new("Free").strong());
                    ui.label(RichText::new("Nothing uses this key on this layer.").weak());
                }
                [one] => {
                    ui.label(RichText::new(&one.label).strong());
                }
                many => {
                    ui.label(RichText::new(&many[0].label).strong());
                    ui.label(RichText::new(format!("Conflict: {} share this key. Only one runs.", many.iter().map(|b| b.label.as_str()).collect::<Vec<_>>().join(" and "))).color(Color32::from_rgb(0xC0, 0x30, 0x30)));
                }
            }
        });
        if !self.note.is_empty() {
            ui.label(RichText::new(&self.note).small().weak());
        }
        // Use this key for…
        let current = now.first().map(|b| b.id.clone());
        let mut pick: Option<Option<&'static str>> = None;
        ui.horizontal(|ui| {
            ui.label("Use this key for");
            let shown = now.first().map(|b| b.label.clone()).unwrap_or_else(|| "Choose a command…".into());
            egui::ComboBox::from_id_salt("kbmap-bind").selected_text(shown).width(300.0).height(320.0).show_ui(ui, |ui| {
                if ui.selectable_label(false, if current.is_some() { "Nothing (unassigned)" } else { "Choose a command…" }).clicked() && current.is_some() {
                    pick = Some(None);
                }
                let mut group = "";
                for c in keymap::commands() {
                    if c.2 != group {
                        group = c.2;
                        ui.label(RichText::new(group).small().strong());
                    }
                    if ui.selectable_label(current.as_deref() == Some(c.0), c.1).clicked() {
                        pick = Some(Some(c.0));
                    }
                }
            });
        });
        if let Some(p) = pick {
            if p.is_some() && p == current.as_deref() && now.len() == 1 {
                // already
            } else {
                // Whoever holds the key now gives it up.
                for b in &now {
                    if Some(b.id.as_str()) == p {
                        continue;
                    }
                    if let Some(mid) = b.id.strip_prefix("macro:") {
                        if let Some(m) = macros.iter_mut().find(|m| m.id == mid) {
                            m.key.clear();
                        }
                    } else {
                        keymap::unbind(overrides, &b.id, &b.raw);
                    }
                }
                match p {
                    None => self.note = format!("{name} is now unassigned."),
                    Some(id) => {
                        keymap::assign(overrides, macros, id, &spec);
                        self.note = format!("{name} now runs {}.", keymap::label(id));
                    }
                }
            }
        }
        // The same key on other layers.
        let others: Vec<&Binding> = all.iter().filter(|b| b.combo.key == self.sel && b.combo != combo).collect();
        for b in others {
            ui.horizontal(|ui| {
                ui.label(RichText::new(keymap::display(&b.raw)).monospace().small());
                ui.label(RichText::new(&b.label).small());
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn key_cap(&self, ui: &mut egui::Ui, size: Vec2, legend: &str, here: &[&Binding], other_layer: bool, selected: bool, accent: Color32, text: Color32, weak: Color32) -> bool {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let fill = if !here.is_empty() { accent.gamma_multiply(0.35) } else { ui.visuals().extreme_bg_color };
        let stroke = if selected { Stroke::new(2.0_f32, accent) } else { Stroke::new(1.0_f32, weak.gamma_multiply(0.6)) };
        ui.painter().rect(rect, 4.0, fill, stroke, egui::StrokeKind::Inside);
        ui.painter().text(rect.left_top() + Vec2::new(4.0, 2.0), egui::Align2::LEFT_TOP, legend, egui::FontId::proportional(11.0), text);
        if let Some(b) = here.first() {
            // One line, clipped to the cap.
            let galley = ui.painter().layout_no_wrap(short(&b.label).to_string(), egui::FontId::proportional(9.0), text);
            ui.painter().with_clip_rect(rect.shrink(2.0)).galley(egui::pos2(rect.left() + 3.0, rect.bottom() - galley.size().y - 2.0), galley, text);
        } else if other_layer {
            ui.painter().circle_filled(rect.right_top() + Vec2::new(-6.0, 6.0), 2.5, weak);
        }
        if here.len() > 1 {
            ui.painter().text(rect.right_top() + Vec2::new(-4.0, 2.0), egui::Align2::RIGHT_TOP, "!", egui::FontId::proportional(12.0), Color32::from_rgb(0xD0, 0x30, 0x30));
        }
        let resp = match here.first() {
            Some(b) => resp.on_hover_text(&b.label),
            None => resp,
        };
        resp.clicked()
    }
}
