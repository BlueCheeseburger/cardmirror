//! Dragging sections (`drag-controller.ts`, `nav-panel.ts`): headings out of
//! the outline, a card out of the page, or a card off the dropzone shelf,
//! onto an outline, a page, the shelf or someone in the Send list. A blue
//! line shows where they would land. Within a document they move, or are
//! copied with Ctrl (Option on a Mac) held; anywhere else they are copied.

use super::App;
use crate::chrome::{self, css_job, css_put};
use crate::editor::{sections, RichClipboard};
use cardmirror_core::{Kind, Para};
use eframe::egui::{self, pos2, vec2, Color32, Rect};
use std::ops::Range;

/// How near a drag has to come to a slot in the outline and in a page.
const NAV_BAND: f32 = 24.0;
const PAGE_BAND: f32 = 32.0;
/// A folded heading opens, and one opened this way folds again, after this long.
const FOLD_DELAY: f64 = 0.4;

#[derive(Clone, Copy, PartialEq)]
enum Target {
    /// Before this paragraph of a document.
    Doc(u64, usize),
    Shelf,
}

/// A folded heading opened by hovering over it: its document, its key, where
/// it is, whether it is past the outline's depth, and since when the pointer
/// has been elsewhere.
struct Opened {
    uid: u64,
    key: u64,
    para: usize,
    deep: bool,
    left: Option<f64>,
}

pub struct SectionDrag {
    pub win: u64,
    /// The document it came from (none: the shelf).
    uid: Option<u64>,
    /// Its sections in document order, each found again by its heading's id
    /// when the document changes under the drag.
    ranges: Vec<Range<usize>>,
    heads: Vec<Option<String>>,
    changes: u64,
    shelf: Vec<Para>,
    pub level: u8,
    /// A linked copy or live view is among them: it may go before any heading.
    pub any: bool,
    /// Out of search results: only the shelf and Send take it.
    pub absorb: bool,
    from_page: bool,
    label: String,
    /// The best place found this frame: how far off, what, and its line.
    best: Option<(f32, Target, Option<Rect>)>,
    hover: Option<(u64, f64)>,
    opened: Vec<Opened>,
}

/// The nearest slot within `band` of `y`, or the first or last when `y` is
/// past it. Slots strictly inside `not` are left out.
fn nearest(slots: &[(usize, f32)], y: f32, band: f32, not: &[Range<usize>]) -> Option<(usize, f32, f32)> {
    let ok: Vec<(usize, f32, f32)> = slots.iter().filter(|s| !not.iter().any(|r| s.0 > r.start && s.0 < r.end)).map(|&(p, at)| (p, at, (y - at).abs())).collect();
    let near = ok.iter().filter(|s| s.2 <= band).min_by(|a, b| a.2.total_cmp(&b.2));
    let ends = || {
        let top = ok.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
        let bottom = ok.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        if y > bottom.1 { Some(bottom) } else if y < top.1 { Some(top) } else { None }
    };
    near.or_else(ends).copied()
}

impl SectionDrag {
    /// Ctrl or Option/Alt makes it a copy; a card lifted out of the page has them held anyway.
    fn copying(&self, ctx: &egui::Context) -> bool {
        !self.from_page && ctx.input(|i| i.modifiers.ctrl || i.modifiers.alt)
    }

    fn offer(&mut self, dy: f32, to: Target, line: Option<Rect>) {
        if !(self.absorb && matches!(to, Target::Doc(..))) && self.best.as_ref().is_none_or(|b| dy < b.0) {
            self.best = Some((dy, to, line));
        }
    }

    fn inside(&self, uid: u64) -> &[Range<usize>] {
        if self.uid == Some(uid) { &self.ranges } else { &[] }
    }

    /// The outline's row for `para` is one being dragged.
    pub fn takes_row(&self, uid: u64, para: usize) -> bool {
        self.inside(uid).iter().any(|r| r.start == para) || self.any && self.inside(uid).iter().any(|r| r.contains(&para))
    }

    /// The pointer over an outline whose rows sit at `slots`.
    pub fn over_outline(&mut self, ctx: &egui::Context, uid: u64, view: Rect, slots: &[(usize, f32)]) {
        let Some(p) = pointer(ctx).filter(|p| view.expand2(vec2(8.0, 0.0)).contains(*p)) else { return };
        if let Some((to, y, dy)) = nearest(slots, p.y, NAV_BAND, self.inside(uid)) {
            self.offer(dy, Target::Doc(uid, to), Some(line(view, y)));
        }
    }

