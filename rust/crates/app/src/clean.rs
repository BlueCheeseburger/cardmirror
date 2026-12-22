//! File → Clean .docx files… (the desktop app's Home-screen **Clean**,
//! `src/editor/clean-ui.ts`): clean one .docx or every .docx under a folder
//! to the Verbatim styles, writing `cleaned_` copies (or, with the prefix
//! off and no other destination, over the originals after a typed
//! confirmation). The cleaner itself is `cardmirror_core::style_clean`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use cardmirror_core::style_clean::{clean_document_bytes, template_style_names, CleanOptions};
use crate::dlg;
use eframe::egui::{self, RichText};

pub const OVERWRITE_CONFIRM_PHRASE: &str = "I accept the risk";

/// `matchesOverwriteConfirmPhrase`: case- and spacing-insensitive.
pub fn matches_confirm_phrase(typed: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    norm(typed) == norm(OVERWRITE_CONFIRM_PHRASE)
}

/// `cleanedRel`: prefix the file name of a relative path with `cleaned_`.
pub fn cleaned_rel(rel: &Path) -> PathBuf {
    let name = rel.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    rel.with_file_name(format!("cleaned_{name}"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputKind {
    File,
    Folder,
}

/// `cleanOverwritesInPlace`: no `cleaned_` prefix, and the destination is
/// the source's own folder.
pub fn overwrites_in_place(prepend: bool, kind: InputKind, input: &Path, output_dir: Option<&Path>) -> bool {
    if prepend {
        return false;
    }
    let source_root = match kind {
        InputKind::File => input.parent().unwrap_or(Path::new("")),
        InputKind::Folder => input,
    };
    let dest = output_dir.unwrap_or(source_root);
    dest.components().eq(source_root.components())
}

/// `host:list-files-recursive` for .docx: skips Word lock files (`~$`),
/// AppleDouble sidecars (`._`) and `__MACOSX` folders.
pub fn list_docx_recursive(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    fn walk(root: &Path, cur: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(cur) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("~$") || name.starts_with("._") {
                continue;
            }
            let full = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if name != "__MACOSX" {
                    walk(root, &full, out);
                }
            } else if ft.is_file() && name.to_lowercase().ends_with(".docx") {
                let rel = full.strip_prefix(root).unwrap_or(&full).to_path_buf();
                out.push((full, rel));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

enum Msg {
    Progress { cur: usize, tot: usize, status: String },
    Done(String),
}

#[derive(Default)]
pub struct CleanUi {
    pub open: bool,
    input: Option<(InputKind, PathBuf)>,
    output_dir: Option<PathBuf>,
    /// Write `cleaned_` copies (on by default).
    no_prefix: bool,
    status: String,
    progress: f32,
    job: Option<Receiver<Msg>>,
    /// The overwrite confirmation, while it's showing.
    confirm: Option<String>,
    show_protected: bool,
    new_name: String,
    /// "Add from template": the template's (name, type) list and the picks.
    template: Option<(Vec<(String, String)>, Vec<bool>)>,
}

impl CleanUi {
    /// For the test driver: one of the windows, filled in.
    pub fn show_sample(&mut self, what: &str) {
        self.open = true;
        match what {
            "clean-over" => self.confirm = Some("12 .docx files".into()),
            "clean-protected" => self.show_protected = true,
            "clean-template" => self.template = Some((vec![("Heading 1".into(), "paragraph".into()), ("Card Text".into(), "character".into())], vec![true, false])),
            _ => {}
        }
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn would_overwrite(&self) -> bool {
        self.input.as_ref().is_some_and(|(k, p)| overwrites_in_place(!self.no_prefix, *k, p, self.output_dir.as_deref()))
    }

    pub fn ui(&mut self, ctx: &egui::Context, protected: &mut Vec<String>) {
        self.poll(ctx);
        if !self.open {
            return;
        }
        let n = protected.len();
        let mut gear = false;
        let head = |ui: &mut egui::Ui| {
            let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(22.0), egui::Sense::click());
            let t = crate::chrome::tokens_ui(ui);
            crate::chrome::paint_icon(ui, r.center(), 17.0, "settings", if resp.hovered() { t.text } else { t.text_muted });
            gear = resp.on_hover_text(if n == 0 { "Protected styles".to_string() } else { format!("Protected styles ({n})") }).clicked();
        };
        let ((), open) = dlg::bulk_with(ctx, "clean", "Clean", 440.0, head, |ui| {
            dlg::blurb(ui, "Cleans a .docx's styles to the Verbatim standard: converting stray formatting to the right styles, removing junk styles, and stripping hyperlinks. Cleaned copies are written to the destination.");
            ui.add_enabled_ui(!self.busy(), |ui| {
                dlg::label(ui, "Input");
                ui.horizontal(|ui| {
                    if dlg::btn(ui, "Choose file…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter(".docx", &["docx"]).pick_file() {
                            self.input = Some((InputKind::File, p));
                        }
                    }
                    if dlg::btn(ui, "Choose folder…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_title("Choose a folder to clean").pick_folder() {
                            self.input = Some((InputKind::Folder, p));
                        }
                    }
                });
                dlg::blurb(ui, &match &self.input {
                    Some((InputKind::File, p)) => format!("File: {}", p.display()),
                    Some((InputKind::Folder, p)) => format!("Folder: {}", p.display()),
                    None => "None selected".into(),
                });
                ui.add_space(5.0);
                dlg::label(ui, "Destination");
                ui.horizontal(|ui| {
                    if dlg::btn(ui, "Choose destination…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_title("Choose a destination folder").pick_folder() {
                            self.output_dir = Some(p);
                        }
                    }
                    if self.output_dir.is_some() && dlg::btn(ui, "Reset").on_hover_text("Write next to the originals").clicked() {
                        self.output_dir = None;
                    }
                });
                if self.would_overwrite() {
                    dlg::error(ui, "⚠ Overwrites the originals in place — not reversible");
                } else {
                    dlg::blurb(ui, &match &self.output_dir {
                        Some(d) => d.display().to_string(),
                        None => "Same location as the original (default)".into(),
                    });
                }
                let mut prepend = !self.no_prefix;
                if dlg::tick(ui, &mut prepend, "Prepend “cleaned_” to output filenames").changed() {
                    self.no_prefix = !prepend;
                }
                ui.add_space(5.0);
                if dlg::primary(ui, "Clean", self.input.is_some(), true).clicked() {
                    if self.would_overwrite() {
                        self.confirm = Some(String::new());
                    } else {
                        self.start(ctx, protected.clone());
                    }
                }
            });
            if self.busy() || self.progress > 0.0 {
                dlg::progress(ui, self.progress);
            }
            if !self.status.is_empty() {
                dlg::blurb(ui, &self.status);
            }
        });
        if gear {
            self.show_protected = true;
        }
        if !open && !self.busy() {
            self.open = false;
            self.confirm = None;
            self.show_protected = false;
            self.template = None;
        }
        self.confirm_window(ctx, protected);
        self.protected_window(ctx, protected);
        self.template_window(ctx, protected);
    }

    fn confirm_window(&mut self, ctx: &egui::Context, protected: &[String]) {
        let Some(mut typed) = self.confirm.take() else { return };
        let mut go = false;
        let mut cancel = false;
        let ((), open) = dlg::bulk(ctx, "clean-overwrite", "Overwrite files in place?", 440.0, |ui| {
            dlg::text(ui, "You are about to overwrite the original files in place. This cannot be undone, and there is a chance the cleaner destroys some of your formatting.");
            dlg::blurb(ui, &format!("Type “{OVERWRITE_CONFIRM_PHRASE}” to proceed:"));
            let r = dlg::input(ui, &mut typed, OVERWRITE_CONFIRM_PHRASE, f32::INFINITY);
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let ok = matches_confirm_phrase(&typed);
            go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok;
            ui.add_space(4.0);
            dlg::footer(ui, |ui| {
                go |= dlg::danger(ui, "Confirm Overwrite", ok).clicked();
                cancel = dlg::btn(ui, "Cancel").clicked();
            });
        });
        if go {
            self.start(ctx, protected.to_vec());
        } else if open && !cancel {
            self.confirm = Some(typed);
        }
    }

    fn protected_window(&mut self, ctx: &egui::Context, protected: &mut Vec<String>) {
        if !self.show_protected {
            return;
        }
        let ((), open) = dlg::bulk(ctx, "clean-protected", "Protected styles", 400.0, |ui| {
            dlg::blurb(ui, "Styles listed here are never removed or reassigned by Clean (their dependencies are kept too). Match is by name, case-insensitive.");
            if protected.is_empty() {
                dlg::blurb(ui, "None yet.");
            }
            let mut remove = None;
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                for (i, n) in protected.iter().enumerate() {
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 27.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::chrome::small_button(ui, "Remove", 13.1, None, 0.0).clicked() {
                            remove = Some(i);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| dlg::text(ui, n));
                    });
                }
            });
            if let Some(i) = remove {
                protected.remove(i);
            }
            ui.add_space(4.0);
            dlg::label(ui, "Add a style");
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 31.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add = dlg::btn(ui, "Add").clicked();
                let r = dlg::input(ui, &mut self.new_name, "Style name", f32::INFINITY);
                if add || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    let name = std::mem::take(&mut self.new_name);
                    add_names(protected, [name]);
                }
            });
            if dlg::btn(ui, "+ Add from template").clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter(".docx", &["docx"]).pick_file() {
                    match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| template_style_names(&b)) {
                        Ok(list) => {
                            let n = list.len();
                            self.template = Some((list, vec![false; n]));
                        }
                        Err(e) => self.status = format!("Couldn't read that template: {e}"),
                    }
                }
            }
        });
        if !open {
            self.show_protected = false;
        }
    }

    fn template_window(&mut self, ctx: &egui::Context, protected: &mut Vec<String>) {
        let Some((list, picks)) = self.template.as_mut() else { return };
        let mut add = false;
        let ((), open) = dlg::bulk(ctx, "clean-template", "Add from template", 400.0, |ui| {
            let t = crate::chrome::tokens_ui(ui);
            dlg::blurb(ui, "Select styles to protect.");
            egui::Frame::new().stroke(egui::Stroke::new(1.0_f32, t.border_soft)).corner_radius(6).inner_margin(6).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    for ((name, ty), on) in list.iter().zip(picks.iter_mut()) {
                        dlg::tick(ui, on, &if ty.is_empty() { name.clone() } else { format!("{name}  ({ty})") });
                    }
                });
            });
            dlg::footer(ui, |ui| add = dlg::primary(ui, "Add selected", picks.iter().any(|p| *p), false).clicked());
        });
        if add {
            let names: Vec<String> = list.iter().zip(picks.iter()).filter(|(_, p)| **p).map(|((n, _), _)| n.clone()).collect();
            add_names(protected, names);
            self.template = None;
        } else if !open {
            self.template = None;
        }
    }

    fn start(&mut self, ctx: &egui::Context, protected: Vec<String>) {
        let Some((kind, input)) = self.input.clone() else { return };
        let dest = self.output_dir.clone();
        let prepend = !self.no_prefix;
        let (tx, rx) = channel();
        self.job = Some(rx);
        self.progress = 0.0;
        self.status = "Scanning…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let send = |m: Msg| {
                let _ = tx.send(m);
                ctx.request_repaint();
            };
            let clean = |bytes: &[u8], prefix: &str| {
                let mut cb = |cur: usize, tot: usize| {
                    send(Msg::Progress { cur, tot, status: format!("{prefix} ({cur} / {tot} runs)") });
                };
                clean_document_bytes(bytes, CleanOptions { protected_style_names: protected.clone(), progress: Some(&mut cb) })
            };
            let write = |path: &Path, bytes: &[u8]| -> Result<(), String> {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                std::fs::write(path, bytes).map_err(|e| e.to_string())
            };
            let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let done = match kind {
                InputKind::File => {
                    let name = name_of(&input);
                    let dest_dir = dest.unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
                    let r = std::fs::read(&input)
                        .map_err(|e| e.to_string())
                        .and_then(|b| clean(&b, &format!("Cleaning {name}…")))
                        .and_then(|out| {
                            let out_name = if prepend { format!("cleaned_{name}") } else { name.clone() };
                            write(&dest_dir.join(out_name), &out)
                        });
                    match r {
                        Ok(()) => format!("Cleaned “{name}”."),
                        Err(e) => format!("Failed: {e}"),
                    }
                }
                InputKind::Folder => {
                    let dest_root = dest.unwrap_or_else(|| input.clone());
                    let files = list_docx_recursive(&input);
                    if files.is_empty() {
                        "No .docx files found in that folder.".to_string()
                    } else {
                        let (mut ok, mut failed, mut invalid) = (0, 0, 0);
                        for (i, (path, rel)) in files.iter().enumerate() {
                            let prefix = format!("Cleaning {} / {}: {}…", i + 1, files.len(), name_of(rel));
                            send(Msg::Progress { cur: 0, tot: 1, status: prefix.clone() });
                            let r = std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| clean(&b, &prefix)).and_then(|out| {
                                let out_rel = if prepend { cleaned_rel(rel) } else { rel.clone() };
                                write(&dest_root.join(out_rel), &out)
                            });
                            match r {
                                Ok(()) => ok += 1,
                                Err(e) if e.starts_with("Not a .docx file") => {
                                    invalid += 1;
                                    eprintln!("Skipped (not a valid .docx): {}", path.display());
                                }
                                Err(e) => {
                                    failed += 1;
                                    eprintln!("Clean failed for {}: {e}", path.display());
                                }
                            }
                        }
                        let mut parts = vec![format!("{ok} cleaned")];
                        if invalid > 0 {
                            parts.push(format!("{invalid} skipped (not a valid .docx)"));
                        }
                        if failed > 0 {
                            parts.push(format!("{failed} failed (see the terminal)"));
                        }
                        format!("Done — {}.", parts.join(", "))
                    }
                }
            };
            send(Msg::Done(done));
        });
    }

    fn poll(&mut self, _ctx: &egui::Context) {
        let Some(rx) = &self.job else { return };
        let mut finished = false;
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Progress { cur, tot, status } => {
                    self.progress = if tot == 0 { 0.0 } else { cur as f32 / tot as f32 };
                    self.status = status;
                }
                Msg::Done(s) => {
                    self.progress = 1.0;
                    self.status = s;
                    finished = true;
                }
            }
        }
        if finished {
            self.job = None;
        }
    }
}

