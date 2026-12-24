//! What hover select and hat mode need from a document on screen: which word
//! the pointer is on, where words are, and the extra room for the labels.
//! Everything here is in the window's coordinates.

use cardmirror_core::pick::{self, Span};
use cardmirror_core::{Kind, Para, Pos};
use eframe::egui::{pos2, vec2, Pos2, Rect};

use super::{ink_rects, Display, Editor};

/// How far from a word the pointer still counts as on it.
const SLOP_X: f32 = 14.0;
const SLOP_Y: f32 = 7.0;
/// The room a label needs over each line, and above a paragraph.
const HAT_ROOM: f32 = 15.0;

/// A word (or, `exact`, a point between letters) under the pointer.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub span: Span,
    pub rect: Rect,
    /// Past the end of the word's line: near it, not on it.
    pub beyond: bool,
    pub exact: bool,
}

/// How firmly the word already pointed at is held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hold {
    /// A share of the line's height.
    pub grip: f32,
    /// A span is open: small slips off the line don't leave it.
    pub line: bool,
}

impl Editor {
    fn pick_shown(&self, para: usize, display: &Display) -> Option<(std::sync::Arc<eframe::egui::Galley>, eframe::egui::Vec2, usize)> {
        if self.doc.paras.get(para)?.kind == Kind::Raw || self.fused.get(para).copied().flatten().is_some() || self.tops.len() <= para + 1 {
            return None;
        }
        self.layouts.get(para)?.as_ref()?;
        Some((self.galley(para), (self.draw_origin + self.text_origin(para, display).to_vec2()).to_vec2(), self.prefix(para)))
    }

    /// The document's part of the window, if it was drawn in this pass.
    pub fn pick_view(&self, ctx: &eframe::egui::Context) -> Option<Rect> {
        self.drawn.filter(|(r, pass)| *pass == ctx.cumulative_pass_nr() && r.is_positive() && !self.reader_view).map(|d| d.0)
    }

    /// The text's boxes from `a` to `b`, one for each line in view.
    pub fn pick_rects(&self, a: Pos, b: Pos, display: &Display) -> Vec<Rect> {
        let Some((view, _)) = self.drawn else { return Vec::new() };
        let mut out = Vec::new();
        for k in a.para..=b.para.min(self.doc.paras.len().saturating_sub(1)) {
            let (Some(top), Some(end)) = (self.tops.get(k), self.tops.get(k + 1)) else { break };
            if self.draw_origin.y + end < view.min.y - 200.0 || self.draw_origin.y + top > view.max.y + 200.0 {
                continue;
            }
            let Some((g, o, pre)) = self.pick_shown(k, display) else { continue };
            let lo = if k == a.para { a.offset } else { 0 };
            let hi = if k == b.para { b.offset } else { self.doc.paras[k].len() };
            out.extend(ink_rects(&g, lo + pre, hi + pre).into_iter().map(|r| r.translate(o)));
        }
        out
    }

    /// The box of the letter after `p`, wherever it is.
    pub fn pick_letter(&self, p: Pos, display: &Display) -> Option<Rect> {
        let (g, o, pre) = self.pick_shown(p.para, display)?;
        ink_rects(&g, p.offset + pre, p.offset + pre + 1).first().map(|r| r.translate(o))
    }

    /// The caret's line at `p`, as tall as the letters beside it.
    pub fn pick_caret(&self, p: Pos, display: &Display) -> Option<Rect> {
        let at = |q: Pos, right: bool| self.pick_letter(q, display).map(|r| Rect::from_min_max(pos2(if right { r.max.x } else { r.min.x }, r.min.y), pos2(if right { r.max.x } else { r.min.x }, r.max.y)));
        at(p, false).or_else(|| at(Pos::new(p.para, p.offset.checked_sub(1)?), true))
    }

