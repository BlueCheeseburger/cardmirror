//! What a "send" command takes (`send-normalize.ts`, `speech-doc-send.ts`):
//! a selection grows or shrinks to whole cards and sections, so what arrives
//! can be placed without splitting a card.

use std::ops::Range;

use crate::{Doc, Kind, Pos};

/// One top-level piece of the document: a heading, a whole card, a loose
/// paragraph, or a live zone. `at..end` counts as the TypeScript positions do,
/// so "past half of it" means the same here.
struct Top {
    paras: Range<usize>,
    at: usize,
    end: usize,
    kind: Kind,
    zone: bool,
}

impl Top {
    fn heading(&self) -> bool {
        !self.zone && matches!(self.kind, Kind::Pocket | Kind::Hat | Kind::Block)
    }
    fn structural(&self) -> bool {
        self.heading() || !self.zone && matches!(self.kind, Kind::Tag | Kind::Analytic)
    }
    fn nearest(&self, p: usize) -> usize {
        if 2 * p <= self.at + self.end { self.at } else { self.end }
    }
}

/// The top-level pieces, and where each paragraph's text starts.
fn tops(doc: &Doc) -> (Vec<Top>, Vec<usize>) {
    let (mut out, mut starts, mut pos, mut i) = (Vec::new(), Vec::new(), 0, 0);
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        let card = matches!(p.kind, Kind::Tag | Kind::Analytic);
        let paras = match p.zone {
            Some(z) => i..doc.paras[i..].iter().position(|q| q.zone != Some(z)).map_or(doc.paras.len(), |n| i + n),
            None if card => {
                let r = doc.card_range(i);
                i..r.clone().find(|&k| doc.paras[k].zone.is_some()).unwrap_or(r.end)
            }
            None => i..i + 1,
        };
        let wraps = card || p.zone.is_some();
        let at = pos;
        pos += wraps as usize;
        for k in paras.clone() {
            starts.push(pos + 1);
            pos += doc.paras[k].len() + 2;
        }
        pos += wraps as usize;
        out.push(Top { paras: paras.clone(), at, end: pos, kind: p.kind, zone: p.zone.is_some() });
        i = paras.end;
    }
    (out, starts)
}

impl Doc {
    /// The card, or heading with its section, the cursor is in. None in a
    /// loose paragraph.
    pub fn enclosing_unit(&self, at: usize) -> Option<Range<usize>> {
        let p = self.paras.get(at)?;
        let head = match p.kind {
            Kind::Pocket | Kind::Hat | Kind::Block => at,
            _ => crate::cites::card_head(self, at)?,
        };
        Some(self.section_range(head))
    }

