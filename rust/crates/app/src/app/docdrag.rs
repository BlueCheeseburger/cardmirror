//! Dragging a document by its title bar (`pane-drag.ts`, `pane-move-tray.ts`):
//! the panes and a tray along the bottom show where it can go: a slot here,
//! a new window or another one. Also the order of a pane's stack, changed by
//! dragging its rows (`row-reorder.ts`).

use super::App;
use crate::chrome::{self, css_job, css_put, mix};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Stroke, StrokeKind};

/// Where a document can be let go.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Slot(usize),
    NewWindow,
    Window(u64),
}

pub struct DocDrag {
    pub win: u64,
    pub uid: u64,
    /// The pane it is leaving, in the workspace.
    slot: usize,
    name: String,
}

struct Tile {
    to: Spot,
    glyph: String,
    name: String,
    verb: &'static str,
    /// Small marks in the verb's place: Speech doc, Minimized.
    pills: Vec<&'static str>,
    /// The pane the document is in already.
    here: bool,
    empty: bool,
}

/// How wide an empty pane opens for the drag.
pub fn gap_width(total: f32) -> f32 {
    (total * 0.14).clamp(120.0, 220.0)
}

/// Put `held` where the pointer has taken it: past a neighbour once it is 80 %
/// of the way over it. `shift` is how far its own place has moved so far.
fn shuffle(order: &mut [u64], held: u64, dy: f32, shift: &mut f32, h: f32) {
    let Some(mut i) = order.iter().position(|u| *u == held) else { return };
    loop {
        let off = dy - *shift;
        if off > h * 0.8 && i + 1 < order.len() {
            order.swap(i, i + 1);
            i += 1;
            *shift += h;
        } else if off < -h * 0.8 && i > 0 {
            order.swap(i, i - 1);
            i -= 1;
            *shift -= h;
        } else {
            return;
        }
    }
}

/// Put the items named in `order` in that order, in the places they hold now.
fn deal<T>(all: &mut [T], order: &[u64], id: impl Fn(&T) -> u64) {
    let at: Vec<usize> = (0..all.len()).filter(|i| order.contains(&id(&all[*i]))).collect();
    if at.len() == order.len() {
        for (i, u) in at.into_iter().zip(order) {
            let k = all.iter().position(|x| id(x) == *u).unwrap();
            all.swap(i, k);
        }
    }
}

/// A row of the open stack list being dragged, kept between frames.
#[derive(Clone)]
struct RowDrag {
    held: u64,
    from: f32,
    shift: f32,
    live: bool,
    order: Vec<u64>,
}

/// The stack list's rows while one may be dragged: the order to draw them in,
/// and the held one with how far off its place it is.
pub struct Rows {
    id: egui::Id,
    drag: Option<RowDrag>,
}

const ROW: f32 = 26.0;

impl Rows {
    pub fn begin(ui: &egui::Ui, listed: &[u64]) -> Self {
        let id = egui::Id::new("stack-row-drag");
        let mut drag = ui.data(|d| d.get_temp::<Option<RowDrag>>(id)).flatten().filter(|d| d.order.len() == listed.len() && listed.iter().all(|u| d.order.contains(u)));
        if let (Some(d), Some(y)) = (drag.as_mut(), ui.input(|i| i.pointer.latest_pos()).map(|p| p.y)) {
            let dy = y - d.from;
            d.live |= dy.abs() >= 16.0;
            if d.live {
                shuffle(&mut d.order, d.held, dy, &mut d.shift, ROW);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        Rows { id, drag }
    }

    pub fn order(&self, listed: &[u64]) -> Vec<u64> {
        self.drag.as_ref().filter(|d| d.live).map_or(listed.to_vec(), |d| d.order.clone())
    }

    /// How far the held row is drawn from its place, if it is `uid`.
    pub fn lift(&self, ui: &egui::Ui, uid: u64) -> Option<f32> {
        let d = self.drag.as_ref().filter(|d| d.live && d.held == uid)?;
        Some(ui.input(|i| i.pointer.latest_pos())?.y - d.from - d.shift)
    }

    pub fn press(&mut self, ui: &egui::Ui, resp: &egui::Response, uid: u64, listed: &[u64]) {
        if self.drag.is_none() && resp.is_pointer_button_down_on() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                self.drag = Some(RowDrag { held: uid, from: p.y, shift: 0.0, live: false, order: listed.to_vec() });
            }
        }
    }

