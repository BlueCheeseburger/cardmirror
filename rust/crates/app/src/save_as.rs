//! The Save As dialog (`src/editor/save-as-ui.ts`, `save-locations-store.ts`):
//! choices first, nothing written until **Save As** (or Enter). Name, what
//! to save (As-Is / Send Doc / Read Doc / Marked Doc / Starred Doc / Custom
//! Save, keys 1–6 or Alt+1–6 while typing the name), a remembered folder
//! to save straight into, and the format.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use crate::app::{Format, PresetSettings};

/// Folders saved into (`SaveLocation`): pinned ones on top for good, then
/// up to five recent ones.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SaveLocation {
    pub dir: String,
    pub last_saved_at: u64,
    pub pinned_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct SaveLocations {
    pub items: Vec<SaveLocation>,
    /// The list was left open.
    pub expanded: bool,
}

const MAX_UNPINNED: usize = 5;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn strip_sep(dir: &str) -> String {
    let t = dir.trim_end_matches(['/', '\\']);
    if t.is_empty() && !dir.is_empty() { dir[..1].to_string() } else { t.to_string() }
}

impl SaveLocations {
    /// Pinned first (latest pin on top), then by most recent save.
    pub fn sorted(&self) -> Vec<SaveLocation> {
        let mut v = self.items.clone();
        v.sort_by(|a, b| match (a.pinned_at, b.pinned_at) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.last_saved_at.cmp(&a.last_saved_at),
        });
        v
    }

    pub fn record(&mut self, dir: &str) {
        self.record_at(dir, now_ms());
    }

    fn record_at(&mut self, dir: &str, now: u64) {
        let clean = strip_sep(dir);
        if clean.is_empty() {
            return;
        }
        let pinned_at = self.items.iter().find(|e| e.dir == clean).and_then(|e| e.pinned_at);
        self.items.retain(|e| e.dir != clean);
        self.items.push(SaveLocation { dir: clean, last_saved_at: now, pinned_at });
        let sorted = self.sorted();
        let pinned: Vec<SaveLocation> = sorted.iter().filter(|e| e.pinned_at.is_some()).cloned().collect();
        let unpinned: Vec<SaveLocation> = sorted.iter().filter(|e| e.pinned_at.is_none()).take(MAX_UNPINNED).cloned().collect();
        self.items = pinned.into_iter().chain(unpinned).collect();
    }

    pub fn toggle_pin(&mut self, dir: &str) {
        let clean = strip_sep(dir);
        let now = now_ms();
        match self.items.iter_mut().find(|e| e.dir == clean) {
            Some(e) => e.pinned_at = if e.pinned_at.is_some() { None } else { Some(now) },
            None => self.items.push(SaveLocation { dir: clean, last_saved_at: now, pinned_at: Some(now) }),
        }
    }
}

/// `sanitizeFilename`: one path segment that every file system accepts.
pub fn sanitize_filename(name: &str) -> String {
    let mut s: String = name
        .chars()
        .filter_map(|c| match c {
            '/' | '\\' | ':' => Some('-'),
            '*' | '?' | '"' | '<' | '>' | '|' => None,
            c if (c as u32) < 0x20 || c as u32 == 0x7f => None,
            c => Some(c),
        })
        .collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '.');
    let s: String = s.chars().take(200).collect();
    let s = s.trim_end_matches(|c: char| c.is_whitespace() || c == '.').to_string();
    let lower = s.to_lowercase();
    let device = matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || (lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt")) && matches!(lower.as_bytes()[3], b'1'..=b'9'));
    if device {
        return format!("_{s}");
    }
    if s.is_empty() { "untitled".into() } else { s }
}

/// `withExtension`: swap a known extension for the chosen format's.
pub fn with_extension(name: &str, format: Format) -> String {
    let t = name.trim();
    let lower = t.to_lowercase();
    let base = if lower.ends_with(".cmir") || lower.ends_with(".docx") { &t[..t.len() - 5] } else { t };
    format!("{base}.{}", if format == Format::Cmir { "cmir" } else { "docx" })
}

/// "name (1).ext", "name (2).ext", … the first free one in `dir`
/// (`numberIfExists`).
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    (1..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    AsIs,
    Send,
    Read,
    Marked,
    Starred,
    Custom,
}

