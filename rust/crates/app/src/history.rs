//! Version history (`src/editor/version-history.ts`): snapshots of saved
//! documents in the app's data folder, and File → Recover Previous
//! Version… to browse them. The store is `cardmirror_core::history`.
//!
//! A snapshot is taken on every Save and autosave, at most once per
//! policy interval per document, and only for documents that have an id
//! (minted on the first Save; Word files carry it as a custom property).
//! It is serialized and written on a worker thread, before the save's own
//! write lands, and never reports an error: a failed snapshot mustn't
//! scare anyone out of a successful save.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use cardmirror_core::history::{self, Entry, Stats, Tier, Trigger};
use cardmirror_core::{import_docx, parse_native, serialize_native, Doc};
use eframe::egui::{self, Color32, RichText};

use crate::app::APP_VERSION;
use crate::display::Display;
use crate::editor::{Editor, RichClipboard};

/// Settings → Files → Keep version history.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default)]
pub struct HistorySettings {
    pub tier: Tier,
    /// Custom caps in MB (0 = no cap).
    pub doc_cap_mb: u64,
    pub total_cap_mb: u64,
}

impl Default for HistorySettings {
    fn default() -> Self {
        HistorySettings { tier: Tier::Standard, doc_cap_mb: 200, total_cap_mb: 2048 }
    }
}

impl HistorySettings {
    pub fn policy(&self) -> Option<history::Policy> {
        history::policy(self.tier, self.doc_cap_mb, self.total_cap_mb)
    }
}

pub fn history_root() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("history"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `maybeSnapshotVersion`: the per-document throttle.
#[derive(Default)]
pub struct Snapshotter {
    /// Last snapshot ATTEMPT per document (an unchanged skip still counts).
    last: HashMap<String, u64>,
}

impl Snapshotter {
    pub fn maybe_snapshot(&mut self, settings: &HistorySettings, doc: &Doc, trigger: Trigger) {
        let Some(doc_id) = doc.doc_id.clone() else { return };
        let Some(policy) = settings.policy() else { return };
        let Some(root) = history_root() else { return };
        let now = now_ms();
        if now.saturating_sub(*self.last.get(&doc_id).unwrap_or(&0)) < policy.min_interval_ms {
            return;
        }
        self.last.insert(doc_id.clone(), now);
        let doc = doc.clone();
        std::thread::spawn(move || {
            let bytes = serialize_native(&doc, APP_VERSION);
            let _ = history::store(&root, &doc_id, &bytes, &policy, Some(trigger));
        });
    }
}

/// `parseSnapshotBytes`: snapshots are .cmir, but read a zip as .docx.
pub fn parse_snapshot(bytes: &[u8]) -> Option<Doc> {
    if bytes.len() >= 2 && bytes[0] == 0x50 && bytes[1] == 0x4B {
        import_docx(bytes).ok().map(|(d, _)| d)
    } else {
        parse_native(bytes).ok().map(|f| f.doc)
    }
}

fn fmt_time(ms: u64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(t) => t.format("%b %-d, %-I:%M %p").to_string(),
        None => ms.to_string(),
    }
}

struct Open {
    doc_id: String,
    title: String,
    entries: Vec<Entry>,
    current: Stats,
    /// Per row: None = still reading, Some(None) = unreadable.
    digests: Vec<Option<Option<Stats>>>,
    rx: Receiver<(usize, Option<Stats>)>,
    selected: Option<usize>,
    preview: Option<(usize, Result<Editor, String>)>,
}

/// File → Recover Previous Version….
#[derive(Default)]
pub struct VersionUi {
    open: Option<Open>,
    /// Snapshot content never changes (its hash is in the name), so a
    /// digest computed once serves every later open.
    cache: HashMap<String, Stats>,
}

