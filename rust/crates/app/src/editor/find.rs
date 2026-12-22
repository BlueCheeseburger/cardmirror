//! The document's side of the Find bar: the matches, the current one, and
//! replacing. They follow edits, so the bar can stay open while typing.

use cardmirror_core::find::{Match, Query};

use super::*;

#[derive(Default)]
pub struct Find {
    pub query: Query,
    /// In document order, instead of by kind of text (`openFindByProximity`).
    pub flat: bool,
    pub matches: Vec<Match>,
    pub current: usize,
    /// Only look here (Search within selection).
    pub scope: Option<(Pos, Pos)>,
    /// Matches are counted from here: where the caret was when the bar opened.
    anchor: Pos,
    /// The paragraphs last looked through, by revision and length.
    seen: Vec<(u64, usize)>,
    at_change: u64,
    /// Bring the current match into view.
    pub(super) reveal: bool,
}

/// How an edit moved the text: which paragraphs are still the same ones.
struct Shift {
    /// Untouched paragraphs before and after what changed.
    head: usize,
    tail: usize,
    old: usize,
    new: usize,
}

impl Shift {
    fn para(&self, i: usize) -> Option<usize> {
        if i < self.head {
            Some(i)
        } else if i >= self.old - self.tail {
            Some(i + self.new - self.old)
        } else {
            None
        }
    }

    /// Where `p` is now. Inside what changed, it stays as far from the start
    /// of it, or with `back` from the end.
    fn pos(&self, p: Pos, back: bool, old: &[(u64, usize)], paras: &[Para]) -> Pos {
        if let Some(i) = self.para(p.para) {
            return Pos::new(i, p.offset);
        }
        if back {
            let i = (p.para + self.new).saturating_sub(self.old).clamp(self.head.min(self.new - 1), self.new - 1);
            let left = old[p.para].1.saturating_sub(p.offset);
            return Pos::new(i, paras[i].len().saturating_sub(left));
        }
        let i = p.para.min(self.new - 1);
        Pos::new(i, p.offset.min(paras[i].len()))
    }
}

impl Editor {
    /// Look for `query`, from the first match on.
    pub fn search(&mut self, query: Query) {
        self.find.query = query;
        self.find.matches = self.find.query.in_paras(&self.doc.paras, 0..self.doc.paras.len(), self.find.scope);
        self.sort_matches();
        self.find.current = 0;
        self.remember_searched();
        self.show_match();
    }

    /// What is selected, in a table's cell too.
    pub fn picked_text(&self) -> String {
        match &self.cell_edit {
            Some(ce) => {
                let (a, b) = (ce.sel.0.min(ce.sel.1), ce.sel.0.max(ce.sel.1));
                ce.text.chars().skip(a).take(b - a).collect()
            }
            None => self.selected_text(),
        }
    }

    /// The Find bar has opened: matches count from the caret.
    pub fn find_from_here(&mut self, flat: bool) {
        self.find.flat = flat;
        self.find.anchor = self.sel.head;
    }

    pub fn close_find(&mut self) {
        self.find = Find { flat: self.find.flat, ..Find::default() };
    }

    fn remember_searched(&mut self) {
        self.find.seen = self.doc.paras.iter().map(|p| (p.rev, p.len())).collect();
        self.find.at_change = self.changes;
    }

    /// Both orders walk from the anchor to the end, then wrap (`sortMatches`).
    /// Categorized (the default) puts headings first, then tags, analytics,
    /// undertags, cites (cite-marked text before the rest of a cite
    /// paragraph) and everything else.
    fn sort_matches(&mut self) {
        let (anchor, doc) = (self.find.anchor, &self.doc);
        let flat = self.find.flat;
        let order = &self.opts.find_order;
        self.find.matches.sort_by_cached_key(|m| {
            let (kind, sub) = if flat { (0, 0) } else { category(doc, m) };
            let rank = if flat { 0 } else { order.iter().position(|c| c == CATEGORIES[kind].0).unwrap_or(if order.is_empty() { kind } else { order.len() }) };
            (rank, sub, m.start() < anchor, m.para, m.cell, m.from)
        });
    }