const MODES: [(Mode, &str, &str); 6] = [
    (Mode::AsIs, "As-Is", "Includes everything in the document."),
    (Mode::Send, "Send Doc", "Excludes analytics, undertags, and comments."),
    (Mode::Read, "Read Doc", "Exports the read-mode view of the document."),
    (Mode::Marked, "Marked Doc", "Saves only the cards you marked."),
    (Mode::Starred, "Starred Doc", "Saves only what you starred in the outline, with the headings above it."),
    (Mode::Custom, "Custom Save", "Choose exactly what to include."),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Numbering {
    Keep,
    Freeze,
    Remove,
}

/// What the dialog decided (`SaveAsResult`).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub filename: String,
    pub format: Format,
    pub mode: Mode,
    pub comments: bool,
    pub analytics: bool,
    pub undertags: bool,
    /// Custom Save: bake private notes into the copy as comments.
    pub notes: bool,
    pub numbering: Numbering,
    /// A remembered folder to write straight into (no file dialog).
    pub dest_dir: Option<PathBuf>,
}

impl Choice {
    /// `isFullSave`: everything included, so this IS the document saved
    /// under a new name (it adopts the file); anything less is a copy.
    pub fn is_full_save(&self) -> bool {
        matches!(self.mode, Mode::AsIs | Mode::Custom) && self.comments && self.analytics && self.undertags && !self.notes && self.numbering == Numbering::Keep
    }
}

pub struct SaveAsDialog {
    pub tab_uid: u64,
    name: String,
    format: Format,
    mode: Mode,
    comments: bool,
    analytics: bool,
    undertags: bool,
    notes: bool,
    freeze: bool,
    remove: bool,
    /// Selected remembered folder; None = "Choose location when saving".
    location: Option<String>,
    marked: usize,
    starred: usize,
    focus_name: bool,
    /// An Alt+digit's typed character is still to be dropped.
    swallow_text: bool,
}

pub enum Outcome {
    Open,
    Cancel,
    Save(Choice),
}

impl SaveAsDialog {
    pub fn new(tab_uid: u64, name: &str, format: Format, marked: usize, starred: usize) -> Self {
        let stem = name.trim_end_matches(".docx").trim_end_matches(".cmir");
        SaveAsDialog {
            tab_uid,
            name: with_extension(stem, format),
            format,
            mode: Mode::AsIs,
            comments: true,
            analytics: true,
            undertags: true,
            notes: false,
            freeze: false,
            remove: false,
            location: None,
            marked,
            starred,
            focus_name: true,
            swallow_text: false,
        }
    }

