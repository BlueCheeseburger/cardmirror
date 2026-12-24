//! Whole sections picked up and dropped (`drag-controller.ts`,
//! `drag-editor-surface.ts`): what a drag takes, where it may land in the
//! page, and the keys that pick a card up from the page.
//! The drag itself is the app's (`app/sectiondrag.rs`).

use super::*;
use cardmirror_core::pickup;
use eframe::egui::Color32;
use std::ops::Range;

/// The blue of drop lines, its faint fill and its outline (`--pmd-c-drop*`).
pub fn drop_colors(dark: bool) -> (Color32, Color32, Color32) {
    let t = crate::chrome::current(dark);
    if t.drop_soft != Color32::TRANSPARENT {
        (t.drop, t.drop_soft, t.drop_mid)
    } else if dark {
        let c = |a| Color32::from_rgba_unmultiplied(107, 143, 238, a);
        (Color32::from_rgb(0x6b, 0x8f, 0xee), c(31), c(115))
    } else {
        let c = |a| Color32::from_rgba_unmultiplied(40, 103, 216, a);
        (Color32::from_rgb(0x28, 0x67, 0xd8), c(15), c(64))
    }
}

fn chord_id() -> egui::Id {
    egui::Id::new("pickup-chord")
}

/// Settings \u{2192} Keys held to drag from the page, for this frame.
pub fn set_pickup_chord(ctx: &egui::Context, chord: &str) {
    let same = ctx.data(|d| d.get_temp::<String>(chord_id())).is_some_and(|c| c == chord);
    if !same {
        ctx.data_mut(|d| d.insert_temp(chord_id(), chord.to_string()));
    }
}

/// The chord's modifiers are down (the Windows key can't be told apart here,
/// so a chord with it never matches).
pub fn pickup_modifiers(ctx: &egui::Context, chord: &str) -> bool {
    let (focused, m) = ctx.input(|i| (i.focused, i.modifiers));
    let meta = cfg!(target_os = "macos") && (m.mac_cmd || m.command);
    focused && pickup::modifiers_held(chord, m.ctrl, meta, m.shift, m.alt)
}

/// The keys that pick a card up from the page are all down.
pub fn pickup_held(ctx: &egui::Context) -> bool {
    let chord = ctx.data(|d| d.get_temp::<String>(chord_id())).unwrap_or_else(|| pickup::DEFAULT.into());
    if !pickup_modifiers(ctx, &chord) {
        return false;
    }
    match pickup::key(&chord) {
        None => true,
        Some(k) => crate::keymap::key_from_code(k).is_some_and(|k| ctx.input(|i| i.keys_down.contains(&k))),
    }
}

impl Editor {
    /// What dragging the heading at `para` takes: its section, or the whole
    /// linked copy or live view it is in (then the second value is true).
    pub fn drag_unit(&self, para: usize) -> (Range<usize>, bool) {
        match self.doc.paras[para].zone.and_then(|z| self.doc.zone_range(z)) {
            Some(r) => (r, true),
            None => (self.doc.section_range(para), false),
        }
    }

    /// The paragraph heading the smallest thing around `para` that can be
    /// picked up: its card, or a pocket, hat or block itself.
    fn unit_head(&self, para: usize) -> Option<usize> {
        if self.doc.paras[para].zone.is_some() {
            return Some(para);
        }
        let head = (0..=para).rev().find(|&i| self.doc.paras[i].kind.outline_level().is_some() || self.doc.paras[i].zone.is_some())?;
        let kind = self.doc.paras[head].kind;
        (head == para || self.doc.paras[head].zone.is_none() && matches!(kind, Kind::Tag | Kind::Analytic)).then_some(head)
    }