    /// Follow what was edited since the last look. Only the paragraphs that
    /// changed are searched again.
    pub fn refresh_find(&mut self) {
        if self.find.query.text.is_empty() || self.find.at_change == self.changes || self.doc.paras.is_empty() {
            return;
        }
        let paras = &self.doc.paras;
        let old = std::mem::take(&mut self.find.seen);
        let same = |(a, b): (&(u64, usize), &Para)| a.0 == b.rev;
        let head = old.iter().zip(paras).take_while(|&(a, b)| same((a, b))).count();
        let most = old.len().min(paras.len()) - head;
        let tail = old.iter().rev().zip(paras.iter().rev()).take(most).take_while(|&(a, b)| same((a, b))).count();
        let s = Shift { head, tail, old: old.len(), new: paras.len() };
        if head == old.len() && old.len() == paras.len() {
            self.find.seen = old;
            self.find.at_change = self.changes;
            return;
        }
        let f = &mut self.find;
        f.anchor = s.pos(f.anchor, false, &old, paras);
        let had = f.scope;
        f.scope = f.scope.map(|(a, b)| (s.pos(a, false, &old, paras), s.pos(b, true, &old, paras))).filter(|(a, b)| a < b);
        let current = f.matches.get(f.current).map(|m| s.para(m.para).map_or(Pos::new(m.para, m.from), |i| Pos::new(i, m.from)));
        if f.matches.len() >= cardmirror_core::find::CAP || (had.is_some() && f.scope.is_none()) {
            f.matches = f.query.in_paras(paras, 0..paras.len(), f.scope);
        } else {
            f.matches.retain_mut(|m| s.para(m.para).map(|i| m.para = i).is_some());
            f.matches.extend(f.query.in_paras(paras, head..paras.len() - tail, f.scope));
            f.matches.truncate(cardmirror_core::find::CAP);
        }
        self.sort_matches();
        let f = &mut self.find;
        f.current = f.matches.iter().position(|m| Some(m.start()) == current).unwrap_or(f.current.min(f.matches.len().saturating_sub(1)));
        self.remember_searched();
    }

    pub fn find_step(&mut self, back: bool) {
        let n = self.find.matches.len();
        if n > 0 {
            self.find.current = (self.find.current + if back { n - 1 } else { 1 }) % n;
            self.show_match();
        }
    }

    pub fn find_go(&mut self, i: usize) {
        self.find.current = i.min(self.find.matches.len().saturating_sub(1));
        self.show_match();
    }

    /// Select the current match and bring it to the middle of the view.
    fn show_match(&mut self) {
        let Some(&m) = self.find.matches.get(self.find.current) else { return };
        self.cell_edit = None;
        self.cell_sel = None;
        match m.cell {
            Some((r, c)) => {
                self.sel = Selection::caret(Pos::new(m.para, 0));
                self.enter_cell(m.para, r, c);
                if let Some(ce) = &mut self.cell_edit {
                    ce.sel = (m.from, m.to);
                    ce.focus = false;
                }
            }
            None => self.sel = Selection { anchor: m.start(), head: m.end() },
        }
        self.find.reveal = true;
    }

    /// The current match is what's selected: nobody has picked anything else.
    pub fn on_match(&self) -> bool {
        self.find.matches.get(self.find.current).is_some_and(|m| match (&self.cell_edit, m.cell) {
            (Some(ce), Some(at)) => (ce.para, ce.r, ce.c) == (m.para, at.0, at.1) && ce.sel == (m.from, m.to),
            (None, None) => self.sel.from() == m.start() && self.sel.to() == m.end(),
            _ => false,
        })
    }

    /// Paint the matches in paragraph `i`, laid out as `g` at `o` after `pre`
    /// characters: under its text or, `over` it, the current one's outline and
    /// the ones that a highlight would hide.
    pub(super) fn paint_hits(&self, painter: &egui::Painter, colors: &crate::chrome::FindColors, g: &Galley, i: usize, pre: usize, o: Pos2, over: bool) {
        for (k, m) in self.find.matches.iter().enumerate().filter(|(_, m)| m.para == i && m.cell.is_none()) {
            let current = k == self.find.current;
            let covered = self.doc.paras[i].marks_at(m.from + 1).covered();
            // The selection stands for the current one's color.
            let fill = over == covered && !(current && self.on_match());
            for r in range_rects(g, m.from + pre, m.to + pre) {
                colors.paint(painter, r.translate(o.to_vec2()), current, fill, over);
            }
        }
    }