    fn choice(&self, presets: &PresetSettings) -> Option<Choice> {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            return None;
        }
        let named = with_extension(&sanitize_filename(trimmed), self.format);
        let (prefix, numbering) = match self.mode {
            Mode::AsIs | Mode::Custom => ("", None),
            Mode::Send => (presets.send_prefix.as_str(), Some(presets.send_remove_numbers)),
            Mode::Read => (presets.read_prefix.as_str(), None),
            Mode::Marked => (presets.marked_prefix.as_str(), Some(presets.marked_remove_numbers)),
            Mode::Starred => (presets.starred_prefix.as_str(), Some(presets.starred_remove_numbers)),
        };
        let filename = if presets.use_prefix && !prefix.is_empty() { format!("{prefix}{named}") } else { named };
        // Send / Marked / Starred freeze card numbers as text (or remove them,
        // per Settings → Files); Read keeps every heading, so it keeps them live.
        let numbering = match (self.mode, numbering) {
            (Mode::Custom, _) => {
                if self.freeze {
                    Numbering::Freeze
                } else if self.remove {
                    Numbering::Remove
                } else {
                    Numbering::Keep
                }
            }
            (_, Some(true)) => Numbering::Remove,
            (_, Some(false)) => Numbering::Freeze,
            (_, None) => Numbering::Keep,
        };
        let (comments, analytics, undertags) = match self.mode {
            Mode::AsIs => (true, true, true),
            Mode::Send | Mode::Read => (false, false, false),
            Mode::Marked => (false, false, true),
            Mode::Starred => (false, true, true),
            Mode::Custom => (self.comments, self.analytics, self.undertags),
        };
        Some(Choice {
            filename,
            format: self.format,
            mode: self.mode,
            comments,
            analytics,
            undertags,
            notes: self.mode == Mode::Custom && self.notes,
            numbering,
            dest_dir: self.location.as_ref().map(PathBuf::from),
        })
    }

    pub fn ui(&mut self, ctx: &egui::Context, presets: &PresetSettings, locations: &mut SaveLocations) -> Outcome {
        let mut outcome = Outcome::Open;
        let mut submit = false;
        // 1–6 pick a mode: a bare digit only when not typing in the name,
        // Alt+digit from anywhere. Modifiers are read from each key event (a
        // quick chord can be released before the frame ends), and the digit
        // (or the symbol macOS types for Option+digit) that Alt+digit also
        // sends as text is kept out of the name, even if it lands a frame later.
        let name_focused = ctx.memory(|m| m.focused() == Some(egui::Id::new("save-as-name")));
        const DIGITS: [egui::Key; 6] = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6];
        let mut picked = None;
        ctx.input_mut(|i| {
            for e in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                    if let Some(n) = DIGITS.iter().position(|k| k == key) {
                        if !modifiers.ctrl && !modifiers.command && !modifiers.shift && (modifiers.alt || !name_focused) {
                            picked = Some(n);
                            if modifiers.alt {
                                self.swallow_text = true;
                            }
                        }
                    }
                }
            }
            if self.swallow_text {
                let before = i.events.len();
                let mut gone = false;
                i.events.retain(|e| match e {
                    egui::Event::Text(t) if !gone && t.chars().count() == 1 && "123456¡™£¢∞§".contains(t.as_str()) => {
                        gone = true;
                        false
                    }
                    _ => true,
                });
                if i.events.len() < before {
                    self.swallow_text = false;
                }
            }
        });
        if let Some(n) = picked {
            self.mode = MODES[n].0;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Outcome::Cancel;
        }
        egui::Modal::new(egui::Id::new("save-as-dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("Save As");
            egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() - 180.0).show(ui, |ui| {
                ui.label(RichText::new("Name").strong());
                let r = ui.add(egui::TextEdit::singleline(&mut self.name).id(egui::Id::new("save-as-name")).desired_width(440.0));
                if self.focus_name {
                    r.request_focus();
                    self.focus_name = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Save").strong());
                for (k, (mode, label, blurb)) in MODES.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let count = match mode {
                            Mode::Marked => format!("  ({} card{})", self.marked, if self.marked == 1 { "" } else { "s" }),
                            Mode::Starred => format!("  ({} starred)", self.starred),
                            _ => String::new(),
                        };
                        ui.radio_value(&mut self.mode, *mode, format!("{label}{count}"))
                            .on_hover_text(format!("Press {} to choose {label} (Alt+{} while typing the name)", k + 1, k + 1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(format!("{}", k + 1));
                        });
                    });
                    ui.indent(("blurb", k), |ui| {
                        ui.weak(*blurb);
                    });
                    if *mode == Mode::Custom && self.mode == Mode::Custom {
                        ui.indent("custom", |ui| {
                            ui.checkbox(&mut self.comments, "Comments");
                            ui.checkbox(&mut self.analytics, "Analytics");
                            ui.checkbox(&mut self.undertags, "Undertags");
                            if ui.checkbox(&mut self.freeze, "Freeze card numbers as text").changed() && self.freeze {
                                self.remove = false;
                            }
                            if ui.checkbox(&mut self.remove, "Remove card numbers").changed() && self.remove {
                                self.freeze = false;
                            }
                            // Private notes never leave this computer unless asked.
                            ui.checkbox(&mut self.notes, "Include private notes (as comments)");
                        });
                    }
                }
                ui.add_space(6.0);
                let caret = if locations.expanded { "⏷" } else { "⏵" };
                if ui.add(egui::Button::new(format!("{caret} Save in a previously saved location")).frame(false)).clicked() {
                    locations.expanded = !locations.expanded;
                }
                if locations.expanded {
                    ui.indent("locations", |ui| {
                        ui.radio_value(&mut self.location, None, "Choose location when saving");
                        ui.indent("dlg-blurb", |ui| {
                            ui.weak("Opens the system file dialog.");
                        });
                        let list = locations.sorted();
                        let mut pin = None;
                        for loc in &list {
                            ui.horizontal(|ui| {
                                let tail: String = {
                                    let chars: Vec<char> = loc.dir.chars().collect();
                                    if chars.len() > 52 { format!("…{}", chars[chars.len() - 51..].iter().collect::<String>()) } else { loc.dir.clone() }
                                };
                                ui.radio_value(&mut self.location, Some(loc.dir.clone()), tail).on_hover_text(&loc.dir);
                                let pinned = loc.pinned_at.is_some();
                                if ui
                                    .small_button(if pinned { "★" } else { "☆" })
                                    .on_hover_text(if pinned { "Unpin this location" } else { "Pin this location to the top" })
                                    .clicked()
                                {
                                    pin = Some(loc.dir.clone());
                                }
                            });
                        }
                        if let Some(d) = pin {
                            locations.toggle_pin(&d);
                        }
                        if list.is_empty() {
                            ui.weak("No saved locations yet — they appear here after you save somewhere.");
                        }
                    });
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Format").strong());
                let before = self.format;
                ui.radio_value(&mut self.format, Format::Cmir, "CardMirror native (.cmir)");
                ui.indent("fmt-cmir", |ui| {
                    ui.weak("Lossless. No conversion. Best for docs that stay in CardMirror.");
                });
                ui.radio_value(&mut self.format, Format::Docx, "Microsoft Word (.docx)");
                ui.indent("fmt-docx", |ui| {
                    ui.weak("For sharing with Verbatim users or any Word-based workflow.");
                });
                if self.format != before {
                    self.name = with_extension(&self.name, self.format);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
                if ui.add_enabled(!self.name.trim().is_empty(), egui::Button::new(RichText::new("Save As").strong())).clicked() {
                    submit = true;
                }
            });
        });
        if submit {
            if let Some(c) = self.choice(presets) {
                return Outcome::Save(c);
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_like_the_ts() {
        assert_eq!(sanitize_filename("R3 2NC (redo 9/17/26)"), "R3 2NC (redo 9-17-26)");
        assert_eq!(sanitize_filename("  a*b?c  \"d\"  "), "abc d");
        assert_eq!(sanitize_filename("..hidden."), "hidden");
        assert_eq!(sanitize_filename("Con"), "_Con");
        assert_eq!(sanitize_filename("com3"), "_com3");
        assert_eq!(sanitize_filename("computer"), "computer");
    }

    #[test]
    fn extensions_swap_instead_of_piling_up() {
        assert_eq!(with_extension("1AC.docx", Format::Cmir), "1AC.cmir");
        assert_eq!(with_extension("1AC", Format::Docx), "1AC.docx");
        assert_eq!(with_extension("v1.2 notes.CMIR", Format::Docx), "v1.2 notes.docx");
    }

    #[test]
    fn locations_keep_pins_and_five_recent() {
        let mut l = SaveLocations::default();
        for i in 0..7 {
            l.record_at(&format!("/d{i}/"), 100 + i);
        }
        let dirs: Vec<String> = l.sorted().iter().map(|e| e.dir.clone()).collect();
        assert_eq!(dirs, ["/d6", "/d5", "/d4", "/d3", "/d2"]);
        l.toggle_pin("/d2");
        for i in 7..12 {
            l.record_at(&format!("/d{i}"), 100 + i);
        }
        let dirs: Vec<String> = l.sorted().iter().map(|e| e.dir.clone()).collect();
        assert_eq!(dirs[0], "/d2");
        assert_eq!(dirs.len(), 6);
        l.record_at("/d2", 500); // still pinned after a save into it
        assert!(l.sorted()[0].pinned_at.is_some());
    }

    #[test]
    fn choices_map_modes_to_content_and_prefixes() {
        let p = PresetSettings::default();
        let mut d = SaveAsDialog::new(1, "1AC.docx", Format::Docx, 2, 0);
        let c = d.choice(&p).unwrap();
        assert_eq!(c.filename, "1AC.docx");
        assert!(c.is_full_save());
        d.mode = Mode::Send;
        let c = d.choice(&p).unwrap();
        assert_eq!((c.filename.as_str(), c.comments, c.numbering), ("SEND_1AC.docx", false, Numbering::Freeze));
        assert!(!c.is_full_save());
        d.mode = Mode::Read;
        assert_eq!(d.choice(&p).unwrap().numbering, Numbering::Keep);
        d.mode = Mode::Custom;
        d.analytics = false;
        let c = d.choice(&p).unwrap();
        assert!(!c.is_full_save());
        assert_eq!(c.filename, "1AC.docx");
        d.analytics = true;
        assert!(d.choice(&p).unwrap().is_full_save());
        d.name = "  ".into();
        assert!(d.choice(&p).is_none());
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = std::env::temp_dir().join(format!("cm-saveas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "a.docx"), dir.join("a.docx"));
        std::fs::write(dir.join("a.docx"), b"x").unwrap();
        std::fs::write(dir.join("a (1).docx"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.docx"), dir.join("a (2).docx"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
