//! Downfile (`downfile-open.ts`, `downfile-window.ts`): the canon file,
//! read-only, on the left; your copy on the right, changed only by the
//! merges you accept. Compare documents uses the same window with an unsaved
//! copy on the right. The comparing itself is `cardmirror_core::downfile`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cardmirror_core::downfile::{self, Change, ChangeKind, Diff, Item, Ranges, RowMark, KINDS};
use cardmirror_core::{Doc, Kind};
use eframe::egui::{self, pos2, vec2, Color32, FontId, Rect, RichText, Stroke, StrokeKind, ViewportCommand as Cmd};

use super::{App, Format, Tab};
use crate::chrome::{self, Tokens};
use crate::dlg;
use crate::editor::markers::{self, Bar, Look};
use crate::editor::Editor;

/// The two files being picked for a Downfile.
#[derive(Default)]
pub(super) struct Pick {
    /// The canon, then your copy: each its path, or why it can't be used.
    files: [Option<Result<PathBuf, String>>; 2],
}

pub(super) struct Window {
    id: u64,
    compare: bool,
    from: (String, PathBuf),
    canon: Editor,
    items: Vec<Item>,
    /// Your copy, as any open document is kept.
    pub(super) tab: Tab,
    diff: Diff,
    /// Your copy's change count when it was compared.
    seen: Option<u64>,
    dismissed: HashSet<String>,
    formatting: bool,
    words: HashMap<String, (Ranges, Ranges)>,
    /// What the markers were built for; None: build them again.
    marked: bool,
    failed: Option<String>,
    nav: [HashMap<usize, RowMark>; 2],
    opened: HashSet<String>,
    folded: HashSet<String>,
    level: u8,
    legend: bool,
    at: Option<usize>,
    said: Option<(String, f64)>,
    /// Asking what to do with unsaved merges; and answered.
    pub(super) asking: bool,
    pub(super) let_go: bool,
    gone: bool,
}

fn viewport_id(id: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("downfile", id))
}

/// Compare documents puts the same things in its own words (`dfText`).
fn words(compare: bool, s: &str) -> String {
    if !compare {
        return s.to_string();
    }
    let mut out = s.to_string();
    for (a, b) in [("The canon's", "The left file's"), ("the canon's", "the left file's"), ("The canon", "The left file"), ("the canon", "the left file"), ("Your copy", "The merged copy"), ("your copy", "the merged copy"), ("My copy", "The merged copy"), ("my copy", "the merged copy")] {
        out = out.replace(a, b);
    }
    out
}

/// A bar's buttons: label, tip, look.
fn buttons(kind: ChangeKind) -> &'static [(&'static str, &'static str, Look)] {
    match kind {
        ChangeKind::Added => &[("Add to my copy", "Insert this where the canon has it", Look::Primary)],
        ChangeKind::Removed => &[("Remove from my copy", "Delete this from your copy. Never done by Accept all.", Look::Danger)],
        ChangeKind::Changed => &[
            ("Use the canon's", "Replace your version with the canon's (your highlighting on it is lost)", Look::Primary),
            ("Keep both", "Leave yours and insert the canon's version after it", Look::Plain),
        ],
        ChangeKind::Format => &[("Use the canon's", "Replace your version with the canon's formatting", Look::Primary)],
        ChangeKind::Moved => &[("Move it", "Move this to where the canon has it", Look::Primary)],
    }
}

fn title(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "In the canon, not in your copy",
        ChangeKind::Removed => "Only in your copy",
        ChangeKind::Changed => "Different in the canon",
        ChangeKind::Format => "Formatting differs",
        ChangeKind::Moved => "In a different place in the canon",
    }
}

impl Window {
    fn new(id: u64, compare: bool, from: (String, PathBuf), canon: Doc, tab: Tab, level: u8) -> Window {
        let items = downfile::items(&canon);
        let mut canon = Editor::new(canon, egui::Id::new(("downfile-canon", id)));
        canon.read_only = true;
        let mut w = Window { id, compare, from, canon, items, tab, diff: Diff::default(), seen: None, dismissed: HashSet::new(), formatting: false, words: HashMap::new(), marked: false, failed: None, nav: Default::default(), opened: HashSet::new(), folded: HashSet::new(), level, legend: false, at: None, said: None, asking: false, let_go: false, gone: false };
        w.tab.editor.read_only = true;
        w.refresh();
        w
    }

    pub(super) fn viewport(&self) -> egui::ViewportId {
        viewport_id(self.id)
    }

    fn say(&mut self, s: &str, now: f64) {
        self.said = Some((s.to_string(), now + 4.0));
    }

    fn text(&self, s: &str) -> String {
        words(self.compare, s)
    }

    /// Compare again if your copy changed.
    fn refresh(&mut self) {
        let doc = &self.tab.editor.doc;
        if self.seen != Some(self.tab.editor.changes) {
            self.seen = Some(self.tab.editor.changes);
            self.diff = downfile::diff_items(self.items.clone(), downfile::items(doc));
            self.words.clear();
            self.marked = false;
        }
    }

    fn shows(&self, c: &Change) -> bool {
        !self.dismissed.contains(&c.key) && (c.kind != ChangeKind::Format || self.formatting)
    }

    fn visible(&self) -> impl Iterator<Item = (usize, &Change)> {
        self.diff.changes.iter().enumerate().filter(|(_, c)| self.shows(c))
    }