    /// The pointer over the shelf's pill or its open list.
    pub fn over_shelf(&mut self, ctx: &egui::Context, at: Rect) -> bool {
        let on = self.uid.is_some() && pointer(ctx).is_some_and(|p| at.contains(p));
        if on {
            self.offer(-1.0, Target::Shelf, None);
        }
        on
    }

    pub fn from_shelf(&self) -> bool {
        self.uid.is_none()
    }

    /// Find each section again after the document changed; false if one is gone.
    fn refresh(&mut self, app: &App) -> bool {
        let Some(uid) = self.uid else { return true };
        let Some(ed) = app.tab_index(uid).map(|i| &app.tabs[i].editor) else { return false };
        if ed.changes == self.changes {
            return true;
        }
        self.changes = ed.changes;
        for (r, id) in self.ranges.iter_mut().zip(&self.heads) {
            let here = id.is_some() && ed.doc.paras.get(r.start).is_some_and(|p| p.id == *id);
            let at = if here { Some(r.start) } else { id.as_ref().and_then(|id| ed.doc.paras.iter().position(|p| p.id.as_ref() == Some(id))) };
            let Some(at) = at else { return false };
            *r = ed.drag_unit(at).0;
        }
        self.ranges.sort_by_key(|r| r.start);
        self.heads = self.ranges.iter().map(|r| ed.doc.paras[r.start].id.clone()).collect();
        true
    }
}

fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
    ctx.input(|i| i.pointer.latest_pos().or(i.pointer.interact_pos()))
}

/// The drop line at `y` across `view`.
fn line(view: Rect, y: f32) -> Rect {
    Rect::from_min_max(pos2(view.min.x + 4.0, y - 1.0), pos2(view.max.x - 4.0, y + 1.0))
}

/// What a heading is known by in the outline: its id, or its place without one.
pub fn heading_key(p: &Para, at: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match &p.id {
        Some(id) => id.hash(&mut h),
        None => at.hash(&mut h),
    }
    h.finish()
}

fn noun(k: Kind) -> &'static str {
    match k {
        Kind::Pocket => "Pocket",
        Kind::Hat => "Hat",
        Kind::Block => "Block",
        Kind::Analytic => "Analytic",
        _ => "Tag",
    }
}