    /// The whole cards and sections a selection stands for
    /// (`normalizeSelectionForSend`). None when it holds only loose text.
    pub fn send_range(&self, from: Pos, to: Pos) -> Option<Range<usize>> {
        // Inside a live zone: the cards of it that the selection touches.
        if let Some(z) = self.paras.get(from.para)?.zone.filter(|z| self.paras.get(to.para).and_then(|p| p.zone) == Some(*z)) {
            let zone = self.zone_range(z)?;
            let unit = |i: usize| crate::cites::card_head(self, i).filter(|h| zone.contains(h)).map_or(i..i + 1, |h| self.card_range(h));
            return Some(unit(from.para).start..unit(to.para).end.min(zone.end));
        }
        let (tops, starts) = tops(self);
        let (from, to) = (starts[from.para] + from.offset, starts[to.para] + to.offset);
        let end = tops.last()?.end;
        let holding = |p: usize| tops.iter().position(|t| p >= t.at && p < t.end);
        let next_unit = |i: usize| tops[i.min(tops.len())..].iter().find(|t| t.structural()).map_or(end, |t| t.at);
        // A heading brings its section; anything else is only itself.
        let whole = |t: &Top| if t.heading() { self.section_range(t.paras.start).end } else { t.paras.end };

        let stop = match holding(to).map(|i| &tops[i]) {
            None => end,
            Some(t) if t.heading() => if to > t.at + 1 { t.end } else { t.at },
            Some(t) => t.nearest(to),
        };
        let start = match holding(from) {
            None => end,
            Some(i) if tops[i].heading() => if tops[i].nearest(from) == tops[i].at { tops[i].at } else { next_unit(i + 1) },
            Some(i) if tops[i].structural() => tops[i].nearest(from),
            Some(i) => {
                // Loose text under a heading: most of it brings the heading.
                let a = tops[..i].iter().rposition(|t| t.structural()).map_or(0, |k| k + 1);
                let b = tops[i..].iter().position(|t| t.structural()).map_or(tops.len(), |k| i + k);
                let (mut all, mut picked) = ((b - a).saturating_sub(1), 0);
                for k in tops[a].paras.start..tops[b - 1].paras.end {
                    let (s, n) = (starts[k], self.paras[k].len());
                    all += n;
                    picked += to.min(s + n).saturating_sub(from.max(s));
                    picked += (k > tops[a].paras.start && from < s && to >= s) as usize;
                }
                if a > 0 && tops[a - 1].heading() && all > 0 && picked * 4 > all * 3 { tops[a - 1].at } else { next_unit(b) }
            }
        };
        if start >= stop {
            // Nothing whole: the card or heading with the most of it.
            let over = |t: &Top| to.min(t.end).saturating_sub(from.max(t.at));
            let mut best: Option<&Top> = None;
            for t in tops.iter().filter(|t| t.structural() && over(t) > 0) {
                if best.is_none_or(|b| over(t) > over(b)) {
                    best = Some(t);
                }
            }
            return best.map(|t| t.paras.start..whole(t));
        }
        let first = tops.iter().position(|t| t.at >= start)?;
        let last = tops.iter().rposition(|t| t.end <= stop)?;
        (first <= last && tops[first..=last].iter().any(|t| t.structural())).then(|| tops[first].paras.start..whole(&tops[last]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    fn doc(rows: &[(Kind, &str)]) -> Doc {
        Doc::new(rows.iter().map(|(k, t)| Para::new(*k, vec![Run::new(t.to_string(), Marks::default())])).collect())
    }

    fn sample() -> Doc {
        doc(&[
            (Kind::Block, "Block words"),
            (Kind::Normal, "Intro text"),
            (Kind::Tag, "Tag one"),
            (Kind::Normal, "Body one is long"),
            (Kind::Tag, "Tag two"),
            (Kind::Normal, "Body two"),
            (Kind::Block, "Next block"),
            (Kind::Tag, "Tag three"),
        ])
    }

    fn send(d: &Doc, a: (usize, usize), b: (usize, usize)) -> Option<Range<usize>> {
        d.send_range(Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    #[test]
    fn a_selection_sends_whole_cards() {
        let d = sample();
        // Part of a body: its card.
        assert_eq!(send(&d, (3, 2), (3, 6)), Some(2..4));
        // Most of one card and most of the next: both.
        assert_eq!(send(&d, (2, 2), (5, 7)), Some(2..6));
        // The end of one and most of the next: only the next.
        assert_eq!(send(&d, (3, 14), (5, 7)), Some(4..6));
    }

    #[test]
    fn a_heading_at_the_end_brings_its_section() {
        let d = sample();
        assert_eq!(send(&d, (4, 0), (6, 3)), Some(4..8));
        // Only as far as its very start: not sent.
        assert_eq!(send(&d, (4, 0), (6, 0)), Some(4..6));
        // The second half of a heading: on to the first card.
        assert_eq!(send(&d, (0, 9), (3, 16)), Some(2..4));
    }

    #[test]
    fn loose_text_needs_a_heading() {
        let d = sample();
        // All of the intro: its heading comes along.
        assert_eq!(send(&d, (1, 0), (3, 16)), Some(0..4));
        // Some of it: trimmed to the card.
        assert_eq!(send(&d, (1, 6), (3, 16)), Some(2..4));
        assert_eq!(send(&d, (1, 2), (1, 5)), None);
    }

    #[test]
    fn a_bare_cursor_sends_what_it_is_in() {
        let d = sample();
        assert_eq!(d.enclosing_unit(3), Some(2..4));
        assert_eq!(d.enclosing_unit(0), Some(0..6));
        assert_eq!(d.enclosing_unit(1), None);
    }
}