    /// Rebuild both documents' markers and both outlines'.
    fn mark(&mut self) {
        let shown: Vec<usize> = self.visible().map(|(i, _)| i).collect();
        for &i in &shown {
            let c = &self.diff.changes[i];
            if c.kind == ChangeKind::Changed && !self.words.contains_key(&c.key) {
                let w = downfile::word_diff(&self.canon.doc, self.diff.from[c.from[0]].paras.clone(), &self.tab.editor.doc, self.diff.to[c.to[0]].paras.clone());
                self.words.insert(c.key.clone(), w);
            }
        }
        let bar = |i: usize, c: &Change, para: usize, tip: &str| {
            let more = c.from.len().max(c.to.len());
            let more = if more > 1 { format!(" (+{} more)", more - 1) } else { String::new() };
            let mut buttons: Vec<_> = buttons(c.kind).iter().map(|(l, t, k)| (self.text(l), self.text(t), *k)).collect();
            buttons.push(("Dismiss".into(), "Hide this difference until the window closes".into(), Look::Plain));
            Bar { change: i, para, kind: c.kind, text: format!("{}: {}{more}", self.text(title(c.kind)), c.label), tip: self.text(tip), buttons, failed: self.failed.as_ref() == Some(&c.key) }
        };
        let mut sides = [markers::Markers::default(), markers::Markers::default()];
        for &i in &shown {
            let c = &self.diff.changes[i];
            let place = match c.kind {
                ChangeKind::Added => c.after.map_or(0, |a| self.diff.to[a].paras.end),
                _ => self.diff.to[c.to[0]].paras.start,
            };
            sides[1].bars.push(bar(i, c, place, "Show this in the canon"));
            // The actions for new material sit on the material itself too.
            if c.kind == ChangeKind::Added {
                sides[0].bars.push(bar(i, c, self.diff.from[c.from[0]].paras.start, "Show where this goes in your copy"));
            }
            sides[0].items.extend(c.from.iter().map(|f| (self.diff.from[*f].paras.clone(), c.kind)));
            sides[1].items.extend(c.to.iter().map(|t| (self.diff.to[*t].paras.clone(), c.kind)));
            if let Some((a, b)) = self.words.get(&c.key) {
                sides[0].words.extend(a.iter().map(|r| (r.0, r.1, Color32::from_rgba_unmultiplied(46, 160, 67, 97))));
                sides[1].words.extend(b.iter().map(|r| (r.0, r.1, Color32::from_rgba_unmultiplied(248, 81, 73, 77))));
            }
        }
        for (ed, mut m) in [&mut self.canon, &mut self.tab.editor].into_iter().zip(sides) {
            m.bars.sort_by_key(|b| b.para);
            if let Some(old) = ed.markers.take() {
                (m.reveal, m.flash) = (old.reveal, old.flash);
            }
            ed.markers = Some(Box::new(m));
        }
        let changes = || shown.iter().map(|i| &self.diff.changes[*i]);
        self.nav = [downfile::nav_marks(&self.diff, changes(), true), downfile::nav_marks(&self.diff, changes(), false)];
        self.marked = true;
    }

    /// Bring a difference into view in the canon or in your copy.
    fn reveal(&mut self, i: usize, canon: bool, now: f64) {
        let c = &self.diff.changes[i];
        let all = if canon { &self.diff.from } else { &self.diff.to };
        let item = if canon { c.from.first().copied() } else { c.to.first().copied().or(c.after) };
        let paras = match item {
            Some(k) => all[k].paras.clone(),
            None if canon => {
                let m = self.text("This is only in your copy; the canon has nothing to show.");
                return self.say(&m, now);
            }
            None => 0..1,
        };
        let ed = if canon { &mut self.canon } else { &mut self.tab.editor };
        if let Some(m) = &mut ed.markers {
            m.reveal = Some(paras.start);
            m.flash = Some((paras, now + 0.9));
        }
    }

    fn step(&mut self, by: isize, now: f64) {
        let list: Vec<usize> = self.visible().map(|(i, _)| i).collect();
        if list.is_empty() {
            return;
        }
        let n = list.len() as isize;
        let k = (self.at.map_or(if by > 0 { -1 } else { 0 }, |a| a as isize) + by).rem_euclid(n) as usize;
        self.at = Some(k);
        if !self.diff.changes[list[k]].from.is_empty() {
            self.reveal(list[k], true, now);
        }
        self.reveal(list[k], false, now);
    }

    fn accept(&mut self, i: usize, keep_both: bool) -> bool {
        let c = &self.diff.changes[i];
        let ed = &self.tab.editor;
        let Some(paras) = downfile::accept(&ed.doc, &self.canon.doc, &self.diff, c, keep_both) else {
            self.failed = Some(c.key.clone());
            self.marked = false;
            return false;
        };
        let at = match c.kind {
            ChangeKind::Added | ChangeKind::Moved => c.after.map_or(0, |a| self.diff.to[a].paras.end),
            _ => self.diff.to[c.to[0]].paras.start,
        };
        self.tab.editor.merge_in(paras, at);
        self.refresh();
        true
    }

    /// Accept every difference on show of these kinds, in this part of the
    /// canon. Never what is only in your copy.
    fn accept_all(&mut self, kinds: &[ChangeKind], section: Option<std::ops::Range<usize>>) -> usize {
        let (mut done, mut tried) = (0, HashSet::new());
        loop {
            let next = self.visible().find(|(_, c)| c.kind != ChangeKind::Removed && kinds.contains(&c.kind) && !tried.contains(&c.key) && section.as_ref().is_none_or(|s| s.contains(&c.from[0]))).map(|(i, _)| i);
            let Some(i) = next else { return done };
            tried.insert(self.diff.changes[i].key.clone());
            done += self.accept(i, false) as usize;
        }
    }

