//! Downfile's markers in a document (`downfile-plugin.ts`): a bar of buttons
//! above each difference, a tint and a colored rail on what differs, and the
//! words that differ. The document itself has none of it.

use cardmirror_core::downfile::ChangeKind;
use cardmirror_core::Pos;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Rect, Stroke, StrokeKind};
use std::ops::Range;

use super::{range_rects, Display, Editor};

/// How a button of a bar looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    Primary,
    Danger,
    Plain,
}

/// A bar above paragraph `para` (the document's length: after the last one).
#[derive(Clone, Debug)]
pub struct Bar {
    /// Which difference it is for.
    pub change: usize,
    pub para: usize,
    pub kind: ChangeKind,
    pub text: String,
    pub tip: String,
    pub buttons: Vec<(String, String, Look)>,
    /// The last thing pressed on it couldn't be done.
    pub failed: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Markers {
    /// In paragraph order.
    pub bars: Vec<Bar>,
    pub items: Vec<(Range<usize>, ChangeKind)>,
    pub words: Vec<(Pos, Pos, Color32)>,
    /// What was pressed: the difference, and which button (None: the text).
    pub pressed: Option<(usize, Option<usize>)>,
    /// Bring this paragraph to the middle of the view.
    pub reveal: Option<usize>,
    /// Outlined until this time, after it was brought into view.
    pub flash: Option<(Range<usize>, f64)>,
    /// Each bar's place this frame, in its own coordinates, and its height.
    placed: Vec<(Vec<Rect>, f32)>,
}

const SIZE: f32 = 12.48;
const LINE: f32 = 22.0;
const GAP: f32 = 5.6;
const PAD: egui::Vec2 = vec2(6.4, 4.2);
/// The space above a bar.
const TOP: f32 = 8.0;

/// A kind's color, and how strong its tint is on the page.
pub fn color(kind: ChangeKind) -> (Color32, f32) {
    match kind {
        ChangeKind::Added => (Color32::from_rgb(0x2e, 0xa0, 0x43), 0.14),
        ChangeKind::Changed => (Color32::from_rgb(0xd2, 0x99, 0x22), 0.12),
        ChangeKind::Moved => (Color32::from_rgb(0x38, 0x8b, 0xfd), 0.10),
        ChangeKind::Format => (Color32::from_rgb(0x89, 0x57, 0xe5), 0.09),
        ChangeKind::Removed => (Color32::from_rgb(0xf8, 0x51, 0x49), 0.10),
    }
}

fn tint(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0).round() as u8)
}

impl Markers {
    /// The room each paragraph needs above it for its bars, and after the
    /// last one; empty when there are none.
    pub(super) fn measure(&mut self, ui: &egui::Ui, width: f32, paras: usize) -> Vec<f32> {
        self.placed.clear();
        if self.bars.is_empty() {
            return Vec::new();
        }
        let mut room = vec![0.0; paras + 1];
        let inner = width - 2.0 * PAD.x;
        for b in &self.bars {
            // `flex-wrap`: the text takes what its line leaves over, 12rem at least.
            let mut rects: Vec<Rect> = Vec::new();
            let (mut x, mut y) = (0.0_f32, 0.0_f32);
            for w in std::iter::once(192.0_f32.min(inner)).chain(b.buttons.iter().map(|(t, ..)| ui.fonts(|f| f.layout_no_wrap(t.clone(), FontId::proportional(SIZE), Color32::BLACK)).size().x + 18.0)) {
                if !rects.is_empty() && x + w > inner + 0.5 {
                    (x, y) = (0.0, y + LINE + GAP);
                }
                rects.push(Rect::from_min_size(pos2(x, y), vec2(w, LINE)));
                x += w + GAP;
            }
            let first_line = rects.iter().filter(|r| r.min.y == 0.0).map(|r| r.max.x).fold(0.0, f32::max);
            let spare = (inner - first_line).max(0.0);
            rects[0].max.x += spare;
            for r in rects.iter_mut().skip(1).filter(|r| r.min.y == 0.0) {
                *r = r.translate(vec2(spare, 0.0));
            }
            let h = y + LINE + 2.0 * PAD.y;
            room[b.para.min(paras)] += TOP + h;
            self.placed.push((rects, h));
        }
        room
    }
}

impl Editor {
    /// Above the text's layout: how far down the view must be to show what
    /// was asked for in its middle.
    pub(super) fn reveal_offset(&mut self, view: f32) -> Option<f32> {
        let p = self.markers.as_mut()?.reveal.take()?.min(self.doc.paras.len().checked_sub(1)?);
        let l = self.layouts[p].as_ref()?;
        let (top, h) = (self.tops[p] + l.above, l.height - l.above);
        Some((top + h.min(view) / 2.0 - view / 2.0).max(0.0))
    }