    /// Where sections of `level` may land: the paragraph each goes before and
    /// how far down the screen that is. Between headings of that level or
    /// higher, never inside a linked copy, and at the end. `any`: a linked
    /// copy is being dragged, which may go before any heading.
    pub fn drop_slots(&self, level: u8, any: bool, display: &Display) -> Vec<(usize, f32)> {
        let Some((view, _)) = self.drawn else { return Vec::new() };
        let n = self.doc.paras.len();
        if self.reader_view || self.read_only || self.tops.len() <= n {
            return Vec::new();
        }
        let (lo, hi) = (view.min.y - view.height() / 2.0, view.max.y + view.height() / 2.0);
        let mut out = Vec::new();
        for i in 0..n {
            let y = self.draw_origin.y + self.tops[i];
            if y > hi {
                return out;
            }
            let p = &self.doc.paras[i];
            let slot = if p.zone.is_some() { i == 0 || self.doc.paras[i - 1].zone != p.zone } else { p.kind.outline_level().is_some_and(|l| any || l <= level) };
            if slot && y >= lo {
                let gap = self.layouts[i].as_ref().map_or(0.0, |l| l.above.min(display.space_above(p.kind)));
                out.push((i, y + gap));
            }
        }
        let end = self.draw_origin.y + self.tops[n];
        if end <= hi {
            out.push((n, end));
        }
        out
    }

    /// Move or copy sections of this document to before paragraph `to`: one
    /// undo step, with the cursor on the first. False if nothing changed.
    pub fn place_sections(&mut self, ranges: &[Range<usize>], to: usize, copy: bool) -> bool {
        if self.read_only || self.reader_view {
            return false;
        }
        // Tried on a copy of the order first: a drop back where it came from isn't a change.
        if ranges.iter().any(|r| to > r.start && to < r.end) || (!copy && self.doc.clone().move_ranges(ranges, to).is_none()) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        let at = if copy { self.doc.copy_ranges(ranges, to) } else { self.doc.move_ranges(ranges, to) };
        if let Some(at) = at {
            self.jump_to(at);
        }
        at.is_some()
    }

    /// Put sections from elsewhere before paragraph `to`, as plain copies.
    pub fn add_sections(&mut self, to: usize, clip: &RichClipboard) -> bool {
        if self.read_only || self.reader_view || clip.paras.is_empty() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        let mut paras = clip.paras.clone();
        paras.iter_mut().for_each(|p| p.zone = None);
        self.doc.adopt_pasted_threads(&mut paras, &clip.threads);
        // An empty document's one blank line makes way.
        let blank = self.doc.paras.len() == 1 && self.doc.paras[0].kind == Kind::Normal && self.doc.paras[0].is_empty();
        self.doc.insert_blocks_before(to, &paras);
        if blank {
            self.doc.paras.remove(if to == 0 { self.doc.paras.len() - 1 } else { 0 });
        }
        self.jump_to(if blank { 0 } else { to });
        true
    }