    /// The canon's items in the section your copy's cursor is in.
    fn section_at_cursor(&self) -> Option<std::ops::Range<usize>> {
        let head = self.tab.editor.sel.from().para;
        let mine = self.diff.to.partition_point(|it| it.paras.start <= head);
        let from = &self.diff.from;
        let mut start = (0..mine).rev().find_map(|i| self.diff.partner_of_to[i])?;
        while start > 0 && from[start].level > 3 {
            start -= 1;
        }
        let level = from[start].level.min(3);
        let end = (start + 1..from.len()).find(|i| from[*i].level <= level).unwrap_or(from.len());
        Some(start..end)
    }

    fn accept_menu(&mut self, choice: usize, now: f64) {
        use ChangeKind::*;
        let kinds: Vec<ChangeKind> = match choice {
            0 => vec![Added],
            1 => vec![Changed],
            2 => vec![Moved],
            3 if !self.formatting => return self.say("Turn on \"Formatting\" first to see what would change.", now),
            3 => vec![Format],
            _ => vec![Added, Changed, Moved, Format],
        };
        let section = if choice == 5 {
            let Some(s) = self.section_at_cursor() else {
                let m = self.text("Put the cursor in a section the canon also has.");
                return self.say(&m, now);
            };
            Some(s)
        } else {
            None
        };
        let n = self.accept_all(&kinds, section);
        self.say(&if n == 0 { "Nothing to accept there.".into() } else { format!("Accepted {n} {}. Undo steps back through them.", if n == 1 { "difference" } else { "differences" }) }, now);
    }

    fn summary(&self) -> String {
        let mut n = [0usize; 5];
        self.visible().for_each(|(_, c)| n[c.kind as usize] += 1);
        let names = ["new", "changed", "moved", "formatting", if self.compare { "only in the merged copy" } else { "only in your copy" }];
        let parts: Vec<String> = n.iter().zip(names).filter(|(n, _)| **n > 0).map(|(n, w)| format!("{n} {w}")).collect();
        if parts.is_empty() { "No differences".into() } else { parts.join(" · ") }
    }

    /// What a heading is folded by: the same on both sides for a pair.
    fn fold_key(&self, canon: bool, para: usize) -> String {
        let all = if canon { &self.diff.from } else { &self.diff.to };
        let i = all.partition_point(|it| it.paras.start < para);
        let pair = if canon { Some(i) } else { self.diff.partner_of_to.get(i).copied().flatten() };
        pair.map_or_else(|| format!("m{}", all.get(i).map(|it| it.id.clone().unwrap_or_else(|| it.title.clone())).unwrap_or_default()), |p| format!("c{p}"))
    }