/// `saveNames`: trimmed, non-empty, de-duplicated, in order.
fn add_names(list: &mut Vec<String>, names: impl IntoIterator<Item = String>) {
    for n in names {
        let n = n.trim().to_string();
        if !n.is_empty() && !list.contains(&n) {
            list.push(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_phrase_ignores_case_and_spacing() {
        assert!(matches_confirm_phrase("  i ACCEPT   the risk "));
        assert!(!matches_confirm_phrase("I accept"));
    }

    #[test]
    fn cleaned_prefix_goes_on_the_file_name() {
        assert_eq!(cleaned_rel(Path::new("a/b/c.docx")), PathBuf::from("a/b/cleaned_c.docx"));
        assert_eq!(cleaned_rel(Path::new("c.docx")), PathBuf::from("cleaned_c.docx"));
    }

    #[test]
    fn overwrite_only_without_prefix_into_the_source_folder() {
        let f = Path::new("/x/y/file.docx");
        assert!(!overwrites_in_place(true, InputKind::File, f, None));
        assert!(overwrites_in_place(false, InputKind::File, f, None));
        assert!(overwrites_in_place(false, InputKind::File, f, Some(Path::new("/x/y/"))));
        assert!(!overwrites_in_place(false, InputKind::File, f, Some(Path::new("/x/z"))));
        assert!(overwrites_in_place(false, InputKind::Folder, Path::new("/x/y"), None));
        assert!(!overwrites_in_place(false, InputKind::Folder, Path::new("/x/y"), Some(Path::new("/x"))));
    }

    #[test]
    fn lists_docx_skipping_junk() {
        let dir = std::env::temp_dir().join(format!("cm-clean-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for p in ["a.docx", "B.DOCX", "~$a.docx", "._a.docx", "sub/c.docx", "__MACOSX/d.docx", "e.txt"] {
            let full = dir.join(p);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"x").unwrap();
        }
        let mut rels: Vec<String> = list_docx_recursive(&dir).into_iter().map(|(_, r)| r.to_string_lossy().replace('\\', "/")).collect();
        rels.sort();
        assert_eq!(rels, ["B.DOCX", "a.docx", "sub/c.docx"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_job_cleans_valid_files_and_skips_broken_ones() {
        use cardmirror_core::{export_docx, Doc, ExportOptions, Kind, Marks, Para, Run};
        let dir = std::env::temp_dir().join(format!("cm-clean-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let doc = Doc::new(vec![Para::new(Kind::Tag, vec![Run::new("A tag", Marks::default())])]);
        std::fs::write(dir.join("sub/good.docx"), export_docx(&doc, &ExportOptions::default())).unwrap();
        std::fs::write(dir.join("broken.docx"), b"").unwrap();
        let ctx = egui::Context::default();
        let mut ui = CleanUi { input: Some((InputKind::Folder, dir.clone())), ..Default::default() };
        ui.start(&ctx, Vec::new());
        let t0 = std::time::Instant::now();
        while ui.busy() && t0.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            ui.poll(&ctx);
        }
        assert_eq!(ui.status, "Done — 1 cleaned, 1 skipped (not a valid .docx).");
        let cleaned = std::fs::read(dir.join("sub/cleaned_good.docx")).unwrap();
        let (back, _) = cardmirror_core::import_docx(&cleaned).unwrap();
        assert_eq!(back.paras[0].kind, Kind::Tag);
        assert_eq!(back.paras[0].text(), "A tag");
        assert!(!dir.join("cleaned_broken.docx").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
