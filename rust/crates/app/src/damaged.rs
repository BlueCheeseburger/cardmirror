//! Opening files that need a word first: password-protected Word files
//! (the password prompt; `decrypt-docx.ts`) and .cmir files that can't be
//! read in full (the Repair offer; `offerDamagedSalvage`).
//!
//! The Rust reader never refuses a structurally odd .cmir: it reads what it
//! can and leaves out what it can't place. Opened onto its own path, such a
//! file would lose that content at the next (auto)save, so it gets the
//! desktop app's damaged-file treatment instead: a consented, listed
//! repair that opens as an unsaved "(repaired)" copy, leaving the original
//! untouched. Text formatting only a newer CardMirror knows gets the same
//! offer in its own words: the file isn't damaged, this app is too old for it.

use std::path::PathBuf;

use cardmirror_core::native::{Dropped, NativeReport};
use cardmirror_core::Doc;
use eframe::egui::{self, Color32, RichText};

pub struct PasswordPrompt {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub input: String,
    pub error: Option<String>,
    focus: bool,
}

impl PasswordPrompt {
    pub fn new(path: PathBuf, bytes: Vec<u8>) -> Self {
        PasswordPrompt { path, bytes, input: String::new(), error: None, focus: true }
    }
}

pub enum PasswordAction {
    None,
    Cancel,
    /// The decrypted .docx bytes.
    Opened(Vec<u8>),
}

/// The password window. Decrypting takes a moment (100,000 hash rounds).
pub fn password_ui(ctx: &egui::Context, p: &mut PasswordPrompt) -> PasswordAction {
    let name = p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut action = PasswordAction::None;
    let mut submit = false;
    egui::Modal::new(egui::Id::new("docx-password")).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.heading("Password required");
        ui.label(format!("“{name}” is protected with a password. Enter it to open the document."));
        let r = ui.add(egui::TextEdit::singleline(&mut p.input).password(true).hint_text("Password").desired_width(260.0));
        if p.focus {
            r.request_focus();
            p.focus = false;
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            submit = true;
        }
        if let Some(e) = &p.error {
            ui.colored_label(Color32::from_rgb(0xCF, 0x22, 0x2E), e);
        }
        ui.weak("Saving writes a normal, unencrypted file: CardMirror doesn't re-apply the password.");
        ui.horizontal(|ui| {
            if ui.button("Open").clicked() {
                submit = true;
            }
            if ui.button("Cancel").clicked() {
                action = PasswordAction::Cancel;
            }
        });
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return PasswordAction::Cancel;
    }
    if submit {
        match cardmirror_core::decrypt::decrypt(&p.bytes, &p.input) {
            Ok(pkg) => return PasswordAction::Opened(pkg),
            Err(e) => {
                p.error = Some(e.to_string());
                p.input.clear();
                p.focus = true;
            }
        }
    }
    action
}

pub struct DamagedOffer {
    pub name: String,
    pub doc: Doc,
    pub dropped: Vec<Dropped>,
    /// Kinds of formatting this version doesn't know.
    pub unknown: Vec<Dropped>,
    /// Second step: the list of what repairing removes.
    confirming: bool,
}

impl DamagedOffer {
    pub fn new(name: String, doc: Doc, report: NativeReport) -> Self {
        DamagedOffer { name, doc, dropped: report.dropped, unknown: report.unknown_marks, confirming: false }
    }

    /// The copy's tab title.
    pub fn repaired_name(&self) -> String {
        let stem = self.name.strip_suffix(".cmir").or_else(|| self.name.strip_suffix(".CMIR")).unwrap_or(&self.name);
        format!("{stem} ({})", if self.dropped.is_empty() { "copy" } else { "repaired" })
    }
}

pub enum DamagedAction {
    None,
    Cancel,
    OpenRepaired,
}

/// The formatting's name as a reader would say it: `small_caps` → "small caps".
fn plain(ty: &str) -> String {
    ty.trim_end_matches("_mark").replace(['_', '-'], " ")
}

fn list(ui: &mut egui::Ui, items: &[Dropped], name: impl Fn(&str) -> String) {
    for x in items.iter().take(8) {
        if x.text_preview.is_empty() {
            ui.label(format!("• {} (no visible text)", name(&x.ty)));
        } else {
            ui.label(format!("• {}: “{}”", name(&x.ty), x.text_preview));
        }
    }
    if items.len() > 8 {
        ui.label(format!("…and {} more", items.len() - 8));
    }
}

pub fn damaged_ui(ctx: &egui::Context, d: &mut DamagedOffer) -> DamagedAction {
    let mut action = DamagedAction::None;
    egui::Modal::new(egui::Id::new("damaged-cmir")).show(ctx, |ui| {
        ui.set_max_width(480.0);
        let only_newer = d.dropped.is_empty();
        let open = |ui: &mut egui::Ui, action: &mut DamagedAction, label: &str| {
            ui.horizontal(|ui| {
                if ui.button(label).clicked() {
                    *action = DamagedAction::OpenRepaired;
                }
                if ui.button("Cancel").clicked() {
                    *action = DamagedAction::Cancel;
                }
            });
        };
        if only_newer {
            ui.heading(format!("“{}” has formatting this version of CardMirror Native doesn’t know.", d.name));
            ui.label("It was probably saved by a newer CardMirror. You can open a copy without this formatting. The original file is left untouched.");
            list(ui, &d.unknown, plain);
            ui.label(RichText::new("To keep all of it, update CardMirror Native, or open the file in CardMirror.").weak());
            open(ui, &mut action, "Open a copy");
        } else if !d.confirming {
            ui.heading(format!("“{}” is damaged and can’t be opened as-is.", d.name));
            ui.label("You can open a repaired copy instead. The original file is left untouched.");
            ui.horizontal(|ui| {
                if ui.button("Repair").clicked() {
                    d.confirming = true;
                }
                if ui.button("Cancel").clicked() {
                    action = DamagedAction::Cancel;
                }
            });
        } else {
            let n = d.dropped.len();
            ui.heading(format!("Repairing removes {n} damaged element{}:", if n == 1 { "" } else { "s" }));
            list(ui, &d.dropped, str::to_string);
            if !d.unknown.is_empty() {
                ui.label("It also removes formatting this version doesn’t know:");
                list(ui, &d.unknown, plain);
            }
            ui.label(RichText::new("Saving the repaired copy will ask where to save it, instead of overwriting the original file.").weak());
            open(ui, &mut action, "Open repaired copy");
        }
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return DamagedAction::Cancel;
    }
    action
}
