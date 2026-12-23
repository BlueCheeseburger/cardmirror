//! Renaming a document's file from its title bar (`doc-rename.ts`,
//! `rename-file.ts`): double-click the name. The file stays in its folder and
//! keeps its format, and nothing is ever written over.

use std::path::{Path, PathBuf};

use eframe::egui;

use super::App;
use crate::chrome;

/// The name being edited in a title bar.
pub(super) struct Renaming {
    pub uid: u64,
    text: String,
    started: bool,
}

const FORMAT: &str = "Renaming can\u{2019}t change a document\u{2019}s format \u{2014} use Save As to convert between .cmir and .docx.";

fn known_ext(name: &str) -> &str {
    let at = name.len().saturating_sub(5);
    match name.get(at..) {
        Some(e) if e.eq_ignore_ascii_case(".cmir") || e.eq_ignore_ascii_case(".docx") => e,
        _ => "",
    }
}

/// A name without its .docx or .cmir.
pub(super) fn bare(name: &str) -> &str {
    &name[..name.len() - known_ext(name).len()]
}

/// The file name `typed` stands for: `None` when nothing was asked for.
fn resolve(current: &str, typed: &str) -> Result<Option<String>, &'static str> {
    let name = typed.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let (now, new) = (known_ext(current), known_ext(name));
    if !now.is_empty() && !new.is_empty() && !now.eq_ignore_ascii_case(new) {
        return Err(FORMAT);
    }
    let file = if new.is_empty() { format!("{name}{now}") } else { name.to_string() };
    if file.contains(['/', '\\']) {
        return Err("A document name can\u{2019}t contain \u{201c}/\u{201d} or \u{201c}\\\u{201d}. Use Save As to move it.");
    }
    if file == "." || file == ".." {
        return Err("That name is reserved by the filesystem.");
    }
    if file.contains('\0') || cfg!(windows) && file.contains(|c: char| "<>:\"|?*".contains(c) || c < ' ') {
        return Err("That name contains characters the filesystem won\u{2019}t allow.");
    }
    Ok((file != current).then_some(file))
}

/// Rename on disk, never over another file. Changing only the case is let
/// through: on a Mac or Windows that name is the same file.
fn on_disk(old: &Path, name: &str) -> Result<PathBuf, String> {
    let new = old.with_file_name(name);
    let same = new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
    if !same && new.symlink_metadata().is_ok() {
        return Err("A file with that name already exists in this folder.".into());
    }
    std::fs::rename(old, &new).map_err(|e| format!("Couldn\u{2019}t rename this document: {e}"))?;
    Ok(new)
}

impl App {
    pub(super) fn begin_rename(&mut self, uid: u64) {
        if let Some(k) = self.tab_index(uid) {
            self.renaming = Some(Renaming { uid, text: bare(&self.tabs[k].title).into(), started: false });
        }
    }