    /// The tints and rails, under the text.
    pub(super) fn paint_markers(&self, painter: &egui::Painter, origin: egui::Pos2, now: f64) {
        let Some(m) = &self.markers else { return };
        let clip = painter.clip_rect();
        let (left, right) = (origin.x + self.text_left, origin.x + self.text_left + self.wrap);
        let span = |r: &Range<usize>| {
            let (a, b) = (r.start, r.end.checked_sub(1)?);
            let (la, lb) = (self.layouts.get(a)?.as_ref()?, self.layouts.get(b)?.as_ref()?);
            let r = Rect::from_min_max(pos2(left, origin.y + self.tops[a] + la.above), pos2(right, origin.y + self.tops[b] + lb.height));
            clip.intersects(r).then_some(r)
        };
        for (paras, kind) in &m.items {
            let Some(r) = span(paras) else { continue };
            let (c, a) = color(*kind);
            painter.rect_filled(r, 0.0, tint(c, a));
            painter.rect_filled(Rect::from_min_max(pos2(left - 3.0, r.min.y), pos2(left, r.max.y)), 0.0, c);
        }
        if let Some((paras, until)) = &m.flash {
            if now < *until {
                if let Some(r) = span(paras) {
                    painter.rect_stroke(r.expand(2.0), 0.0, Stroke::new(2.0_f32, crate::chrome::tokens(painter.ctx()).accent), StrokeKind::Outside);
                }
                painter.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.02)));
            }
        }
    }

    /// The words that differ, over the text (highlighting would hide them).
    fn paint_marked_words(&self, painter: &egui::Painter, origin: egui::Pos2, display: &Display) {
        let Some(m) = &self.markers else { return };
        let clip = painter.clip_rect();
        for &(a, b, c) in &m.words {
            let Some(l) = self.layouts.get(a.para).and_then(|l| l.as_ref()) else { continue };
            let y = origin.y + self.tops[a.para];
            if y > clip.max.y || y + l.height < clip.min.y {
                continue;
            }
            let o = origin + self.text_origin(a.para, display).to_vec2();
            for r in range_rects(&self.galley(a.para), a.offset + l.prefix, b.offset + l.prefix) {
                painter.rect_filled(r.translate(o.to_vec2()), 2.0, c);
            }
        }
    }

    /// The bars, over everything else.
    pub(super) fn marker_bars(&mut self, ui: &mut egui::Ui, origin: egui::Pos2, display: &Display) {
        self.paint_marked_words(&ui.painter_at(ui.clip_rect()), origin, display);
        let (left, width, n) = (origin.x + self.text_left, self.wrap, self.doc.paras.len());
        let Some(m) = &mut self.markers else { return };
        let t = crate::chrome::tokens_ui(ui);
        let painter = ui.painter_at(ui.clip_rect());
        let font = FontId::proportional(SIZE);
        let (mut at, mut used) = (usize::MAX, 0.0);
        for (b, (rects, h)) in m.bars.iter().zip(&m.placed) {
            if at != b.para {
                (at, used) = (b.para, 0.0);
            }
            let r = Rect::from_min_size(pos2(left, origin.y + self.tops[b.para.min(n)] + used + TOP), vec2(width, *h));
            used += TOP + h;
            if !ui.clip_rect().intersects(r) {
                continue;
            }
            // Swallow clicks that miss the buttons: they aren't for the text below.
            ui.interact(r, self.id.with(("marker-bar", b.change)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::Default);
            let (c, _) = color(b.kind);
            painter.rect(r, egui::CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, t.surface_soft, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
            painter.rect_filled(Rect::from_min_max(pos2(left - 3.0, r.min.y), pos2(left, r.max.y)), 0.0, c);
            if b.failed {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, ui.visuals().error_fg_color), StrokeKind::Outside);
            }
            let place = |k: usize| rects[k].translate(r.min.to_vec2() + PAD);
            let text = place(0);
            let resp = ui.interact(text, self.id.with(("marker-text", b.change)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let mut job = egui::text::LayoutJob::simple_singleline(b.text.clone(), font.clone(), t.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(text.width());
            let g = painter.layout_job(job);
            let p = pos2(text.min.x, text.center().y - g.size().y / 2.0);
            if resp.hovered() {
                painter.hline(p.x..=p.x + g.size().x, p.y + g.size().y - 1.5, Stroke::new(1.0_f32, t.text));
            }
            painter.galley(p, g, t.text);
            if resp.on_hover_text(&b.tip).clicked() {
                m.pressed = Some((b.change, None));
            }
            for (k, (label, tip, look)) in b.buttons.iter().enumerate() {
                let br = place(k + 1);
                let resp = ui.interact(br, self.id.with(("marker-btn", b.change, k)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let over = resp.hovered();
                let err = ui.visuals().error_fg_color;
                let (fill, line, ink) = match look {
                    Look::Primary => (if over { t.accent_hover } else { t.accent }, t.accent, t.on_accent),
                    Look::Danger => (if over { t.hover } else { t.bg }, err, err),
                    Look::Plain => (if over { t.hover } else { t.bg }, t.border, t.text),
                };
                painter.rect(br, 4.0, fill, Stroke::new(1.0_f32, line), StrokeKind::Inside);
                painter.text(br.center(), egui::Align2::CENTER_CENTER, label, font.clone(), ink);
                if resp.on_hover_text(tip).clicked() {
                    m.pressed = Some((b.change, Some(k)));
                }
            }
        }
    }

    /// Put `paras` in place of the document as one step to undo, whatever the
    /// document is locked against, with the caret at paragraph `at`.
    pub fn merge_in(&mut self, paras: Vec<cardmirror_core::Para>, at: usize) {
        self.checkpoint(super::EditKind::Other);
        self.doc.paras = paras;
        self.sel = super::Selection::caret(Pos::new(at.min(self.doc.paras.len() - 1), 0));
        self.moved();
    }
}