    /// The pickup keys held over the page: outline what a press would
    /// pick up, and hand it to the app on a press. True while the pointer is
    /// that drag's and not the text's.
    pub(super) fn pickup(&mut self, ui: &Ui, resp: &egui::Response, origin: Pos2, display: &Display) -> bool {
        let held = pickup_held(ui.ctx());
        if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            self.pickup_press = false;
        }
        if !held {
            self.pickup_at = None;
            return self.pickup_press;
        }
        self.pickup_at = None;
        if self.pickup_press || self.reader_view || ui.input(|i| i.pointer.any_down() && !i.pointer.any_pressed()) {
            return true;
        }
        let over = resp.contains_pointer().then(|| ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))).flatten().filter(|p| ui.clip_rect().contains(*p));
        if let Some(pt) = over {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            let para = self.pos_from_point((pt - origin).to_pos2(), display).para;
            if let Some(head) = self.unit_head(para) {
                self.pickup_at = Some(self.drag_unit(head).0);
                if ui.input(|i| i.pointer.primary_pressed()) {
                    self.pickup_at = None;
                    self.unit_out = Some(head);
                }
            }
            self.pickup_press = ui.input(|i| i.pointer.any_pressed());
        }
        true
    }

    /// The dashed box round what a press would pick up.
    pub(super) fn paint_pickup(&self, ui: &Ui, origin: Pos2, display: &Display) {
        let Some(r) = self.pickup_at.clone().filter(|r| r.end < self.tops.len() && self.layouts[r.start].is_some()) else { return };
        let (line, tint, _) = drop_colors(ui.visuals().dark_mode);
        let (top, _) = self.para_box(r.start, display);
        let clip = ui.clip_rect();
        let b = Rect::from_min_max(Pos2::new(clip.min.x, origin.y + top), Pos2::new(clip.max.x, origin.y + self.tops[r.end])).shrink(1.0);
        // Only the edges in view are dashed: a hat can be a hundred screens long.
        let far = clip.expand(20.0);
        let (y0, y1) = (b.min.y.max(far.min.y), b.max.y.min(far.max.y));
        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(b.min.x, y0), Pos2::new(b.max.x, y1)), 4.0, tint);
        let stroke = Stroke::new(2.0_f32, line);
        let dash = |a: Pos2, b: Pos2| ui.painter().extend(egui::Shape::dashed_line(&[a, b], stroke, 6.0, 4.0));
        dash(Pos2::new(b.min.x, y0), Pos2::new(b.min.x, y1));
        dash(Pos2::new(b.max.x, y0), Pos2::new(b.max.x, y1));
        for y in [b.min.y, b.max.y].into_iter().filter(|y| far.y_range().contains(*y)) {
            dash(Pos2::new(b.min.x, y), Pos2::new(b.max.x, y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Editor {
        let p = Para::text_para;
        Editor::new(
            Doc::new(vec![p(Kind::Hat, "H"), p(Kind::Block, "A"), p(Kind::Tag, "a1"), p(Kind::Normal, "body"), p(Kind::Tag, "a2"), p(Kind::Block, "B"), p(Kind::Tag, "b1"), p(Kind::Block, "C")]),
            egui::Id::new("t"),
        )
    }

    fn texts(e: &Editor) -> Vec<String> {
        e.doc.paras.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn several_sections_move_together_in_one_step() {
        let mut e = doc();
        // Two cards picked out of order land in document order, their text with them.
        assert!(e.place_sections(&[2..4, 6..7], 8, false));
        assert_eq!(texts(&e), ["H", "A", "a2", "B", "C", "a1", "body", "b1"]);
        assert_eq!(e.sel.head.para, 5);
        e.undo();
        assert_eq!(texts(&e), texts(&doc()));
        let before = e.changes;
        assert!(!e.place_sections(&[1..5], 5, false), "back where it was");
        assert!(!e.place_sections(&[1..5], 3, false), "into itself");
        assert_eq!(e.changes, before);
    }

    #[test]
    fn a_copy_gets_headings_of_its_own() {
        let mut e = doc();
        assert!(e.place_sections(&[1..5], 5, true));
        assert_eq!(texts(&e), ["H", "A", "a1", "body", "a2", "A", "a1", "body", "a2", "B", "b1", "C"]);
        assert_ne!(e.doc.paras[1].id, e.doc.paras[5].id);
        let mut blank = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "")]), egui::Id::new("b"));
        let clip = RichClipboard { paras: e.doc.paras[1..3].to_vec(), ..Default::default() };
        assert!(blank.add_sections(1, &clip));
        assert_eq!(texts(&blank), ["A", "a1"]);
    }

    #[test]
    fn a_press_takes_the_smallest_thing_round_it() {
        let e = doc();
        assert_eq!(e.unit_head(3).map(|h| e.drag_unit(h).0), Some(2..4), "in a card's text: the card");
        assert_eq!(e.unit_head(1).map(|h| e.drag_unit(h).0), Some(1..5), "on a block: all of it");
        let mut loose = doc();
        loose.doc.paras.insert(1, Para::text_para(Kind::Normal, "loose"));
        assert_eq!(loose.unit_head(1), None, "text under a hat is not the hat");
    }
}