    /// Put `with` in place of the current match, in its formatting, and go to
    /// the next one.
    pub fn replace_current(&mut self, with: &str) {
        self.refresh_find();
        let Some(&m) = self.find.matches.get(self.find.current) else { return };
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.swap_text(&[m], with);
        let at = self.find.current;
        self.refresh_find();
        self.find_go(at);
    }

    /// Replace every match, as one undo step. Returns how many.
    pub fn replace_all(&mut self, with: &str) -> usize {
        self.refresh_find();
        let mut all = self.find.matches.clone();
        if all.is_empty() || self.locked() {
            return 0;
        }
        self.checkpoint(EditKind::Other);
        // From the end, so the ones before keep their places.
        all.sort_by_key(|m| std::cmp::Reverse((m.para, m.cell, m.from)));
        self.swap_text(&all, with);
        self.cell_edit = None;
        self.sel = Selection::caret(self.doc.clamp(self.sel.from()));
        self.refresh_find();
        all.len()
    }

    /// `at`: from the last match to the first.
    fn swap_text(&mut self, at: &[Match], with: &str) {
        let put = |doc: &mut Doc, a: Pos, b: Pos| {
            let marks = doc.paras[a.para].marks_at(a.offset + 1);
            doc.delete(a, b);
            if !with.is_empty() {
                doc.insert_text(a, with, &marks);
            }
        };
        let mut rest = at;
        while let Some(m) = rest.first() {
            let n = rest.iter().take_while(|o| m.cell.is_some() && (o.para, o.cell) == (m.para, m.cell)).count().max(1);
            let (these, after) = rest.split_at(n);
            rest = after;
            let Some((r, c)) = m.cell else {
                put(&mut self.doc, m.start(), m.end());
                continue;
            };
            let Some(mut g) = self.table_grid(m.para) else { continue };
            let cell = g.cell(r, c);
            let mut d = Doc::new(cell.paras.clone());
            for t in these {
                put(&mut d, cell.pos(t.from), cell.pos(t.to));
            }
            g.set_cell(r, c, Cell { header: cell.header, tc_pr: cell.tc_pr.clone(), ..Cell::of(d.paras) });
            self.set_table_grid(m.para, g, false);
        }
    }
}

/// The kinds of text in their usual order, with their names in the results.
pub const CATEGORIES: [(&str, &str); 6] = [("heading", "Heading"), ("tag", "Tag"), ("analytic", "Analytic"), ("undertag", "Undertag"), ("cite", "Cite"), ("other", "Body")];