    /// A word's box: its part on the first line when it is broken.
    fn pick_word(&self, s: Span, display: &Display) -> Option<Rect> {
        let (g, o, pre) = self.pick_shown(s.from.para, display)?;
        ink_rects(&g, s.from.offset + pre, s.to.offset + pre).first().map(|r| r.translate(o))
    }

    /// The place in the text nearest `at`; None over a table or picture.
    pub fn pick_pos(&self, at: Pos2, display: &Display) -> Option<Pos> {
        let p = self.pos_at_screen(at, display);
        self.pick_shown(p.para, display)?;
        let near = |o: usize| pick::Block::from_para(&self.doc.paras[p.para], p.para).text.get(o).is_some_and(|c| *c == '\u{FFFC}');
        (!near(p.offset) && !(p.offset > 0 && near(p.offset - 1))).then_some(p)
    }

    /// The next word beside `s` on its line's side, over the gap.
    fn pick_beside(&self, s: Span, right: bool) -> Option<(Span, bool)> {
        let mut s = s;
        for _ in 0..3 {
            let at = if right { s.to } else { Pos::new(s.from.para, s.from.offset.checked_sub(1)?) };
            let (n, gap) = pick::unit_at(&self.doc, at, false)?;
            if if right { n.from < s.to } else { n.to > s.from } {
                return None;
            }
            if !gap {
                let b = pick::Block::from_para(&self.doc.paras[n.from.para], n.from.para);
                return Some((n, b.text[n.from.offset].is_alphanumeric()));
            }
            s = n;
        }
        None
    }

    /// What the pointer at `at` is on. `was` is what it was on before: the
    /// outline goes from there word by word, so it doesn't flicker.
    pub fn pick_hit(&self, at: Pos2, exact: bool, was: Option<Span>, hold: Hold, display: &Display) -> Option<Hit> {
        if exact {
            let p = self.pick_pos(at, display)?;
            pick::unit_at(&self.doc, p, false)?;
            let c = self.pick_caret(p, display)?;
            let on = at.y >= c.min.y - SLOP_Y && at.y <= c.max.y + SLOP_Y && (at.x - c.min.x).abs() <= SLOP_X * 2.0;
            return on.then_some(Hit { span: Span { from: p, to: p }, rect: c.expand2(vec2(1.0, 0.0)), beyond: false, exact });
        }
        if let Some(h) = was.and_then(|s| Some((s, self.pick_word(s, display)?))).and_then(|(s, r)| self.pick_walk(at, s, r, hold, display)) {
            return Some(h);
        }
        let (span, gap) = pick::pointed(&self.doc, self.pick_pos(at, display)?)?;
        let rect = self.pick_word(span, display).filter(|r| !gap && at.y >= r.min.y - SLOP_Y && at.y <= r.max.y + SLOP_Y)?;
        Some(Hit { span, rect, beyond: at.x < rect.min.x - SLOP_X || at.x > rect.max.x + SLOP_X, exact })
    }

    /// From the word it was on, along the line to the one it is on now; None
    /// when it left the line.
    fn pick_walk(&self, at: Pos2, span: Span, rect: Rect, hold: Hold, display: &Display) -> Option<Hit> {
        let slop = if hold.line { SLOP_Y.max(0.4 * rect.height()) } else { 3.0 };
        if at.y < rect.min.y - slop || at.y > rect.max.y + slop {
            return None;
        }
        let hit = |span, rect, beyond| Some(Hit { span, rect, beyond, exact: false });
        if at.x >= rect.min.x && at.x <= rect.max.x {
            return hit(span, rect, false);
        }
        let right = at.x > rect.max.x;
        let (mut s, mut r, mid) = (span, rect, rect.center().y);
        let mut grip = hold.grip * rect.height();
        for _ in 0..14 {
            let next = self.pick_beside(s, right).and_then(|(n, word)| Some((n, word, self.pick_word(n, display)?)));
            let Some((n, word, nr)) = next.filter(|(_, _, q)| mid >= q.min.y && mid <= q.max.y) else { return hit(s, r, true) };
            let mut edge = if right { (r.max.x + nr.min.x) / 2.0 } else { (r.min.x + nr.max.x) / 2.0 };
            if grip > 0.0 && word {
                let g = std::mem::take(&mut grip).min(nr.width() / 3.0);
                edge = if right { edge.max(nr.min.x + g) } else { edge.min(nr.max.x - g) };
            }
            if if right { at.x < edge } else { at.x > edge } {
                return hit(s, r, false);
            }
            (s, r) = (n, nr);
            if if right { at.x <= r.max.x } else { at.x >= r.min.x } {
                return hit(s, r, false);
            }
        }
        None
    }