    /// The new order, once a row is let go somewhere else; Escape puts it back.
    pub fn end(mut self, ui: &egui::Ui, listed: &[u64]) -> Option<Vec<u64>> {
        let mut out = None;
        if let Some(d) = &self.drag {
            let live = d.live;
            if live && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.drag = None;
            } else if !ui.input(|i| i.pointer.any_down()) {
                out = Some(d.order.clone()).filter(|o| live && o != listed);
                self.drag = None;
            }
        }
        ui.data_mut(|m| m.insert_temp(self.id, self.drag));
        out
    }
}

impl App {
    pub(super) fn begin_doc_drag(&mut self, uid: u64, slot: usize) {
        let Some(i) = self.tab_index(uid) else { return };
        self.ddrag = Some(DocDrag { win: self.win_id, uid, slot, name: super::rename::bare(&self.tabs[i].title).to_string() });
    }

    /// The empty panes to open up for a drag under way in this window.
    pub(super) fn drag_gaps(&self) -> Vec<usize> {
        if self.slot_expanded.is_some() || !self.ddrag.as_ref().is_some_and(|d| d.win == self.win_id) {
            return Vec::new();
        }
        (0..3).filter(|s| self.slot_active[*s].is_none()).collect()
    }

    /// Give this window's documents `order` (some of them, those listed), each
    /// taking one of the places they had.
    pub(super) fn reorder_docs(&mut self, order: &[u64]) {
        let active = self.tabs[self.active].uid;
        let scrolling = self.auto_scroll_tab.and_then(|i| self.tabs.get(i)).map(|t| t.uid);
        deal(&mut self.tabs, order, |t| t.uid);
        self.active = self.tab_index(active).unwrap_or(self.active);
        self.auto_scroll_tab = scrolling.and_then(|u| self.tab_index(u));
    }

    /// Show a document in pane `to`: on top of that pane's stack, or trading
    /// places with the one showing there (`swapOnPaneDrop`).
    pub(super) fn move_to_slot(&mut self, uid: u64, to: usize) {
        let from = self.slot_of.get(&uid).copied();
        if from == Some(to) {
            return;
        }
        if let (true, Some(from), Some(other)) = (self.settings.prefs.swap_on_drop, from, self.slot_active[to]) {
            self.slot_of.insert(other, from);
            self.slot_active[from] = Some(other);
        }
        self.slot_of.insert(uid, to);
        self.slot_active[to] = Some(uid);
        self.slot_hidden[to] = false;
        if self.slot_expanded.is_some() {
            self.slot_expanded = Some(to);
        }
        self.focus_uid(uid);
        self.sync_slots();
        // The document uncovered behind it may never have been drawn, and would take the keyboard.
        for t in &mut self.tabs {
            t.editor.request_focus = t.uid == uid;
        }
    }

    /// The name shown in pane `s`.
    fn slot_name(&self, s: usize) -> Option<String> {
        self.slot_active[s].and_then(|u| self.tab_index(u)).map(|i| super::rename::bare(&self.tabs[i].title).to_string())
    }

    fn drag_tiles(&self, d: &DocDrag) -> (Vec<Tile>, Vec<Tile>) {
        let swap = self.settings.prefs.swap_on_drop;
        let slots = (0..3).map(|s| {
            let (here, name) = (d.slot == s, self.slot_name(s));
            let empty = !here && name.is_none();
            let verb = if here { "" } else if empty { "Move here" } else if swap { "Swap" } else { "Add to stack" };
            Tile { to: Spot::Slot(s), glyph: (s + 1).to_string(), name: if here { "Here".into() } else { name.unwrap_or_else(|| "Empty".into()) }, verb, pills: Vec::new(), here, empty }
        });
        let new = (self.tabs.len() > 1).then(|| Tile { to: Spot::NewWindow, glyph: "+".into(), name: "New window".into(), verb: "Open there", pills: Vec::new(), here: false, empty: false });
        let others = self.window_rows().into_iter().map(|w| {
            let pills = [(w.speech, "Speech doc"), (w.minimized, "Minimized")].into_iter().filter(|p| p.0).map(|p| p.1).collect();
            Tile { to: Spot::Window(w.id), glyph: "\u{29c9}".into(), name: w.label, verb: "Send there", pills, here: false, empty: false }
        });
        (slots.collect(), new.into_iter().chain(others).collect())
    }