    /// The name's field, in the title bar. Enter or a click elsewhere
    /// renames; Escape leaves it.
    pub(super) fn rename_field(&mut self, ui: &mut egui::Ui, at: egui::Rect) {
        let Some(mut r) = self.renaming.take() else { return };
        let t = chrome::tokens_ui(ui);
        let id = egui::Id::new(("rename", r.uid));
        let font = egui::FontId::proportional(12.48);
        let text_w = ui.painter().layout_no_wrap(r.text.clone(), font.clone(), t.text).size().x;
        let rect = egui::Rect::from_min_size(egui::pos2(at.min.x - 4.0, at.center().y - 10.0), egui::vec2((text_w + 28.0).clamp(96.0, 320.0).min(at.width().max(40.0)), 19.0));
        ui.painter().rect(rect, 4.0, t.bg, egui::Stroke::new(1.0_f32, t.accent), egui::StrokeKind::Inside);
        // Before the field, which gives up its focus on Escape.
        let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(5.0, 2.0))));
        let resp = field.add(egui::TextEdit::singleline(&mut r.text).id(id).frame(false).margin(egui::Margin::ZERO).font(font).text_color(t.text).desired_width(rect.width() - 10.0));
        if !r.started {
            r.started = true;
            resp.request_focus();
            chrome::select_all(ui.ctx(), id, &r.text);
        } else if esc {
            self.focus_document(r.uid);
            return;
        } else if resp.lost_focus() || !resp.has_focus() {
            self.rename_ask = Some((r.uid, r.text));
            self.focus_document(r.uid);
            return;
        }
        self.renaming = Some(r);
    }

    fn focus_document(&mut self, uid: u64) {
        if let Some(k) = self.tab_index(uid) {
            self.tabs[k].editor.request_focus = true;
        }
    }

    /// Do the rename that was typed, once nothing is still writing the file.
    pub(super) fn rename_pass(&mut self, ctx: &egui::Context) {
        if let Some((uid, typed)) = self.rename_ask.take() {
            let Some(k) = self.tab_index(uid) else { return };
            let (link, path) = (self.tabs[k].link, self.tabs[k].path.clone());
            let views = || self.tabs.iter().chain(self.others.iter().flat_map(|w| w.tabs.iter()));
            if views().any(|t| t.saving && (t.uid == uid || link.is_some() && t.link == link)) {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                self.rename_ask = Some((uid, typed));
                return;
            }
            let done = resolve(&self.tabs[k].title, &typed).map_err(String::from).and_then(|name| match (name, &path) {
                (None, _) => Ok(None),
                (Some(n), None) => Ok(Some((n, None))),
                (Some(n), Some(p)) => on_disk(p, &n).map(|to| Some((n, Some(to)))),
            });
            match done {
                Err(e) => {
                    // Shown from the next frame: this one may hold the Enter that asked.
                    self.alert = Some(e);
                    return ctx.request_repaint();
                }
                Ok(None) => {}
                Ok(Some((name, to))) => {
                    self.tabs[k].title = name.clone();
                    if let (Some(old), Some(new)) = (path, to) {
                        self.tabs[k].path = Some(new.clone());
                        self.home_data.remove_recent(&old.to_string_lossy());
                        self.settings.recent.retain(|p| *p != old && *p != new);
                        self.settings.recent.insert(0, new.clone());
                        self.settings.recent.truncate(12);
                        let format = self.tabs[k].format;
                        self.record_opened(&new, &name, format);
                        self.say(format!("Renamed to {name}"), ctx);
                    }
                }
            }
        }
        if let Some(m) = &self.alert {
            if chrome::alert(ctx, m) {
                self.alert = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_keeps_its_format() {
        assert_eq!(resolve("1nc.docx", "2nc"), Ok(Some("2nc.docx".into())));
        assert_eq!(resolve("1NC.DOCX", "2nc"), Ok(Some("2nc.DOCX".into())));
        assert_eq!(resolve("1nc.docx", " 2nc.docx "), Ok(Some("2nc.docx".into())));
        assert_eq!(resolve("a.cmir", "v. Single Payer"), Ok(Some("v. Single Payer.cmir".into())));
        assert_eq!(resolve("1nc.docx", "1nc"), Ok(None));
        assert_eq!(resolve("1nc.docx", "  "), Ok(None));
        assert_eq!(resolve("1nc.docx", "1nc.cmir"), Err(FORMAT));
        assert!(resolve("1nc.docx", "../x").is_err() && resolve("Untitled", "..").is_err());
        assert_eq!(bare("é.docx"), "é");
    }

    #[test]
    fn never_over_another_file() {
        let dir = std::env::temp_dir().join(format!("cm-rename-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.docx"), dir.join("b.docx"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(on_disk(&a, "b.docx").is_err());
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
        assert_eq!(on_disk(&a, "c.docx").unwrap(), dir.join("c.docx"));
        assert!(on_disk(&dir.join("c.docx"), "C.docx").is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