    /// The box around the paragraphs of a card.
    pub fn pick_card(&self, card: &std::ops::Range<usize>) -> Option<Rect> {
        let l = self.layouts.get(card.start)?.as_ref()?;
        let top = self.tops.get(card.start)? + l.above;
        let o = self.draw_origin;
        Some(Rect::from_min_max(pos2(o.x + self.text_left, o.y + top), pos2(o.x + self.text_left + self.wrap, o.y + self.tops.get(card.end)?)))
    }

    /// Where the view is scrolled to.
    pub fn pick_scroll(&self) -> f32 {
        self.last_scroll_top
    }

    /// Where the top of the text is in the window.
    pub fn draw_y(&self) -> f32 {
        self.draw_origin.y
    }

    /// Scroll by `dy` on the next frame.
    pub fn pick_scroll_by(&mut self, dy: f32) {
        self.nudge += dy;
    }

    /// Keep the text at `p` where it is on screen while its lines open up or
    /// close (`holdingStill`).
    pub fn pick_hold_still(&mut self, p: Pos, display: &Display) {
        if let Some(r) = self.pick_letter(p, display) {
            self.still = Some((p, r.min.y - self.draw_origin.y - self.last_scroll_top));
        }
    }

    /// The scroll that puts what `pick_hold_still` held back where it was.
    pub(super) fn still_offset(&mut self, display: &Display) -> Option<f32> {
        let (p, y) = self.still.take()?;
        Some(self.pick_letter(p, display)?.min.y - self.draw_origin.y - y)
    }

    /// Paragraph `i` has room for labels over its lines.
    pub(super) fn hat_gap(&self, i: usize) -> f32 {
        if self.hat_paras.binary_search(&i).is_ok() { HAT_ROOM / 2.0 } else { 0.0 }
    }

    pub(super) fn open_lines(&self, i: usize, display: &Display, job: &mut eframe::egui::text::LayoutJob) {
        if self.hat_paras.binary_search(&i).is_err() {
            return;
        }
        for s in &mut job.sections {
            // A picture's line is as tall as the picture; hidden text takes none.
            if s.format.font_id.size > 2.5 && s.format.line_height.is_some() {
                s.format.line_height = Some(s.format.font_id.size * 1.2 + HAT_ROOM);
            }
        }
        let base = display.px(display.kind_pt(self.doc.paras[i].kind));
        job.strut = crate::fonts::doc_baseline(base, base * 1.2 + HAT_ROOM);
    }

    /// Something other than these modes changed the document since `stamp`.
    pub fn pick_stamp(&self) -> (u64, u64) {
        (self.changes as u64, self.remote_gen as u64)
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Forget the undo steps after `depth`: they changed nothing, or are one
    /// step with the one before them.
    pub fn undo_join(&mut self, depth: usize) {
        self.undo.truncate(depth);
    }

    /// Put `paras` back over the ones at `first`, keeping the undo history.
    pub fn pick_restore(&mut self, first: usize, paras: &[Para]) {
        self.doc.paras[first..first + paras.len()].clone_from_slice(paras);
        for p in &mut self.doc.paras[first..first + paras.len()] {
            p.touch();
        }
        self.changes += 1;
        self.dirty = true;
    }
}