    /// One side's outline: depth buttons, then its headings in the colors of
    /// what differs, each section with a count. Returns where to jump.
    fn outline(&mut self, ui: &mut egui::Ui, full: Rect, canon: bool) {
        let t = chrome::tokens_ui(ui);
        let id = (self.id, canon);
        ui.painter().rect_filled(full, 0.0, t.surface);
        ui.painter().vline(full.max.x - 0.5, full.y_range(), Stroke::new(1.0_f32, t.divider));
        let band = Rect::from_min_size(full.min, vec2(full.width() - 1.0, 42.6));
        ui.painter().rect_filled(band, 0.0, t.surface_soft);
        ui.painter().hline(band.x_range(), band.max.y - 0.5, Stroke::new(1.0_f32, t.divider));
        for (lvl, name) in [(1u8, "Pocket"), (2, "Hat"), (3, "Block"), (4, "Tag")] {
            let r = Rect::from_min_size(full.min + vec2(16.0 + 28.6 * (lvl - 1) as f32, 8.0), vec2(25.6, 25.6));
            let resp = ui.interact(r, egui::Id::new(("df-depth", id, lvl)), egui::Sense::click());
            let on = self.level == lvl;
            let (fill, line, ink) = if on {
                let c = if resp.hovered() { t.accent_hover } else { t.accent };
                (c, c, t.on_accent)
            } else if resp.hovered() {
                (t.hover, t.border, t.text)
            } else {
                (t.bg, t.border, t.text_secondary)
            };
            ui.painter().rect(r, 3.0, fill, Stroke::new(1.0_f32, line), StrokeKind::Inside);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, lvl.to_string(), FontId::proportional(12.0), ink);
            if resp.on_hover_text(format!("Show headings down to {name}")).clicked() {
                self.level = lvl;
                self.opened.clear();
                self.folded.clear();
            }
        }
        let doc = if canon { &self.canon.doc } else { &self.tab.editor.doc };
        let all = doc.outline();
        // Everything under a folded heading is left out.
        let mut rows: Vec<(cardmirror_core::OutlineItem, bool, bool, String)> = Vec::new();
        let mut below: Option<u8> = None;
        for (i, it) in all.iter().enumerate() {
            if below.is_some_and(|l| it.level > l) {
                continue;
            }
            below = None;
            let kids = all.get(i + 1).is_some_and(|n| n.level > it.level);
            let key = self.fold_key(canon, it.para);
            let shut = if it.level >= self.level { !self.opened.contains(&key) } else { self.folded.contains(&key) };
            if shut && kids {
                below = Some(it.level);
            }
            rows.push((it.clone(), kids, shut, key));
        }
        let marks = &self.nav[canon as usize ^ 1];
        let (mut jump, mut fold) = (None, None);
        let night = ui.visuals().dark_mode;
        let list = Rect::from_min_max(pos2(full.min.x, band.max.y + 6.0), pos2(full.max.x - 1.0, full.max.y));
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt(("df-list", id)));
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        lui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt(("df-outline", id)).auto_shrink([false, false]).show_rows(&mut lui, 23.0, rows.len(), |ui, range| {
            for (it, kids, shut, key) in &rows[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter().clone();
                let mark = marks.get(&it.para);
                if resp.hovered() {
                    p.rect_filled(r, 0.0, t.hover);
                }
                if let Some(k) = mark.and_then(|m| m.own) {
                    let (c, _) = markers::color(k);
                    p.rect_filled(r, 0.0, c.gamma_multiply(if matches!(k, ChangeKind::Added | ChangeKind::Changed) { 0.1 } else { 0.08 }));
                    p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, c);
                }
                let mut right = r.max.x - 12.0;
                let total: usize = mark.map_or(0, |m| m.inside.iter().sum());
                if total > 0 {
                    // `.pmd-df-nav-badge`: a dot for each kind inside, then how many.
                    let kinds: Vec<ChangeKind> = KINDS.into_iter().filter(|k| mark.unwrap().inside[*k as usize] > 0).collect();
                    let g = p.layout_no_wrap(total.to_string(), FontId::new(10.88, chrome::bold_family()), t.text_muted);
                    let w = 9.0 + kinds.len() as f32 * 8.0 + 2.0 + g.size().x;
                    let b = Rect::from_center_size(pos2(right - w / 2.0, r.center().y), vec2(w, 16.7));
                    p.rect(b, 8.35, t.bg, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
                    for (i, k) in kinds.iter().enumerate() {
                        p.circle_filled(pos2(b.min.x + 8.0 + i as f32 * 8.0, b.center().y), 3.0, markers::color(*k).0);
                    }
                    p.galley(pos2(b.max.x - 5.0 - g.size().x, b.center().y - g.size().y / 2.0), g, t.text_muted);
                    right = b.min.x - 4.0;
                }
                let (size, family, ink) = match it.level {
                    1 => (15.2, chrome::heavy_family(), t.text),
                    2 => (14.4, chrome::bold_family(), t.text),
                    3 => (13.6, egui::FontFamily::Name(crate::fonts::UI_MEDIUM.into()), t.text),
                    _ if it.kind == Kind::Analytic => (13.6, egui::FontFamily::Proportional, if night { Color32::from_rgb(0x8a, 0xa9, 0xd1) } else { Color32::from_rgb(0x1f, 0x38, 0x64) }),
                    _ => (13.6, egui::FontFamily::Proportional, t.text_muted),
                };
                let name = if it.title.trim().is_empty() { format!("({})", it.kind.label()) } else { it.title.trim().to_string() };
                let x = r.min.x + [29.6, 41.1, 52.5, 64.5][(it.level as usize - 1).min(3)];
                let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::new(size, family), ink);
                job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
                let g = p.layout_job(job);
                p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, ink);
                if *kids {
                    let c = Rect::from_center_size(pos2(r.min.x + 20.0 + 12.0 * (it.level as f32 - 1.0), r.center().y), vec2(14.0, r.height()));
                    let cr = ui.interact(c, egui::Id::new(("df-fold", id, it.para)), egui::Sense::click()).on_hover_text(if *shut { "Expand" } else { "Collapse" });
                    chrome::paint_icon(ui, c.center(), size * 0.7, if *shut { "chevron-right" } else { "chevron-down" }, if cr.hovered() { t.text } else { t.text_faint });
                    if cr.clicked() {
                        fold = Some((key.clone(), it.level));
                    }
                }
                if resp.clicked() {
                    jump = Some(it.para);
                }
            }
        });
        if let Some((key, level)) = fold {
            let set = if level >= self.level { &mut self.opened } else { &mut self.folded };
            if !set.remove(&key) {
                set.insert(key);
            }
        }
        if let Some(p) = jump {
            if canon { &mut self.canon } else { &mut self.tab.editor }.jump_to(p);
        }
    }

    /// The bar along the top. Returns Save, Undo or Redo when pressed.
    fn bar(&mut self, ui: &mut egui::Ui, full: Rect, now: f64) -> Option<&'static str> {
        let t = chrome::tokens_ui(ui);
        ui.painter().rect_filled(full, 0.0, t.surface_soft);
        ui.painter().hline(full.x_range(), full.max.y - 0.5, Stroke::new(1.0_f32, t.border));
        let mut out = None;
        let mid = full.center().y;
        let size = 13.12;
        // Right to left: the tools, then whatever is left for the names.
        let mut x = full.max.x - 9.6;
        let none = self.visible().next().is_none();
        let can = |ui: &egui::Ui, s: &str| ui.fonts(|f| f.layout_no_wrap(s.into(), FontId::proportional(size), t.text));
        let wid = self.id;
        let tool = |ui: &mut egui::Ui, x: &mut f32, label: &str, tip: &str, on: bool| {
            let g = can(ui, label);
            let r = Rect::from_min_max(pos2(*x - g.size().x - 19.6, mid - 12.0), pos2(*x, mid + 12.0));
            let resp = ui.interact(r, egui::Id::new(("df-tool", wid, label)), if on { egui::Sense::click() } else { egui::Sense::hover() });
            let fade = |c: Color32| if on { c } else { c.gamma_multiply(0.45) };
            ui.painter().rect(r, 4.0, if on && resp.hovered() { t.hover } else { t.bg }, Stroke::new(1.0_f32, fade(t.border)), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, fade(t.text));
            *x = r.min.x - 8.0;
            resp.on_hover_text(tip)
        };
        let key = if cfg!(target_os = "macos") { "\u{2318}" } else { "Ctrl+" };
        let shift = if cfg!(target_os = "macos") { "\u{21e7}\u{2318}Z" } else { "Ctrl+Shift+Z" };
        let (save, tip) = if self.compare { ("Save as…", format!("Save the merged copy as a new file ({key}S). Neither compared file changes.")) } else { ("Save", format!("Save your copy ({key}S)")) };
        if tool(ui, &mut x, save, &tip, true).clicked() {
            out = Some("save");
        }
        if tool(ui, &mut x, "Redo", &format!("Redo ({shift})"), true).clicked() {
            out = Some("redo");
        }
        if tool(ui, &mut x, "Undo", &format!("Undo the last merge ({key}Z)"), true).clicked() {
            out = Some("undo");
        }
        // Formatting: a tick box and its label.
        let g = can(ui, "Formatting");
        let r = Rect::from_min_max(pos2(x - g.size().x - 20.0, mid - 12.0), pos2(x, mid + 12.0));
        let resp = ui.interact(r, egui::Id::new(("df-formatting", self.id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        {
            let mut on = self.formatting;
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(pos2(r.min.x + 7.0, mid), vec2(14.0, 14.0))));
            if chrome::checkbox(&mut c, &mut on).changed() | resp.clicked() {
                self.formatting = !self.formatting;
                self.marked = false;
            }
        }
        ui.painter().galley(pos2(r.min.x + 20.0, mid - g.size().y / 2.0), g, t.text);
        resp.on_hover_text("Also show cards whose words match but whose highlighting, underlining or sizes differ");
        x = r.min.x - 8.0;
        let tip = self.text("Apply many differences at once. What is only in your copy is never removed this way.");
        let accept = tool(ui, &mut x, "Accept…", &tip, !none);
        let labels: Vec<String> = ["Add everything new", "Use the canon's for everything changed", "Move everything that moved", "Use the canon's formatting everywhere", "All of the above", "All of the above, in the section at my cursor"].iter().map(|s| self.text(s)).collect();
        let mut chose = None;
        egui::Popup::menu(&accept).show(|ui| {
            chrome::menu_look(ui);
            for (i, l) in labels.iter().enumerate() {
                if chrome::menu_item(ui, l, "", true).clicked() {
                    chose = Some(i);
                    ui.close();
                }
            }
        });
        if tool(ui, &mut x, "Next ▶", "Go to the next difference", !none).clicked() {
            self.step(1, now);
        }
        if tool(ui, &mut x, "◀ Previous", "Go to the previous difference", !none).clicked() {
            self.step(-1, now);
        }
        let g = ui.painter().layout_no_wrap(self.summary(), FontId::new(size, egui::FontFamily::Name(crate::fonts::UI_DIGITS.into())), t.text_muted);
        x -= g.size().x;
        ui.painter().galley(pos2(x, mid - g.size().y / 2.0), g, t.text_muted);
        // The "i", then the names.
        let i = Rect::from_center_size(pos2(full.min.x + 9.6 + 11.2, mid), vec2(22.4, 22.4));
        let resp = ui.interact(i, egui::Id::new(("df-legend", self.id)), egui::Sense::click());
        let lit = resp.hovered() || self.legend;
        ui.painter().circle(i.center(), 11.0, if lit { t.hover } else { t.bg }, Stroke::new(1.0_f32, t.border));
        ui.painter().text(i.center(), egui::Align2::CENTER_CENTER, "i", FontId::new(13.6, chrome::ui_face(false, true)), if lit { t.text } else { t.text_muted });
        let button = resp.on_hover_text("What the colors mean");
        let pressed = button.clicked();
        if pressed {
            self.legend = !self.legend;
        }
        if self.legend {
            self.legend_panel(ui.ctx(), pos2(full.min.x + 8.0, full.max.y + 4.0), &t, pressed);
        }
        let start = i.max.x + 12.0;
        let room = (x - 12.0 - start).max(0.0);
        let mine = if self.tab.title.is_empty() { "Untitled" } else { &self.tab.title };
        let (a, b) = if self.compare { (format!("Comparing: {}", self.from.0), format!("With: {mine} (a copy: merges go here)")) } else { (format!("Downfile from: {}", self.from.0), format!("Downfile to: {mine}")) };
        let tips = [format!("{} {}", self.from.1.display(), if self.compare { "(only read, never changed)" } else { "(the canon; read-only)" }), self.tab.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()];
        let mut nx = start;
        let wide: Vec<f32> = [&a, &b].iter().map(|s| ui.fonts(|f| f.layout_no_wrap(s.to_string(), FontId::new(size, chrome::bold_family()), t.text)).size().x).collect();
        // Both shrink in proportion when they don't fit.
        let share = ((room - 16.0) / (wide[0] + wide[1]).max(1.0)).min(1.0);
        for (k, s) in [a, b].into_iter().enumerate() {
            let w = (wide[k] * share).ceil() + 0.5;
            let mut job = egui::text::LayoutJob::simple_singleline(s, FontId::new(size, chrome::bold_family()), t.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(4.0));
            let g = ui.painter().layout_job(job);
            let r = Rect::from_min_size(pos2(nx, mid - g.size().y / 2.0), g.size());
            if room > 40.0 {
                ui.painter().galley(r.min, g, t.text);
                let resp = ui.interact(r, egui::Id::new(("df-name", self.id, k)), egui::Sense::hover());
                if !tips[k].is_empty() {
                    resp.on_hover_text(&tips[k]);
                }
            }
            nx += w + 16.0;
        }
        if let Some(c) = chose {
            self.accept_menu(c, now);
        }
        out
    }

    fn legend_panel(&mut self, ctx: &egui::Context, at: egui::Pos2, t: &Tokens, fresh: bool) {
        let r = egui::Area::new(egui::Id::new(("df-legend-panel", self.id))).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(t.bg).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(6).inner_margin(egui::Margin::symmetric(11, 10)).shadow(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(46) }).show(ui, |ui| {
                ui.set_width(330.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 5.6);
                for (k, name, what) in [
                    (ChangeKind::Added, "Green", "In the canon, not in your copy."),
                    (ChangeKind::Changed, "Amber", "The same card with different words. The differing words are marked on both sides."),
                    (ChangeKind::Moved, "Blue", "The same item, in a different place."),
                    (ChangeKind::Format, "Violet", "The same words with different formatting. Shown only with Formatting ticked."),
                    (ChangeKind::Removed, "Red", "Only in your copy. Never removed by Accept."),
                ] {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(11.2, 14.0), egui::Sense::hover());
                        ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(0.0, 3.0), vec2(11.2, 11.2)), 2.0, markers::color(k).0);
                        let mut j = egui::text::LayoutJob::default();
                        j.append(&format!("{name}. "), 0.0, chrome::fmt(12.8, true, t.text));
                        j.append(&self.text(what), 0.0, chrome::fmt(12.8, false, t.text));
                        ui.add(egui::Label::new(j).wrap());
                    });
                }
                ui.separator();
                ui.add(egui::Label::new(RichText::new("The same colors mark the rows of both outlines. A count beside a heading is how many differences its section holds.").size(12.8).color(t.text_muted)).wrap());
            });
        });
        let away = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.response.rect.contains(p)));
        if away || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.legend = false;
        }
    }
}