    /// After everything is drawn: cover the panes, show the tray and the name
    /// at the pointer, and move the document when the button comes up.
    pub(super) fn doc_drag_pass(&mut self, ctx: &egui::Context) {
        let win = self.win_id;
        let Some(d) = self.ddrag.take_if(|d| d.win == win) else { return };
        if self.tab_index(d.uid).is_none() || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return;
        }
        let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        // Out of the window with the button still down: its file, to another app.
        let out = !ctx.screen_rect().contains(p) && ctx.input(|i| i.pointer.primary_down());
        if let Some(path) = self.tabs[self.tab_index(d.uid).unwrap()].path.clone().filter(|_| out) {
            if crate::os::drag_file(ctx, &path) {
                return;
            }
        }
        let t = chrome::tokens(ctx);
        let (here, there) = self.drag_tiles(&d);
        let screen = ctx.screen_rect();
        let q = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("doc-drag")));
        // The tray, laid out first: it is over the panes, so it wins.
        let text = |s: &str, size: f32, col: Color32, max: f32| q.layout_job(css_job(s, size, FontFamily::Name(crate::fonts::UI_MEDIUM.into()), col, 0.0, max));
        let shadow = Color32::from_black_alpha(if ctx.style().visuals.dark_mode { 128 } else { 51 });
        const TILE_H: f32 = 44.0;
        let width = |x: &Tile| {
            let name = text(&x.name, 12.8, t.text, 1e4).size().x;
            let under = if x.pills.is_empty() { text(x.verb, 10.88, t.text, 1e4).size().x } else { x.pills.iter().map(|p| text(p, 10.56, t.text, 1e4).size().x + 18.4).sum::<f32>() - 4.0 };
            (name.max(under) + 7.2 + 27.2 + 8.8 + 10.4 + 2.0).clamp(120.0, if x.pills.is_empty() { 176.0 } else { 224.0 })
        };
        let groups: Vec<(&str, &Vec<Tile>)> = [("THIS WINDOW", &here), ("ANOTHER WINDOW", &there)].into_iter().filter(|g| !g.1.is_empty()).collect();
        let group_w = |g: &Vec<Tile>| g.iter().map(|x| width(x) + 6.4).sum::<f32>() - 6.4;
        let inner: f32 = groups.iter().map(|g| group_w(g.1)).sum::<f32>() + (groups.len().max(1) - 1) as f32 * 29.8;
        let size = vec2(inner + 27.6, 8.8 + 14.0 + 5.6 + TILE_H + 11.2);
        let tray = Rect::from_min_size(pos2(screen.center().x - size.x / 2.0, screen.max.y - 28.0 - size.y), size);
        let mut rects: Vec<Rect> = Vec::new();
        let mut x = tray.min.x + 13.8;
        for g in &groups {
            for tile in g.1 {
                let w = width(tile);
                rects.push(Rect::from_min_size(pos2(x, tray.min.y + 28.4), vec2(w, TILE_H)));
                x += w + 6.4;
            }
            x += 29.8 - 6.4;
        }
        let tiles: Vec<&Tile> = groups.iter().flat_map(|g| g.1.iter()).collect();
        let panes = if self.settings.workspace && self.slot_expanded.is_none() { self.pane_rects } else { [None; 3] };
        let hot = if groups.is_empty() {
            None
        } else if tray.contains(p) {
            rects.iter().position(|r| r.contains(p)).map(|k| tiles[k].to)
        } else {
            (0..3).find(|s| panes[*s].is_some_and(|r| r.contains(p))).map(Spot::Slot)
        }
        .filter(|h| *h != Spot::Slot(d.slot));

        if !ctx.input(|i| i.pointer.primary_down()) {
            match hot {
                Some(Spot::Slot(s)) => self.move_to_slot(d.uid, s),
                Some(Spot::NewWindow) => self.pending_move = Some((d.uid, None)),
                Some(Spot::Window(w)) => self.pending_move = Some((d.uid, Some(w))),
                None => {}
            }
            ctx.request_repaint();
            return;
        }

        // The panes.
        for s in (0..3).filter(|s| d.slot != *s) {
            let Some(r) = panes[s] else { continue };
            let (lit, name) = (hot == Some(Spot::Slot(s)), self.slot_name(s));
            let q = q.with_clip_rect(r);
            if lit {
                q.rect_filled(r, 0.0, t.accent.gamma_multiply(0.16));
                q.rect_stroke(r, 0.0, Stroke::new(3.0_f32, t.accent), StrokeKind::Inside);
            } else if name.is_some() {
                q.rect_filled(r, 0.0, t.surface.gamma_multiply(0.72));
            }
            let fg = if lit { t.accent } else { t.text_muted };
            let c = r.center() - vec2(0.0, if name.is_some() { 23.0 } else { 12.0 });
            let rad = if lit { 23.3 } else { 20.8 };
            q.add(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: shadow }.as_shape(Rect::from_center_size(c, egui::Vec2::splat(rad * 2.0)), rad));
            q.circle(c, rad, if lit { t.accent } else { t.surface }, Stroke::new(1.0_f32, if lit { t.accent } else { t.border_soft }));
            q.text(c, Align2::CENTER_CENTER, (s + 1).to_string(), FontId::new(20.0, chrome::bold_family()), if lit { Color32::WHITE } else { t.text });
            let verb = if name.is_none() { "Move here" } else if self.settings.prefs.swap_on_drop { "Swap places" } else { "Add to stack" };
            q.text(c + vec2(0.0, 36.0), Align2::CENTER_CENTER, verb, FontId::new(12.8, chrome::bold_family()), fg);
            if let Some(n) = name {
                let g = q.layout_job(css_job(&n, 11.84, FontFamily::Proportional, fg, 0.0, r.width() - 24.0));
                css_put(&q, pos2(r.center().x - g.size().x / 2.0, c.y + 50.0), g, 11.84);
            }
        }

        // The tray.
        if !groups.is_empty() {
            q.add(egui::Shadow { offset: [0, 14], blur: 38, spread: 0, color: shadow }.as_shape(tray, 16.0));
            q.rect(tray, 16.0, t.surface, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
            let mut x = tray.min.x + 13.8;
            for (k, (head, list)) in groups.iter().enumerate() {
                let g = q.layout_job(css_job(head, 10.56, chrome::bold_family(), t.text_muted, 0.74, 400.0));
                css_put(&q, pos2(x + 3.2, tray.min.y + 9.0), g, 10.56);
                x += group_w(list);
                if k + 1 < groups.len() {
                    q.vline(x + 14.9, tray.min.y + 12.0..=tray.max.y - 14.4, Stroke::new(1.0_f32, t.border_soft));
                }
                x += 29.8;
            }
            for (tile, r) in tiles.iter().zip(&rects) {
                let lit = hot == Some(tile.to);
                let r = if lit { r.translate(vec2(0.0, -2.0)) } else { *r };
                let dim = |c: Color32| if tile.here { mix(c, t.surface, 0.55) } else { c };
                let line = Stroke::new(1.0_f32, if lit { t.accent } else { dim(t.border_soft) });
                if tile.empty && !lit {
                    q.rect_stroke(r, 11.0, Stroke::new(1.0_f32, mix(t.border_soft, t.surface, 0.35)), StrokeKind::Inside);
                    dashes(&q, r, 11.0, line);
                } else {
                    q.rect(r, 11.0, if lit { mix(t.accent, t.surface, 0.14) } else { t.surface }, line, StrokeKind::Inside);
                }
                let n = Rect::from_min_size(pos2(r.min.x + 8.2, r.center().y - 13.6), vec2(27.2, 27.2));
                q.rect_filled(n, 8.0, if lit { t.accent } else { dim(mix(t.text, t.surface, 0.08)) });
                let ink = if lit { Color32::WHITE } else { dim(t.text) };
                if tile.glyph == "\u{29c9}" {
                    // Two overlapping windows.
                    let s = Stroke::new(1.3_f32, ink);
                    q.rect_stroke(Rect::from_center_size(n.center() + vec2(-2.0, 2.0), vec2(8.6, 8.6)), 1.0, s, StrokeKind::Middle);
                    q.line(vec![n.center() + vec2(-2.3, -4.6), n.center() + vec2(-2.3, -6.3), n.center() + vec2(6.3, -6.3), n.center() + vec2(6.3, 2.3), n.center() + vec2(4.6, 2.3)], s);
                } else {
                    q.text(n.center(), Align2::CENTER_CENTER, &tile.glyph, FontId::new(14.4, chrome::bold_family()), ink);
                }
                let (tx, max) = (n.max.x + 8.8, r.max.x - 10.4 - n.max.x - 8.8);
                let name = text(&tile.name, 12.8, dim(if tile.empty { t.text_muted } else { t.text }), max);
                let one = tile.verb.is_empty() && tile.pills.is_empty();
                css_put(&q, pos2(tx, r.center().y - if one { 7.7 } else { 14.2 }), name, 12.8);
                if tile.pills.is_empty() {
                    let g = q.layout_job(css_job(tile.verb, 10.88, FontFamily::Proportional, if lit { t.accent } else { t.text_muted }, 0.0, max));
                    css_put(&q, pos2(tx, r.center().y + 1.2), g, 10.88);
                } else {
                    let mut px = tx;
                    for (pill, left) in tile.pills.iter().zip((0..tile.pills.len()).rev()) {
                        let speech = *pill == "Speech doc";
                        let g = text(pill, 10.56, if speech { t.speech_text } else { t.text_muted }, (r.max.x - 10.4 - px - 14.4 - left as f32 * 40.0).max(10.0));
                        let b = Rect::from_min_size(pos2(px, r.center().y + 1.6), vec2(g.size().x + 14.4, 15.8));
                        if speech {
                            q.rect(b, 7.9, t.speech_bg, Stroke::new(1.0_f32, t.speech_border), StrokeKind::Inside);
                        } else {
                            dashes(&q, b, 7.9, Stroke::new(1.0_f32, t.border_soft));
                        }
                        css_put(&q, pos2(b.min.x + 7.2, b.min.y + 1.4), g, 10.56);
                        px = b.max.x + 4.0;
                    }
                }
            }
        }

        // Its name at the pointer, saying what letting go would do.
        let name_of = |to: Spot| tiles.iter().find(|x| x.to == to).map(|x| x.name.clone()).unwrap_or_default();
        let say = match hot {
            Some(Spot::NewWindow) => "Open in a new window".to_string(),
            Some(Spot::Window(w)) => format!("Send to {}", name_of(Spot::Window(w))),
            Some(Spot::Slot(s)) if self.slot_active[s].is_none() => format!("Move to slot {}", s + 1),
            Some(Spot::Slot(s)) => format!("{} {}", if self.settings.prefs.swap_on_drop { "Swap with" } else { "Add to stack with" }, name_of(Spot::Slot(s))),
            None => d.name.clone(),
        };
        let g = text(&say, 12.48, if hot.is_some() { Color32::WHITE } else { t.text }, 280.0);
        let size = vec2(g.size().x + 22.8, 25.0);
        let mut at = p + vec2(14.0, 12.0);
        if at.x + size.x > screen.max.x - 8.0 {
            at.x = p.x - 14.0 - size.x;
        }
        if at.y + size.y > screen.max.y - 8.0 {
            at.y = p.y - 12.0 - size.y;
        }
        let r = Rect::from_min_size(at, size);
        q.add(egui::Shadow { offset: [0, 8], blur: 22, spread: 0, color: shadow }.as_shape(r, 12.5));
        q.rect(r, 12.5, if hot.is_some() { t.accent } else { t.surface }, Stroke::new(1.0_f32, if hot.is_some() { t.accent } else { t.border_soft }), StrokeKind::Inside);
        css_put(&q, pos2(r.min.x + 11.4, r.min.y + 5.0), g, 12.48);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        self.ddrag = Some(d);
    }
}