impl VersionUi {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Open the list for a document. Err(message) when there's nothing to show.
    pub fn open(&mut self, doc: &Doc, title: &str, ctx: &egui::Context) -> Result<(), String> {
        let Some(doc_id) = doc.doc_id.clone() else {
            return Err("This document has no saved versions yet: save it first.".into());
        };
        let Some(root) = history_root() else { return Err("No app data folder for version history.".into()) };
        let entries = history::list(&root, &doc_id);
        if entries.is_empty() {
            return Err("This document has no saved versions yet.".into());
        }
        let mut digests = vec![None; entries.len()];
        let mut todo = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            match self.cache.get(&format!("{doc_id}/{}", e.id)) {
                Some(s) => digests[i] = Some(Some(s.clone())),
                None => todo.push((i, e.id.clone())),
            }
        }
        // Background digests, newest first, one at a time.
        let (tx, rx) = channel();
        let (root2, id2, ctx2) = (root.clone(), doc_id.clone(), ctx.clone());
        std::thread::spawn(move || {
            for (i, id) in todo {
                let st = history::read(&root2, &id2, &id).and_then(|b| parse_snapshot(&b)).map(|d| history::stats(&d));
                if tx.send((i, st)).is_err() {
                    return;
                }
                ctx2.request_repaint();
            }
        });
        self.open = Some(Open {
            doc_id,
            title: title.to_string(),
            entries,
            current: history::stats(doc),
            digests,
            rx,
            selected: None,
            preview: None,
        });
        Ok(())
    }

    fn select(o: &mut Open, i: usize) {
        o.selected = Some(i);
        let Some(root) = history_root() else { return };
        let loaded = history::read(&root, &o.doc_id, &o.entries[i].id).and_then(|b| parse_snapshot(&b));
        let ed = match loaded {
            Some(doc) => {
                let mut e = Editor::new(doc, egui::Id::new(("version-preview", &o.entries[i].id)));
                e.read_only = true;
                e.request_focus = false;
                Ok(e)
            }
            None => Err("This version could not be previewed (missing or unreadable).".into()),
        };
        o.preview = Some((i, ed));
    }

    /// Draw the window. Returns a version to open as a new unsaved document
    /// (its title and content) when **Open a copy** is pressed.
    pub fn ui(&mut self, ctx: &egui::Context, display: &Display) -> Option<(String, Doc)> {
        let o = self.open.as_mut()?;
        while let Ok((i, st)) = o.rx.try_recv() {
            if let Some(s) = &st {
                self.cache.insert(format!("{}/{}", o.doc_id, o.entries[i].id), s.clone());
            }
            o.digests[i] = Some(st);
        }
        let mut open = true;
        let mut close = false;
        let mut open_copy: Option<usize> = None;
        let mut select: Option<usize> = None;
        let n = o.entries.len();
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            select = Some(o.selected.map_or(0, |s| (s + 1).min(n - 1)));
        } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            select = Some(o.selected.map_or(0, |s| s.saturating_sub(1)));
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        let dark = ctx.style().visuals.dark_mode;
        let badge = if dark { Color32::from_rgb(0xF0, 0xA0, 0x40) } else { Color32::from_rgb(0xB0, 0x5A, 0x00) };
        egui::Window::new("Recover Previous Version").default_size([1040.0, 660.0]).collapsible(false).open(&mut open).show(ctx, |ui| {
            ui.label(format!(
                "“{}” — {n} saved version{}. Click a version to preview it. Opening a version makes a separate unsaved copy; the current document is not changed.",
                o.title,
                if n == 1 { "" } else { "s" }
            ));
            ui.separator();
            let h = ui.available_height() - 36.0;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    egui::ScrollArea::vertical().id_salt("versions").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                        for (i, e) in o.entries.iter().enumerate() {
                            let sel = o.selected == Some(i);
                            let fill = if sel { ui.visuals().selection.bg_fill.gamma_multiply(0.35) } else { Color32::TRANSPARENT };
                            // A sensed container is registered before its children, so the
                            // row takes clicks without covering its Open a copy button.
                            let resp = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| egui::Frame::group(ui.style()).fill(fill).show(ui, |ui| {
                                ui.set_width(280.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(fmt_time(e.ts)).strong());
                                    if let Some(t) = e.trigger {
                                        ui.label(RichText::new(t.label()).small().background_color(ui.visuals().faint_bg_color));
                                    }
                                    ui.weak(history::format_size(e.size));
                                });
                                match &o.digests[i] {
                                    None => {
                                        ui.weak("…");
                                    }
                                    Some(None) => {
                                        ui.weak("Unreadable version");
                                    }
                                    Some(Some(st)) => {
                                        ui.label(format!(
                                            "{} words · {} cards",
                                            cardmirror_core::readtime::format_number(st.words),
                                            cardmirror_core::readtime::format_number(st.cards)
                                        ));
                                        if i + 1 == n {
                                            ui.weak("Oldest kept version");
                                        } else if let Some(Some(prev)) = &o.digests[i + 1] {
                                            ui.weak(history::format_delta(&history::diff_stats(st, prev)));
                                        }
                                        let missing = history::cards_missing_from(st, &o.current);
                                        if missing > 0 {
                                            ui.colored_label(badge, format!("{missing} card{} not in current doc", if missing == 1 { "" } else { "s" }));
                                        }
                                    }
                                }
                                if ui.button("Open a copy").clicked() {
                                    open_copy = Some(i);
                                }
                            }));
                            let r = resp.response;
                            if r.clicked() {
                                select = Some(i);
                            }
                            if sel && select.is_some() {
                                r.scroll_to_me(None);
                            }
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    match &mut o.preview {
                        None => {
                            ui.weak("Select a version to preview it.");
                        }
                        Some((_, Err(msg))) => {
                            ui.weak(msg.as_str());
                        }
                        Some((_, Ok(ed))) => {
                            ui.horizontal_top(|ui| {
                                let mut jump = None;
                                ui.vertical(|ui| {
                                    ui.set_width(200.0);
                                    egui::ScrollArea::vertical().id_salt("version-outline").max_height(h).show(ui, |ui| {
                                        for it in ed.doc.outline() {
                                            let t = if it.title.trim().is_empty() { "(untitled)".to_string() } else { it.title.clone() };
                                            let mut txt = RichText::new(t);
                                            if it.level <= 3 {
                                                txt = txt.strong();
                                            }
                                            ui.horizontal(|ui| {
                                                ui.add_space((it.level.saturating_sub(1)) as f32 * 10.0);
                                                if ui.add(egui::Button::new(txt).frame(false).truncate()).clicked() {
                                                    jump = Some(it.para);
                                                }
                                            });
                                        }
                                    });
                                });
                                if let Some(p) = jump {
                                    ed.jump_to(p);
                                }
                                ui.separator();
                                ui.vertical(|ui| {
                                    ui.set_height(h);
                                    let mut scratch = RichClipboard::default();
                                    ed.ui(ui, display, &mut scratch);
                                });
                            });
                        }
                    }
                });
            });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if let Some(i) = select {
            if o.selected != Some(i) {
                Self::select(o, i);
            }
        }
        let mut result = None;
        if let Some(i) = open_copy {
            let e = &o.entries[i];
            match history_root().and_then(|r| history::read(&r, &o.doc_id, &e.id)).and_then(|b| parse_snapshot(&b)) {
                Some(mut doc) => {
                    // A copy is a separate document: it starts its own history.
                    doc.doc_id = None;
                    result = Some((format!("{} ({})", o.title, fmt_time(e.ts)), doc));
                    close = true;
                }
                None => {
                    o.digests[i] = Some(None);
                }
            }
        }
        if close || !open {
            self.open = None;
        }
        result
    }
}

