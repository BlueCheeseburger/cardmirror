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
use crate::{chrome, dlg};
use eframe::egui::{self, Color32, Rect};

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
        let mut close = false;
        let mut open_copy: Option<usize> = None;
        let mut select: Option<usize> = None;
        let n = o.entries.len();
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            select = Some(o.selected.map_or(0, |s| (s + 1).min(n - 1)));
        } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            select = Some(o.selected.map_or(0, |s| s.saturating_sub(1)));
        }
        let t = crate::chrome::tokens(ctx);
        let paper = display.palette().page;
        let ((), open) = dlg::sheet(ctx, "history", "Recover Previous Version", 16.8, dlg::wide(ctx, 1100.0, 760.0), |_| {}, |ui| {
            let full = ui.max_rect().shrink2(egui::vec2(20.0, 16.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::top_down(egui::Align::LEFT)));
            dlg::blurb(&mut ui, &format!(
                "“{}” — {n} saved version{}. Click a version to preview it. Opening a version makes a separate unsaved copy; the current document is not changed.",
                o.title,
                if n == 1 { "" } else { "s" }
            ));
            ui.add_space(5.0);
            let top = ui.cursor().min.y;
            let foot = full.max.y - 32.0;
            let list_r = Rect::from_min_max(egui::pos2(full.min.x, top), egui::pos2(full.min.x + 300.0_f32.min(full.width() * 0.4), foot - 14.0));
            let page_r = Rect::from_min_max(egui::pos2(list_r.max.x + 14.0, top), egui::pos2(full.max.x, foot - 14.0));
            let mut list = ui.new_child(egui::UiBuilder::new().id_salt("versions").max_rect(list_r));
            egui::ScrollArea::vertical().id_salt("versions").auto_shrink([false, false]).show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 6.4;
                for (i, e) in o.entries.iter().enumerate() {
                    let sel = o.selected == Some(i);
                    let (mut words, mut delta, mut missing) = ("…".to_string(), None, None);
                    match &o.digests[i] {
                        None => {}
                        Some(None) => words = "Unreadable version".into(),
                        Some(Some(st)) => {
                            words = format!("{} words · {} cards", cardmirror_core::readtime::format_number(st.words), cardmirror_core::readtime::format_number(st.cards));
                            if i + 1 == n {
                                delta = Some("Oldest kept version".to_string());
                            } else if let Some(Some(prev)) = &o.digests[i + 1] {
                                delta = Some(history::format_delta(&history::diff_stats(st, prev)));
                            }
                            let m = history::cards_missing_from(st, &o.current);
                            if m > 0 {
                                missing = Some(format!("{m} card{} not in current doc", if m == 1 { "" } else { "s" }));
                            }
                        }
                    }
                    let lines = 1 + delta.is_some() as u32 + missing.is_some() as u32;
                    let h = 7.0 + 22.0 + lines as f32 * 17.5 + 32.0 + 7.0;
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 6.0, h), egui::Sense::click());
                    let fill = if sel { t.accent_soft } else if resp.hovered() { t.hover } else { t.bg };
                    ui.painter().rect(r, 6.0, fill, egui::Stroke::new(1.0_f32, if sel { t.accent } else { t.border_soft }), egui::StrokeKind::Inside);
                    let x = r.min.x + 9.0;
                    let mut y = r.min.y + 7.0;
                    let prop = egui::FontFamily::Proportional;
                    let put = |x: f32, cy: f32, s: &str, px: f32, bold: bool, c: Color32, w: f32| {
                        let g = ui.fonts(|f| f.layout_job(chrome::css_job(s, px, if bold { chrome::bold_family() } else { prop.clone() }, c, 0.0, w)));
                        let sz = g.size();
                        ui.painter().galley(egui::pos2(x, cy - sz.y / 2.0), g, c);
                        sz.x
                    };
                    let cy = y + 9.0;
                    let mut tx = x + put(x, cy, &fmt_time(e.ts), 13.6, true, t.text, 180.0) + 7.0;
                    if let Some(tr) = e.trigger {
                        let g = ui.painter().layout_no_wrap(tr.label().to_string(), egui::FontId::proportional(10.9), t.text_secondary);
                        let c = Rect::from_min_size(egui::pos2(tx, cy - 8.0), egui::vec2(g.size().x + 12.0, 16.0));
                        ui.painter().rect_stroke(c, 8.0, egui::Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
                        ui.painter().galley(c.center() - g.size() / 2.0, g, t.text_secondary);
                        tx = c.max.x + 6.0;
                    }
                    let g = ui.painter().layout_no_wrap(history::format_size(e.size), egui::FontId::proportional(12.0), t.text_faint);
                    if r.max.x - 9.0 - g.size().x > tx {
                        ui.painter().galley(egui::pos2(r.max.x - 9.0 - g.size().x, cy - g.size().y / 2.0), g, t.text_faint);
                    }
                    y += 22.0;
                    let w = r.width() - 18.0;
                    put(x, y + 8.0, &words, 12.5, false, t.text_secondary, w);
                    y += 17.5;
                    if let Some(d) = &delta {
                        put(x, y + 8.0, d, 12.5, false, t.text_secondary, w);
                        y += 17.5;
                    }
                    if let Some(m) = &missing {
                        put(x, y + 8.0, m, 12.5, true, t.accent, w);
                        y += 17.5;
                    }
                    let g = ui.painter().layout_no_wrap("Open a copy".into(), egui::FontId::proportional(12.8), t.text);
                    let br = Rect::from_min_size(egui::pos2(x, y + 5.0), egui::vec2(g.size().x + 18.0, 24.0));
                    let b = ui.interact(br, ui.id().with(("open-copy", i)), egui::Sense::click());
                    ui.painter().rect(br, 4.0, if b.hovered() { t.hover } else { t.bg }, egui::Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
                    ui.painter().galley(br.center() - g.size() / 2.0, g, t.text);
                    if b.clicked() {
                        open_copy = Some(i);
                    } else if resp.clicked() {
                        select = Some(i);
                    }
                    if select == Some(i) {
                        resp.scroll_to_me(None);
                    }
                }
            });
            // The version pointed at: its headings, then its page.
            ui.painter().rect_stroke(page_r, 6.0, egui::Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
            let mut pane = ui.new_child(egui::UiBuilder::new().id_salt("version").max_rect(page_r));
            pane.set_clip_rect(page_r);
            match &mut o.preview {
                Some((_, Ok(ed))) => {
                    let ow = 240.0_f32.min(page_r.width() * 0.35);
                    let or = Rect::from_min_size(page_r.min, egui::vec2(ow, page_r.height()));
                    ui.painter().vline(or.max.x, page_r.y_range(), egui::Stroke::new(1.0_f32, t.border_soft));
                    let mut ou = pane.new_child(egui::UiBuilder::new().id_salt("version-outline").max_rect(or.shrink(6.0)));
                    let mut jump = None;
                    egui::ScrollArea::vertical().id_salt("version-outline").auto_shrink([false, false]).show(&mut ou, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for it in ed.doc.outline() {
                            let name = if it.title.trim().is_empty() { "(untitled)" } else { it.title.as_str() };
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 23.0), egui::Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, 4.0, t.hover);
                            }
                            let pad = 6.0 + it.level.saturating_sub(1) as f32 * 12.0;
                            let g = ui.fonts(|f| f.layout_job(chrome::css_job(name, 12.8, if it.level <= 3 { chrome::bold_family() } else { egui::FontFamily::Proportional }, t.text, 0.0, r.width() - pad - 6.0)));
                            ui.painter().galley(egui::pos2(r.min.x + pad, r.center().y - g.size().y / 2.0), g, t.text);
                            if resp.clicked() {
                                jump = Some(it.para);
                            }
                        }
                    });
                    if let Some(p) = jump {
                        ed.jump_to(p);
                    }
                    let dr = Rect::from_min_max(egui::pos2(or.max.x + 1.0, page_r.min.y), page_r.max);
                    dlg::page(&mut pane, dr.shrink(5.0), paper, |ui| {
                        let mut scratch = RichClipboard::default();
                        ed.ui(ui, display, &mut scratch);
                    });
                }
                other => {
                    pane.add_space(14.0);
                    pane.horizontal(|ui| {
                        ui.add_space(14.0);
                        dlg::blurb(ui, match other {
                            Some((_, Err(msg))) => msg.as_str(),
                            _ => "Select a version to preview it.",
                        });
                    });
                }
            }
            let fr = Rect::from_min_max(egui::pos2(full.min.x, foot), full.max);
            let mut f = ui.new_child(egui::UiBuilder::new().id_salt("foot").max_rect(fr).layout(egui::Layout::right_to_left(egui::Align::Center)));
            if dlg::primary(&mut f, "Close", true, false).clicked() {
                close = true;
            }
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
    for (t, label) in [
        (Tier::Off, "Off — keep no version snapshots"),
        (Tier::Standard, "Standard — up to 30 days, capped at 500 MB (default)"),
        (Tier::Extended, "Extended — up to 90 days, capped at 2 GB"),
        (Tier::Custom, "Custom — up to 90 days, caps of your choosing"),
    ] {
        ui.radio_value(&mut s.tier, t, label);
    }
    if s.tier == Tier::Custom {
        crate::chrome::setting_row(ui, "Per-document cap", None, |ui| {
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
        crate::chrome::setting_row(ui, "Delete every stored version snapshot? Documents themselves are not affected.", None, |ui| {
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