impl App {
    /// The chord's extra key belongs to the drag, not to typing, while the
    /// chord's other keys are down; and Settings' "Press a key".
    pub(super) fn pickup_key(&mut self, ctx: &egui::Context) {
        if self.pickup_capture {
            let got = ctx.input_mut(|i| {
                let k = i.events.iter().find_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None });
                if k.is_some() {
                    i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
                }
                k
            });
            if let Some(k) = got {
                self.pickup_capture = false;
                if k != egui::Key::Escape {
                    let c = &mut self.settings.prefs.pickup_chord;
                    *c = cardmirror_core::pickup::normalize(&format!("{}+key:{}", cardmirror_core::pickup::tokens(c).join("+"), crate::keymap::code_of(k)));
                }
            }
            return;
        }
        let chord = self.settings.prefs.pickup_chord.clone();
        let Some(k) = cardmirror_core::pickup::key(&chord).and_then(crate::keymap::key_from_code) else { return };
        if self.settings.prefs.drag_rearrange && sections::pickup_modifiers(ctx, &chord) {
            ctx.input_mut(|i| {
                let had = i.events.len();
                i.events.retain(|e| !matches!(e, egui::Event::Key { key, .. } if *key == k));
                if i.events.len() < had {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
                }
            });
        }
    }

    /// Settings \u{2192} Keys held to drag from the page.
    pub(super) fn pickup_editor(ui: &mut egui::Ui, chord: &mut String, capture: &mut bool) {
        use cardmirror_core::pickup;
        let mac = cfg!(target_os = "macos");
        ui.horizontal(|ui| {
            for p in pickup::PRESETS {
                if ui.selectable_label(chord == p, pickup::label(p, mac)).clicked() {
                    *chord = p.to_string();
                }
            }
            if ui.selectable_label(pickup::is_custom(chord), "Custom").clicked() && !pickup::is_custom(chord) {
                *chord = pickup::explicit(chord, mac);
            }
        });
        if !pickup::is_custom(chord) {
            return;
        }
        let toks: &[&str] = if mac { &["meta", "shift", "alt", "ctrl"] } else { &["ctrl", "shift", "alt"] };
        let key = pickup::key(chord).map(str::to_string);
        let mut held = pickup::tokens(chord);
        let with = |held: &[&str], key: Option<&str>| pickup::normalize(&held.iter().map(|t| t.to_string()).chain(key.map(|k| format!("key:{k}"))).collect::<Vec<_>>().join("+"));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for t in toks {
                let mut on = held.contains(t);
                if ui.checkbox(&mut on, pickup::token_label(t, mac)).changed() {
                    held.retain(|h| h != t);
                    if on {
                        held.push(t);
                    }
                    // A chord needs a modifier; the last one stays ticked.
                    if !held.is_empty() {
                        *chord = with(&held, key.as_deref());
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Plus this key:");
            let name = if *capture { "Press a key\u{2026} (Esc cancels)".to_string() } else { key.as_deref().map_or("None".to_string(), |k| pickup::key_label(k).to_string()) };
            if ui.button(name).clicked() {
                *capture = true;
            }
            if key.is_some() && ui.button("Remove").clicked() {
                *capture = false;
                *chord = with(&held, None);
            }
        });
    }

    /// Start dragging the sections headed by `starts` of tab `ti`.
    pub(super) fn begin_section_drag(&mut self, ti: usize, starts: &[usize], absorb: bool, from_page: bool) {
        let (uid, ed) = (self.tabs[ti].uid, &self.tabs[ti].editor);
        let mut starts = starts.to_vec();
        starts.sort_unstable();
        let (mut ranges, mut any): (Vec<Range<usize>>, bool) = (Vec::new(), false);
        for s in starts.into_iter().filter(|s| *s < ed.doc.paras.len()) {
            let (r, whole) = ed.drag_unit(s);
            if ranges.last().is_some_and(|p| r.start < p.end) {
                continue;
            }
            any |= whole;
            ranges.push(r);
        }
        let Some(first) = ranges.first() else { return };
        let heads: Vec<&Para> = ranges.iter().map(|r| &ed.doc.paras[r.start]).collect();
        let label = if let [one] = heads[..] {
            let zone = one.zone.and_then(|z| ed.doc.zone(z)).map(|z| z.source_label.trim_start_matches('\u{21b3}').trim().to_string()).filter(|l| !l.is_empty());
            let t = zone.unwrap_or_else(|| one.text().trim().to_string());
            if t.is_empty() { format!("(empty {})", noun(one.kind).to_lowercase()) } else if t.chars().count() > 40 { t.chars().take(38).collect::<String>() + "\u{2026}" } else { t }
        } else if heads.iter().all(|h| h.kind == heads[0].kind) {
            format!("{} {}s", heads.len(), noun(heads[0].kind))
        } else {
            format!("{} headings", heads.len())
        };
        let level = ed.doc.paras[first.start].kind.outline_level().unwrap_or(4);
        let heads = heads.iter().map(|h| h.id.clone()).collect();
        self.sdrag = Some(SectionDrag { win: self.win_id, uid: Some(uid), heads, changes: ed.changes, ranges, shelf: Vec::new(), level, any, absorb, from_page, label, best: None, hover: None, opened: Vec::new() });
    }

    /// Start dragging something off the dropzone shelf.
    pub(super) fn begin_shelf_drag(&mut self, label: &str, paras: Vec<Para>) {
        let level = paras.first().and_then(|p| p.kind.outline_level()).unwrap_or(4);
        let label = if label.chars().count() > 40 { label.chars().take(38).collect::<String>() + "\u{2026}" } else { label.to_string() };
        self.sdrag = Some(SectionDrag { win: self.win_id, uid: None, heads: Vec::new(), changes: 0, ranges: Vec::new(), shelf: paras, level, any: false, absorb: false, from_page: false, label, best: None, hover: None, opened: Vec::new() });
    }

    /// The drag under way in the window being drawn.
    pub(super) fn section_drag(&mut self) -> Option<&mut SectionDrag> {
        let win = self.win_id;
        self.sdrag.as_mut().filter(|d| d.win == win)
    }

    /// The dragged sections' text and comments, as plain copies.
    pub(super) fn section_drag_clip(&self) -> Option<RichClipboard> {
        let d = self.sdrag.as_ref()?;
        let Some(uid) = d.uid else { return Some(RichClipboard { paras: d.shelf.clone(), ..Default::default() }) };
        let ed = &self.tabs[self.tab_index(uid)?].editor;
        let paras: Vec<Para> = d.ranges.iter().filter_map(|r| ed.doc.paras.get(r.clone())).flatten().map(|p| Para { zone: None, ..p.clone() }).collect();
        Some(RichClipboard { threads: ed.threads_for(&paras), paras, ..Default::default() })
    }

    /// Open the folded heading a drag rests on, and fold it again once the
    /// drag has moved on. `at`: the row under the pointer, and whether it is
    /// folded; `deep`: which of the two sets it is folded in.
    pub(super) fn section_drag_folds(&mut self, ctx: &egui::Context, ti: usize, at: Option<(usize, u8, Option<bool>)>) {
        let (now, uid) = (ctx.input(|i| i.time), self.tabs[ti].uid);
        let Some((para, level, shut)) = at else { return };
        let doc = &self.tabs[ti].editor.doc;
        let key = heading_key(&doc.paras[para], para);
        let Some(d) = self.sdrag.as_mut() else { return };
        let mut flips: Vec<(u64, bool)> = Vec::new();
        match shut.filter(|_| level < d.level) {
            Some(deep) => {
                let since = match d.hover {
                    Some((k, t)) if k == key => t,
                    _ => now,
                };
                d.hover = Some((key, since));
                if now - since >= FOLD_DELAY {
                    d.hover = None;
                    d.opened.push(Opened { uid, key, para, deep, left: None });
                    flips.push((key, deep));
                }
            }
            None => d.hover = None,
        }
        d.opened.retain_mut(|o| {
            if o.uid != uid || o.para == para || doc.paras.get(o.para).is_some_and(|_| doc.section_range(o.para).contains(&para)) {
                o.left = None;
                return true;
            }
            let stays = now - *o.left.get_or_insert(now) < FOLD_DELAY;
            if !stays {
                flips.push((o.key, o.deep));
            }
            stays
        });
        for (key, deep) in flips {
            self.flip_fold(key, deep);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    pub(super) fn flip_fold(&mut self, key: u64, deep: bool) {
        let set = if deep { &mut self.outline_opened } else { &mut self.outline_folded };
        if !set.remove(&key) {
            set.insert(key);
        }
    }

    /// After everything is drawn: find the page slot under the drag, draw its
    /// line and label, scroll near an edge, and drop when the button comes up.
    pub(super) fn section_drag_pass(&mut self, ctx: &egui::Context) {
        for ti in 0..self.tabs.len() {
            if let Some(head) = self.tabs[ti].editor.unit_out.take().filter(|_| self.settings.prefs.drag_rearrange) {
                self.begin_section_drag(ti, &[head], false, true);
            }
        }
        if self.section_drag().is_none() {
            return;
        }
        let mut d = self.sdrag.take().unwrap();
        let (escape, up) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_released() || !i.pointer.any_down()));
        let gone = !d.refresh(self);
        if gone || escape || d.from_page && !sections::pickup_held(ctx) {
            if gone {
                self.say("Drag cancelled \u{2014} that section was changed by a partner.", ctx);
            }
            return self.end_section_drag(d);
        }
        let at = pointer(ctx);
        // A list or a window over the page is not the page.
        let clear = at.is_some_and(|p| ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background));
        if let Some(p) = at.filter(|_| clear) {
            let pass = ctx.cumulative_pass_nr();
            let display = self.settings.display.clone();
            for t in &self.tabs {
                let Some(view) = t.editor.drawn.filter(|x| x.1 == pass).map(|x| x.0) else { continue };
                if !view.x_range().contains(p.x) || p.y < view.min.y - 64.0 || p.y > view.max.y + 64.0 {
                    continue;
                }
                if let Some((to, y, dy)) = nearest(&t.editor.drop_slots(d.level, d.any, &display), p.y, PAGE_BAND, d.inside(t.uid)) {
                    d.offer(dy, Target::Doc(t.uid, to), Some(line(view, y)));
                }
            }
        }
        let copy = d.copying(ctx);
        if up {
            let to = d.best.as_ref().map(|b| b.1);
            let landed = to.is_some_and(|to| self.drop_sections(&d, to, copy));
            if !landed && d.absorb && to.is_none() {
                self.say("Clear the search to rearrange headings. Search results can go to the dropzone or Send.", ctx);
            }
            ctx.request_repaint();
            if !landed {
                self.end_section_drag(d);
            }
            return;
        }
        if let Some(p) = at {
            self.scroll_under_drag(ctx, p);
            self.paint_section_drag(ctx, &d, p, copy);
        }
        d.best = None;
        self.sdrag = Some(d);
    }

    /// Give up on a drag: headings it opened fold again.
    fn end_section_drag(&mut self, d: SectionDrag) {
        for o in d.opened {
            self.outline_state_for(o.uid);
            self.flip_fold(o.key, o.deep);
        }
    }

    fn drop_sections(&mut self, d: &SectionDrag, to: Target, copy: bool) -> bool {
        let src = d.uid.and_then(|u| self.tab_index(u));
        match to {
            Target::Shelf => {
                let Some(ed) = src.map(|i| &self.tabs[i].editor) else { return false };
                for r in &d.ranges {
                    let paras: Vec<Para> = ed.doc.paras[r.clone()].iter().map(|p| Para { zone: None, ..p.clone() }).collect();
                    self.dropzone.add(&paras);
                }
                true
            }
            Target::Doc(uid, at) => {
                let Some(ti) = self.tab_index(uid) else { return false };
                let done = if Some(ti) == src {
                    self.tabs[ti].editor.place_sections(&d.ranges, at, copy)
                } else {
                    let clip = match src {
                        Some(s) => {
                            let ed = &self.tabs[s].editor;
                            let paras: Vec<Para> = d.ranges.iter().flat_map(|r| ed.doc.paras[r.clone()].to_vec()).collect();
                            RichClipboard { threads: ed.threads_for(&paras), paras, ..Default::default() }
                        }
                        None => RichClipboard { paras: d.shelf.clone(), ..Default::default() },
                    };
                    self.tabs[ti].editor.add_sections(at, &clip)
                };
                if done {
                    self.focus_uid(uid);
                }
                done
            }
        }
    }

    /// Scroll the page under the pointer while it is near the top or bottom
    /// edge (`autoScrollUnderPointer`); not down over the pills, which a drag
    /// may be on its way to. The outline scrolls itself.
    fn scroll_under_drag(&mut self, ctx: &egui::Context, p: egui::Pos2) {
        let pass = ctx.cumulative_pass_nr();
        let over_pills = self.pills.tray.is_some_and(|r| r.expand2(vec2(24.0, 0.0)).x_range().contains(p.x));
        let step = 10.0 * (ctx.input(|i| i.stable_dt).min(0.1) * 60.0);
        for t in &mut self.tabs {
            let Some(view) = t.editor.drawn.filter(|x| x.1 == pass && x.0.contains(p)).map(|x| x.0) else { continue };
            if p.y < view.min.y + 30.0 {
                t.editor.nudge = -step;
            } else if p.y > view.max.y - 30.0 && !over_pills {
                t.editor.nudge = step;
            }
            if t.editor.nudge != 0.0 {
                ctx.request_repaint();
            }
        }
    }

    fn paint_section_drag(&self, ctx: &egui::Context, d: &SectionDrag, p: egui::Pos2, copy: bool) {
        let dark = ctx.style().visuals.dark_mode;
        let (blue, _, outline) = sections::drop_colors(dark);
        if let Some(r) = d.best.as_ref().and_then(|b| b.2) {
            let q = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("section-drop")));
            q.rect_filled(r.expand(1.0), 2.0, outline);
            q.rect_filled(r, 1.0, blue);
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let q = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("section-pill")));
        let g = q.layout_job(css_job(&d.label, 13.6, chrome::bold_family(), Color32::WHITE, 0.0, 280.0));
        let r = Rect::from_min_size(p + vec2(12.0, 12.0), vec2(g.size().x + 19.2, 26.0));
        q.add(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(if dark { 178 } else { 51 }) }.as_shape(r, 13.0));
        q.rect_filled(r, 13.0, blue);
        css_put(&q, pos2(r.min.x + 9.6, r.min.y + 4.6), g, 13.6);
        if copy {
            let c = r.max - vec2(3.0, 3.0);
            let green = if dark { Color32::from_rgb(0x22, 0xc5, 0x5e) } else { Color32::from_rgb(0x16, 0xa3, 0x4a) };
            q.circle(c, 8.0, green, egui::Stroke::new(2.0_f32, Color32::WHITE));
            for v in [vec2(3.5, 0.0), vec2(0.0, 3.5)] {
                q.line_segment([c - v, c + v], egui::Stroke::new(1.6_f32, Color32::WHITE));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_takes_the_nearest_line_or_an_end() {
        let slots = [(0, 100.0), (4, 150.0), (9, 300.0)];
        assert_eq!(nearest(&slots, 140.0, 24.0, &[]).map(|s| s.0), Some(4));
        assert_eq!(nearest(&slots, 220.0, 24.0, &[]), None, "the middle of a long section");
        assert_eq!(nearest(&slots, 900.0, 24.0, &[]).map(|s| s.0), Some(9), "past the last");
        assert_eq!(nearest(&slots, 10.0, 24.0, &[]).map(|s| s.0), Some(0), "above the first");
        assert_eq!(nearest(&slots, 150.0, 60.0, &[0..9]).map(|s| s.0), Some(0), "not into itself");
    }
}