/// What kind of text a match is in (an index into [`CATEGORIES`]), and whether
/// it comes after others of its kind: text of a cite line that isn't the cite.
pub fn category(doc: &Doc, m: &Match) -> (usize, u8) {
    let Some(p) = doc.paras.get(m.para) else { return (5, 0) };
    let kind = match p.kind {
        Kind::Pocket | Kind::Hat | Kind::Block => 0,
        Kind::Tag => 1,
        Kind::Analytic => 2,
        Kind::Undertag => 3,
        Kind::Normal if p.has_cite() => {
            let mut at = 0;
            let cited = p.runs.iter().any(|r| {
                let a = at;
                at += r.text.chars().count();
                a < m.to && at > m.from && r.marks.evidence == Some(cardmirror_core::Evidence::Cite)
            });
            return (4, !cited as u8);
        }
        _ => 5,
    };
    (kind, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> Query {
        Query { text: text.into(), ..Query::default() }
    }

    fn editor(paras: &[(Kind, &str)]) -> Editor {
        Editor::new(Doc::new(paras.iter().map(|(k, t)| Para::text_para(*k, *t)).collect()), egui::Id::new("t"))
    }

    fn at(e: &Editor) -> Vec<(usize, usize)> {
        e.find.matches.iter().map(|m| (m.para, m.from)).collect()
    }

    #[test]
    fn matches_come_by_category_unless_flat() {
        let mut e = editor(&[(Kind::Normal, "cat body"), (Kind::Tag, "cat tag"), (Kind::Block, "cat block")]);
        e.search(q("cat"));
        assert_eq!(at(&e), [(2, 0), (1, 0), (0, 0)], "heading, then tag, then the rest");
        e.sel = Selection::caret(Pos::new(1, 0));
        e.find_from_here(true);
        e.search(q("cat"));
        assert_eq!(at(&e), [(1, 0), (2, 0), (0, 0)], "from the caret, then around");
    }

    #[test]
    fn stepping_never_reorders_and_typing_keeps_up() {
        let mut e = editor(&[(Kind::Normal, "cat one"), (Kind::Normal, "none"), (Kind::Normal, "a cat")]);
        e.find_from_here(true);
        e.search(q("cat"));
        e.find_step(false);
        assert!(e.on_match());
        assert_eq!((e.find.current, e.sel.from()), (1, Pos::new(2, 2)));
        // Typed elsewhere: the same match stays the current one.
        e.sel = Selection::caret(Pos::new(1, 4));
        e.insert_text(" cat");
        e.enter(false);
        e.refresh_find();
        assert_eq!(at(&e), [(0, 0), (1, 5), (3, 2)]);
        assert_eq!(e.find.current, 2);
        e.undo();
        e.refresh_find();
        assert_eq!(e.find.matches, e.find.query.in_doc(&e.doc));
    }

    #[test]
    fn replacing_goes_on_to_the_next_and_keeps_formatting() {
        let mut e = editor(&[(Kind::Normal, "cat cat cat")]);
        e.doc.apply_marks(Pos::new(0, 4), Pos::new(0, 7), |m| m.bold = true);
        e.search(q("CAT"));
        e.find_step(false);
        e.replace_current("a cat");
        assert_eq!(e.doc.paras[0].text(), "cat a cat cat");
        assert_eq!(e.doc.paras[0].runs[1].text, "a cat");
        assert!(e.doc.paras[0].runs[1].marks.bold);
        assert_eq!(e.replace_all("x"), 3);
        assert_eq!(e.doc.paras[0].text(), "x a x x");
        assert!(e.find.matches.is_empty());
        e.undo();
        assert_eq!(e.doc.paras[0].text(), "cat a cat cat", "one step");
    }

    #[test]
    fn a_scope_grows_with_what_is_typed_in_it() {
        let mut e = editor(&[(Kind::Normal, "cat"), (Kind::Normal, "a cat"), (Kind::Normal, "b"), (Kind::Normal, "cat")]);
        e.find.scope = Some((Pos::new(1, 0), Pos::new(2, 1)));
        e.search(q("cat"));
        assert_eq!(at(&e), [(1, 2)]);
        e.sel = Selection::caret(Pos::new(2, 1));
        e.insert_text(" cat");
        e.refresh_find();
        e.sel = Selection::caret(Pos::new(0, 0));
        e.insert_text("x");
        e.enter(false);
        e.refresh_find();
        assert_eq!(at(&e), [(2, 2), (3, 2)]);
        assert_eq!(e.find.scope, Some((Pos::new(2, 0), Pos::new(3, 5))));
    }

    #[test]
    fn a_table_is_searched_and_replaced_in() {
        let t = Para::table(None, None, Grid::plain(vec![vec!["cat cat".into(), "no".into()]]));
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "cat"), t]), egui::Id::new("t"));
        e.search(q("cat"));
        e.find_step(false);
        e.find_step(false);
        assert!(e.on_match());
        assert_eq!(e.cell_at_caret(), Some((1, 0, 0)));
        e.replace_current("dog");
        assert_eq!(e.table_grid(1).unwrap().text[0][0], "cat dog");
        assert_eq!(e.replace_all("c"), 2);
        assert_eq!((e.doc.paras[0].text().as_str(), e.table_grid(1).unwrap().text[0][0].as_str()), ("c", "c dog"));
    }
}