/// A dashed line round a rounded box.
fn dashes(q: &egui::Painter, r: Rect, rad: f32, s: Stroke) {
    let r = r.shrink(0.5);
    let mut path = Vec::new();
    for (c, from) in [(pos2(r.max.x - rad, r.min.y + rad), 270.0_f32), (pos2(r.max.x - rad, r.max.y - rad), 0.0), (pos2(r.min.x + rad, r.max.y - rad), 90.0), (pos2(r.min.x + rad, r.min.y + rad), 180.0)] {
        path.extend((0..=8).map(|i| c + rad * egui::Vec2::angled((from + i as f32 * 11.25).to_radians())));
    }
    path.push(path[0]);
    q.extend(egui::Shape::dashed_line(&path, s, 3.0, 3.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_passes_a_neighbour_most_of_the_way_over_it() {
        let (mut order, mut shift) = (vec![1, 2, 3], 0.0);
        shuffle(&mut order, 1, 20.0, &mut shift, 26.0);
        assert_eq!(order, [1, 2, 3], "a nudge leaves it");
        shuffle(&mut order, 1, 22.0, &mut shift, 26.0);
        assert_eq!(order, [2, 1, 3]);
        shuffle(&mut order, 1, 400.0, &mut shift, 26.0);
        assert_eq!(order, [2, 3, 1], "no further than the end");
        shuffle(&mut order, 1, 0.0, &mut shift, 26.0);
        assert_eq!((order, shift), (vec![1, 2, 3], 0.0), "and back");
    }

    #[test]
    fn a_new_order_keeps_to_the_places_of_those_listed() {
        let mut all = vec![1, 2, 3, 4, 5];
        deal(&mut all, &[5, 1, 3], |x| *x);
        assert_eq!(all, [5, 2, 1, 4, 3]);
        deal(&mut all, &[9, 5], |x| *x);
        assert_eq!(all, [5, 2, 1, 4, 3], "a stale list changes nothing");
    }
}