/// Settings → Files → Keep version history.
pub fn settings_ui(ui: &mut egui::Ui, s: &mut HistorySettings, usage: &mut Option<(u64, usize)>, confirm_clear: &mut bool) {
    ui.label(RichText::new("Keep version history").strong());
    ui.add(egui::Label::new(RichText::new("Keeps periodic snapshots of saved documents on this computer, browsable with Recover Previous Version. Standard keeps up to 30 days within modest disk caps. Extended keeps up to 90 days with much larger caps and can use several gigabytes of disk space. Custom lets you set the per-document and total disk caps yourself.").small()).wrap());
    for (t, label) in [
        (Tier::Off, "Off — keep no version snapshots"),
        (Tier::Standard, "Standard — up to 30 days, capped at 500 MB (default)"),
        (Tier::Extended, "Extended — up to 90 days, capped at 2 GB"),
        (Tier::Custom, "Custom — up to 90 days, caps of your choosing"),
    ] {
        ui.radio_value(&mut s.tier, t, label);
    }
    if s.tier == Tier::Custom {
        ui.horizontal(|ui| {
            ui.label("Per-document cap");
            ui.add(egui::DragValue::new(&mut s.doc_cap_mb).range(0..=1_000_000).suffix(" MB"));
            ui.label("Total cap");
            ui.add(egui::DragValue::new(&mut s.total_cap_mb).range(0..=10_000_000).suffix(" MB"));
            ui.weak("0 = no cap");
        });
    }
    let root = history_root();
    if usage.is_none() {
        *usage = Some(root.as_deref().map(history::usage).unwrap_or((0, 0)));
    }
    let (bytes, n) = usage.unwrap();
    let mb = bytes as f64 / (1024.0 * 1024.0);
    ui.label(if n == 0 {
        "No version snapshots stored yet.".to_string()
    } else {
        format!("Currently using {} MB across {n} snapshot{}.", if mb >= 100.0 { format!("{}", mb.round()) } else { format!("{mb:.1}") }, if n == 1 { "" } else { "s" })
    });
    if *confirm_clear {
        ui.horizontal(|ui| {
            ui.label("Delete every stored version snapshot? Documents themselves are not affected.");
            if ui.button("Delete").clicked() {
                if let Some(r) = &root {
                    history::clear(r);
                }
                *usage = None;
                *confirm_clear = false;
            }
            if ui.button("Cancel").clicked() {
                *confirm_clear = false;
            }
        });
    } else if ui.button("Clear version history").clicked() {
        *confirm_clear = true;
    }
}