impl App {
    /// Unsaved merges in a Downfile or Compare window.
    pub(super) fn downfile_unsaved(&self) -> bool {
        self.downfiles.iter().any(|w| w.tab.editor.dirty && !w.let_go)
    }

    /// The Downfile window that has this file, either side of it: brought
    /// forward, since the file can't be open anywhere else meanwhile.
    pub(super) fn downfile_has(&mut self, path: &Path, ctx: Option<&egui::Context>) -> bool {
        let has = |w: &&Window| !w.compare && (w.from.1 == path || w.tab.path.as_deref() == Some(path));
        let Some(at) = self.downfiles.iter().find(has).map(Window::viewport) else { return false };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.status = Some((format!("\u{201c}{name}\u{201d} is open in a Downfile window. Close that window first."), f64::MAX));
        if let Some(ctx) = ctx {
            ctx.send_viewport_cmd_to(at, Cmd::Focus);
        }
        true
    }

    fn open_somewhere(&self, path: &Path) -> bool {
        self.all_tabs().any(|t| t.path.as_deref() == Some(path)) || self.downfiles.iter().any(|w| w.from.1 == path || w.tab.path.as_deref() == Some(path))
    }

    /// `openDownfileDialog`: which file is the canon, and which is yours.
    pub(super) fn downfile_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut pick) = self.downfile_pick.take() else { return };
        let t = chrome::tokens(ctx);
        let (mut choose, mut go) = (None, false);
        let open = chrome::route_dialog(ctx, "downfile", 576.0, |ui| {
            chrome::route_header(ui, "Downfile");
            ui.add(egui::Label::new(RichText::new("Bring changes from a canon file into your own copy. The two open side by side in a window of their own: the canon on the left, read-only, and your copy on the right, where you accept the differences you want. Neither file can be open anywhere else while that window is up.").size(13.6).line_height(Some(20.0)).color(t.text_secondary)).wrap());
            for (k, (label, hint)) in [("Downfile from", "The canon file. It is only read, never changed."), ("Downfile to", "Your copy. Accepted differences are made here; save it as you would any document.")].into_iter().enumerate() {
                egui::Frame::new().stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 9)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_width(ui.available_width());
                        ui.allocate_ui_with_layout(vec2(ui.available_width() - 100.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.4;
                            ui.label(chrome::bold(label).size(14.4).color(t.text));
                            let (text, color) = match &pick.files[k] {
                                None => (hint.to_string(), t.text_muted),
                                Some(Ok(p)) => (p.display().to_string(), t.text_muted),
                                Some(Err(e)) => (e.clone(), ui.visuals().error_fg_color),
                            };
                            ui.add(egui::Label::new(RichText::new(text).size(12.8).color(color)).wrap());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if dlg::btn(ui, "Choose…").clicked() {
                                choose = Some(k);
                            }
                        });
                    });
                });
            }
            let both = match &pick.files {
                [Some(Ok(a)), Some(Ok(b))] => Some(a != b),
                _ => None,
            };
            if both == Some(false) {
                ui.label(RichText::new("Choose two different files.").size(13.6).color(ui.visuals().error_fg_color));
            }
            let mut out = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                go = dlg::primary(ui, "Open Downfile window", both == Some(true), false).clicked();
                out = dlg::btn(ui, "Cancel").clicked();
            });
            !out && !go
        });
        if let Some(k) = choose {
            if let Some(p) = rfd::FileDialog::new().add_filter("CardMirror or Word documents", &["cmir", "docx"]).pick_file() {
                pick.files[k] = Some(if self.open_somewhere(&p) { Err(format!("\u{201c}{}\u{201d} is open in a CardMirror window. Close it there first.", p.file_name().unwrap_or_default().to_string_lossy())) } else { Ok(p) });
            }
        }
        if go {
            if let [Some(Ok(a)), Some(Ok(b))] = pick.files {
                self.open_downfile(a, b, false);
            }
        } else if open == Some(true) {
            self.downfile_pick = Some(pick);
        }
    }

    /// Open the window on a canon file and your copy, or (`compare`) on two
    /// files that both stay as they are.
    pub(super) fn open_downfile(&mut self, from: PathBuf, to: PathBuf, compare: bool) {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let read = |p: &Path| Self::read_doc_file(p, Format::of(p));
        let (canon, (mine, bytes)) = match (read(&from), read(&to)) {
            (Ok(a), Ok(b)) => (a.0, b),
            (Err(e), _) => return self.problem("Couldn't open a file", format!("{} could not open {}: {e}", if compare { "Compare documents" } else { "Downfile" }, name(&from))),
            (_, Err(e)) => return self.problem("Couldn't open a file", format!("{} could not open {}: {e}", if compare { "Compare documents" } else { "Downfile" }, name(&to))),
        };
        let (ed, format) = (Editor::new(mine, self.fresh_id()), Format::of(&to));
        let (id, uid) = (self.next_id, self.next_id);
        let title = if compare {
            let whole = name(&to);
            let (stem, ext) = whole.rsplit_once('.').unwrap_or((&whole, "docx"));
            format!("{stem} (merged).{ext}")
        } else {
            name(&to)
        };
        let mut tab = Tab::new(ed, (!compare).then(|| to.clone()), format, title, uid, false);
        if !compare {
            tab.disk_base = crate::disk::baseline_of(&to, &bytes);
        }
        self.downfiles.push(Window::new(id, compare, (name(&from), from), canon, tab, self.settings.outline_max_level));
    }

    /// Save, Undo or Redo in a Downfile window.
    fn downfile_run(&mut self, w: &mut Window, what: &str, ctx: &egui::Context, now: f64) -> bool {
        match what {
            "undo" => w.tab.editor.undo(),
            "redo" => w.tab.editor.redo(),
            _ => {
                // Saving goes the way every document's does, from the tab list.
                let idx = self.tabs.len();
                let blank = Tab::new(Editor::new(Doc::default(), egui::Id::new("downfile-saving")), None, w.tab.format, String::new(), 0, false);
                self.tabs.push(std::mem::replace(&mut w.tab, blank));
                let before = self.status.take();
                let ok = self.save(idx, w.compare && self.tabs[idx].path.is_none() || what == "save-as", ctx);
                w.tab = self.tabs.pop().expect("just added");
                if let Some((m, _)) = &self.status {
                    w.said = Some((m.clone(), now + 4.0));
                } else {
                    self.status = before;
                }
                return ok;
            }
        }
        true
    }

    /// Draw the Downfile windows, each in its own OS window.
    pub(super) fn downfile_windows(&mut self, ctx: &egui::Context) {
        if let Some((a, b)) = self.compare.window.take() {
            self.open_downfile(a, b, true);
        }
        let mut all = std::mem::take(&mut self.downfiles);
        for w in &mut all {
            // Only the test script draws it in the main window.
            if self.downfile_here {
                self.downfile_pass(ctx, w);
                continue;
            }
            let name = if w.compare { format!("Compare: {}", w.tab.title) } else { format!("Downfile: {}", w.tab.title) };
            let vb = egui::ViewportBuilder::default().with_title(name).with_inner_size([1500.0, 900.0]).with_min_inner_size([760.0, 420.0]);
            ctx.show_viewport_immediate(viewport_id(w.id), vb, |vctx, _| self.downfile_pass(vctx, w));
        }
        all.retain(|w| !w.gone);
        all.append(&mut self.downfiles);
        self.downfiles = all;
    }

    /// Recovery copies of unsaved merges, as other documents get.
    pub(super) fn downfile_recovery(&mut self) {
        for w in &mut self.downfiles {
            let t = &mut w.tab;
            if t.editor.dirty && t.recovery_changes != t.editor.changes {
                t.recovery_changes = t.editor.changes;
                self.jobs.recovery(t.uid, t.editor.changes, t.editor.doc.clone(), t.path.clone(), t.title.clone());
            }
        }
    }

    fn downfile_pass(&mut self, ctx: &egui::Context, w: &mut Window) {
        let now = ctx.input(|i| i.time);
        if ctx.input(|i| i.viewport().close_requested()) {
            if w.tab.editor.dirty && !w.let_go {
                ctx.send_viewport_cmd(Cmd::CancelClose);
                w.asking = true;
            } else {
                w.gone = true;
            }
        }
        // Taken before the documents see them: neither can be typed in.
        use egui::{Key, Modifiers};
        let run = (!w.asking)
            .then(|| {
                ctx.input_mut(|i| {
                    if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y) {
                        Some("redo")
                    } else if i.consume_key(Modifiers::COMMAND, Key::Z) {
                        Some("undo")
                    } else {
                        i.consume_key(Modifiers::COMMAND, Key::S).then_some("save")
                    }
                })
            })
            .flatten();
        if let Some(r) = run {
            self.downfile_run(w, r, ctx, now);
        }
        w.refresh();
        if !w.marked {
            w.mark();
        }
        let display = self.settings.display.clone();
        let t = chrome::tokens(ctx);
        let mut pressed = None;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ctx, |ui| {
            let full = ui.max_rect();
            let bar = full.with_max_y(full.min.y + 38.4);
            pressed = w.bar(ui, bar, now);
            let half = (full.width() / 2.0).round();
            for canon in [true, false] {
                let x = if canon { full.min.x } else { full.min.x + half };
                let side = Rect::from_min_max(pos2(x, bar.max.y), pos2(if canon { x + half } else { full.max.x }, full.max.y));
                let nav = (side.width() * 0.34).clamp(150.0, 260.0);
                w.outline(ui, side.with_max_x(side.min.x + nav), canon);
                let page = side.with_min_x(side.min.x + nav).with_max_x(side.max.x - if canon { 2.0 } else { 0.0 });
                ui.painter().rect_filled(page, 0.0, display.palette().page);
                if canon {
                    ui.painter().rect_filled(side.with_min_x(page.max.x), 0.0, t.border);
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(page).id_salt(("df-page", canon)));
                child.set_clip_rect(page.intersect(ui.clip_rect()));
                let ed = if canon { &mut w.canon } else { &mut w.tab.editor };
                ed.opts = self.tabs[0].editor.opts.clone();
                ed.ui(&mut child, &display, &mut self.clipboard);
            }
        });
        for canon in [true, false] {
            let ed = if canon { &mut w.canon } else { &mut w.tab.editor };
            let Some((i, button)) = ed.markers.as_mut().and_then(|m| m.pressed.take()) else { continue };
            // It is for the comparison that was drawn.
            if w.seen != Some(w.tab.editor.changes) || i >= w.diff.changes.len() {
                continue;
            }
            let last = buttons(w.diff.changes[i].kind).len();
            match button {
                None => w.reveal(i, !canon, now),
                Some(b) if b == last => {
                    w.dismissed.insert(w.diff.changes[i].key.clone());
                    w.marked = false;
                }
                Some(b) => {
                    w.accept(i, b == 1);
                }
            }
            ctx.request_repaint();
        }
        if let Some(r) = pressed {
            self.downfile_run(w, r, ctx, now);
            ctx.request_repaint();
        }
        if let Some((m, until)) = w.said.clone() {
            if now < until {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
                let r = ctx.screen_rect();
                egui::Area::new(egui::Id::new("df-said")).order(egui::Order::Tooltip).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(pos2(r.center().x, r.max.y - 24.0)).show(ctx, |ui| {
                    egui::Frame::new().fill(Color32::from_black_alpha(224)).corner_radius(4).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| ui.label(RichText::new(m).size(13.6).color(Color32::WHITE)));
                });
            } else {
                w.said = None;
            }
        }
        if w.asking {
            self.downfile_close(ctx, w, now);
        }
    }

    /// Closing with merges that were never saved.
    fn downfile_close(&mut self, ctx: &egui::Context, w: &mut Window, now: f64) {
        let q = format!("\"{}\" has unsaved changes. Save before closing?", w.tab.title);
        let save = ("Save", "Write to the existing file, then close.");
        let rest = [("Save As…", "Pick a location, then close."), ("Don't save", "Discard changes and close.")];
        let cards: Vec<_> = w.tab.path.is_some().then_some(save).into_iter().chain(rest).collect();
        let Some(answer) = chrome::ask(ctx, "downfile-close", &q, "", &cards, "Cancel") else { return };
        w.asking = false;
        let close = match answer.map(|i| cards[i].0) {
            None => {
                self.cancel_quit();
                false
            }
            Some("Save") => self.downfile_run(w, "save", ctx, now),
            Some("Save As…") => self.downfile_run(w, "save-as", ctx, now),
            Some(_) => {
                crate::persist::clear_recovery(w.tab.uid);
                true
            }
        };
        if close {
            w.let_go = true;
            w.gone = true;
        } else {
            self.cancel_quit();
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// For the test script: what `downfile …` lines do.
    pub(super) fn downfile_script(&mut self, what: &str) {
        if what == "here" {
            self.downfile_here = true;
        }
        if what == "open" {
            self.downfile_pick = Some(Pick::default());
        }
        let Some(mut w) = self.downfiles.pop() else { return };
        match what.split_once(' ').unwrap_or((what, "")) {
            ("accept", n) => w.accept_menu(n.parse().unwrap_or(4), 0.0),
            ("next", _) => w.step(1, 0.0),
            ("formatting", _) => {
                w.formatting = true;
                w.marked = false;
            }
            ("legend", _) => w.legend = true,
            ("undo", _) => w.tab.editor.undo(),
            ("close", _) => w.asking = true,
            _ => {}
        }
        self.downfiles.push(w);
    }
}
