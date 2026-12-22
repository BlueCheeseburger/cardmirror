//! What Backspace, Delete, Enter and the style keys do where paragraphs meet:
//! at the edges of cards, and across them (`tag-keymap.ts`,
//! `whole-paragraph-delete.ts`, `boundary-cursor-keymap.ts`, the structural
//! half of `ribbon-commands.ts`).
//!
//! A card here is a tag (or analytic) and the body paragraphs after it, so
//! joining a paragraph into a tag, or a tag into the card above, would change
//! which card the rest belongs to. These rules say when that is allowed.

use crate::edit::Pos;
use crate::model::{new_heading_id, Doc, Kind, Marks, NumRole, Para};

fn is_head(k: Kind) -> bool {
    matches!(k, Kind::Tag | Kind::Analytic)
}

/// Font size and color off: what pressing a style's key on a paragraph that
/// already has that style resets.
fn strip_reapply(m: &mut Marks) {
    m.size = None;
    m.color = None;
}

/// Everything a paragraph's text loses when it becomes a heading or undertag.
/// Links, comments and Condense's pilcrows stay.
fn strip_promotion(m: &mut Marks) {
    strip_clear(m, true);
    m.bold_off = false;
    m.shading = None;
}

/// Clear on selected text. `highlight`: take the highlighting too.
fn strip_clear(m: &mut Marks, highlight: bool) {
    strip_clear_caret(m, highlight);
    m.underline_direct = false;
    m.evidence = None;
    m.undertag = false;
    m.analytic = false;
}

/// Clear with only a caret: direct formatting goes, named styles stay.
fn strip_clear_caret(m: &mut Marks, highlight: bool) {
    strip_reapply(m);
    m.font = None;
    m.bold = false;
    m.italic = false;
    m.strike = false;
    if highlight {
        m.highlight = None;
    }
}

/// Text for a plain paste (F2, `normalizeClipboardTextForPaste`): what PDFs
/// leave in it taken out (soft hyphens, zero-width characters, odd spaces),
/// and on one line, single-spaced, for a tag, cite line or undertag.
pub fn plain_paste(text: &str, one_line: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\u{00AD}' | '\u{200B}'..='\u{200D}' | '\u{FEFF}' => {}
            '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}' => out.push('\n'),
            '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => out.push(' '),
            c => out.push(c),
        }
    }
    if one_line { out.split_whitespace().collect::<Vec<_>>().join(" ") } else { out }
}

impl Para {
    fn each_mark(&mut self, f: impl Fn(&mut Marks)) {
        for r in &mut self.runs {
            f(&mut r.marks);
        }
        self.normalize();
        self.touch();
    }
}

impl Doc {
    /// The tag or analytic whose card paragraph `i` is in (`i` itself for one).
    pub fn card_head(&self, i: usize) -> Option<usize> {
        for k in (0..=i).rev() {
            match self.paras.get(k)?.kind {
                Kind::Tag | Kind::Analytic => return Some(k),
                Kind::Normal | Kind::Undertag | Kind::Raw => {}
                _ => return None,
            }
        }
        None
    }

    /// One past the last paragraph of the card headed by `head`.
    fn card_end(&self, head: usize) -> usize {
        (head + 1..self.paras.len()).find(|&k| self.paras[k].kind.is_heading()).unwrap_or(self.paras.len())
    }

    /// Nothing but spaces in it.
    fn blank(&self, i: usize) -> bool {
        let p = &self.paras[i];
        p.kind != Kind::Raw && p.runs.iter().all(|r| r.image.is_none() && r.note.is_none() && r.text.trim().is_empty())
    }

    fn end_of(&self, i: usize) -> Pos {
        Pos::new(i, self.paras[i].len())
    }

    /// Where the caret goes when the paragraph that was `i` is gone.
    fn after_removed(&self, i: usize) -> Pos {
        if i < self.paras.len() {
            Pos::new(i, 0)
        } else {
            self.end()
        }
    }

    /// Take out a blank card head that has paragraphs under it: they go to the
    /// card above, or stand alone.
    fn drop_head(&mut self, h: usize, back: bool) -> Pos {
        self.paras.remove(h);
        if back && h > 0 {
            self.end_of(h - 1)
        } else {
            Pos::new(h, 0)
        }
    }

    /// Backspace at the start (`back`) or Delete at the end of a card's head.
    fn head_edge(&mut self, i: usize, back: bool) -> Option<Pos> {
        let end = self.card_end(i);
        if self.blank(i) {
            if end > i + 1 {
                return Some(self.drop_head(i, back));
            }
            if self.paras.len() == 1 {
                self.paras[0] = Para::new(Kind::Normal, Vec::new());
                return Some(Pos::new(0, 0));
            }
            self.paras.remove(i);
            return Some(self.after_removed(i));
        }
        let kind = self.paras[i].kind;
        if back {
            let prev = i.checked_sub(1)?;
            if self.blank(prev) {
                self.paras.remove(prev);
                return Some(Pos::new(prev, 0));
            }
            // Two heads in a row: the first has no card text to lose.
            return (self.paras[prev].kind == kind).then(|| self.delete(self.end_of(prev), Pos::new(i, 0)));
        }
        (end == i + 1 && self.paras.get(end)?.kind == kind).then(|| self.delete(self.end_of(i), Pos::new(end, 0)))
    }

    /// Backspace at the start of paragraph `i`: where the caret goes, or None
    /// when the key does nothing there (card text never runs into the tag
    /// above it, nor a tag into the card before).
    pub fn join_back(&mut self, i: usize) -> Option<Pos> {
        if is_head(self.paras[i].kind) {
            return self.head_edge(i, true);
        }
        let prev = i.checked_sub(1)?;
        if self.paras[i].kind == Kind::Raw || self.paras[prev].kind == Kind::Raw {
            return Some(self.delete(self.end_of(prev), Pos::new(i, 0)));
        }
        if self.card_head(i) == Some(prev) {
            if self.blank(prev) {
                return Some(self.drop_head(prev, true));
            }
            // Only an empty line under the tag goes.
            return self.paras[i].is_empty().then(|| {
                self.paras.remove(i);
                self.end_of(prev)
            });
        }
        // An empty line above goes, and this paragraph keeps its style.
        if self.paras[prev].is_empty() {
            self.paras.remove(prev);
            return Some(Pos::new(prev, 0));
        }
        // A heading after a card doesn't run into the card's text.
        if self.paras[i].kind.is_heading() && self.card_head(prev).is_some() {
            return None;
        }
        Some(self.delete(self.end_of(prev), Pos::new(i, 0)))
    }

    /// Delete at the end of paragraph `i`, likewise.
    pub fn join_forward(&mut self, i: usize) -> Option<Pos> {
        if is_head(self.paras[i].kind) {
            return self.head_edge(i, false);
        }
        let next = i + 1;
        let nk = self.paras.get(next)?.kind;
        if self.paras[i].kind == Kind::Raw || nk == Kind::Raw {
            return Some(self.delete(self.end_of(i), Pos::new(next, 0)));
        }
        if self.card_head(i).is_some_and(|h| self.card_end(h) == next) {
            // The end of a card: only a blank tag after it goes.
            return (is_head(nk) && self.blank(next)).then(|| {
                self.paras.remove(next);
                self.end_of(i)
            });
        }
        if self.paras[i].is_empty() {
            self.paras.remove(i);
            return Some(Pos::new(i, 0));
        }
        if is_head(nk) && (!self.blank(next) || self.card_end(next) > next + 1) {
            return None;
        }
        Some(self.delete(self.end_of(i), Pos::new(next, 0)))
    }

    /// A blank head like the one of the card `i` is in, for card text that
    /// would lose its card.
    fn blank_head(&self, h: usize) -> Para {
        let mut p = Para::new(self.paras[h].kind, Vec::new());
        p.id = Some(new_heading_id());
        p.num_role = self.paras[h].num_role;
        p.num_restart = self.paras[h].num_restart;
        p.zone = self.paras[h].zone;
        p
    }

    /// Take `[a, b)` out and close the gap, for text that replaces it: the
    /// first paragraph keeps its style. When it is outside any card and the
    /// last one wasn't, what is left of that card keeps a (blank) tag.
    pub fn delete_joined(&mut self, a: Pos, b: Pos) -> Pos {
        let (a, b) = (self.clamp(a.min(b)), self.clamp(a.max(b)));
        let (i, j) = (a.para, b.para);
        let head = self.card_head(j).filter(|&h| i < j && h > i && self.card_head(i).is_none() && self.card_end(h) > j + 1).map(|h| self.blank_head(h));
        let at = self.delete(a, b);
        if let Some(h) = head {
            self.paras.insert(i + 1, h);
        }
        at
    }

    /// Backspace, Delete or Cut on a selection. Paragraphs that are selected
    /// whole go, line break and all; a paragraph cut from its start on keeps
    /// its own style.
    pub fn delete_selected(&mut self, a: Pos, b: Pos) -> Pos {
        let (a, b) = (self.clamp(a.min(b)), self.clamp(a.max(b)));
        let (i, j) = (a.para, b.para);
        if a == b || self.paras[i].kind == Kind::Raw || self.paras[j].kind == Kind::Raw {
            return self.delete(a, b);
        }
        let whole = a.offset == 0 && b.offset == self.paras[j].len();
        let (hi, hj) = (self.card_head(i), self.card_head(j));
        if i < j {
            let same_card = hi.is_some() && hi == hj;
            let at_end = b.offset == self.paras[j].len() && hj.map_or(true, |h| self.card_end(h) == j + 1);
            let leads = hi.is_none() || hi == Some(i);
            if a.offset == 0 && b.offset == 0 && ((same_card && hi == Some(i)) || (hj.is_none() && self.paras[j].is_empty())) {
                // The line it ends in front of isn't part of it.
                if hi == Some(i) {
                    self.delete(a, self.end_of(i));
                    self.paras.drain(i + 1..j);
                    return Pos::new(i + 1, 0);
                }
                self.paras.drain(i..j);
                return a;
            }
            if a.offset == 0 && ((leads && !same_card && !at_end) || (same_card && hi != Some(i) && !whole)) {
                // The last paragraph stays, less its selected start.
                self.delete(Pos::new(j, 0), b);
                let head = hj.filter(|&h| h > i && h < j && !same_card).map(|h| self.blank_head(h));
                let at = Pos::new(i + usize::from(head.is_some()), 0);
                // An emptied paragraph goes too, but a tag with text under it stays.
                self.paras.splice(i..j + usize::from(whole && hj != Some(j)), head);
                return at;
            }
            // A selection that ends at the start of a card whose text would be
            // left behind: that card stays as it is.
            if b.offset == 0 && j == i + 1 && hi.is_none() && hj == Some(j) && self.card_end(j) > j + 1 {
                return self.delete(a, self.end_of(i));
            }
        }
        let at = self.delete_joined(a, b);
        if whole && !is_head(self.paras[i].kind) && self.paras.len() > 1 {
            self.paras.remove(i);
            return self.after_removed(i);
        }
        at
    }

    /// Paste at `at`. One line of text joins the line it lands in. Several
    /// become paragraphs of their own there, the text around them staying
    /// apart, so a pasted tag stays a tag; only a heading takes the first
    /// line of pasted text as more of its own. Returns where the caret goes:
    /// the start of the text that followed, else the end of the paste.
    pub fn insert_pasted(&mut self, at: Pos, paras: &[Para]) -> Pos {
        let at = self.clamp(at);
        let Some(first) = paras.first() else { return at };
        let (kind, len) = (self.paras[at.para].kind, self.paras[at.para].len());
        let structural = first.kind.is_heading() || first.kind == Kind::Raw;
        if kind == Kind::Raw || (paras.len() == 1 && first.kind != Kind::Raw) || (len == 0 && (structural || !kind.is_heading())) {
            return self.insert_slice(at, paras);
        }
        if kind.is_heading() && !structural {
            if len > 0 {
                return self.insert_slice(at, paras);
            }
            let at = self.insert_slice(at, &paras[..1]);
            return self.insert_blocks(at, &paras[1..]);
        }
        let end = self.insert_blocks(at, paras);
        let table = self.paras[end.para].kind == Kind::Raw;
        if ((!structural && at.offset > 0 && at.offset < len) || table) && end.para + 1 < self.paras.len() {
            return Pos::new(end.para + 1, 0);
        }
        end
    }

    /// Enter over a selection, once it is out: `at` splits. The rest of a tag
    /// becomes card text; anything else keeps its style.
    pub fn split_replaced(&mut self, at: Pos) -> Pos {
        let kind = self.paras[at.para].kind;
        if kind == Kind::Raw {
            return self.split_para(at);
        }
        let i = self.paras[at.para].split_at(at.offset);
        let tail = self.paras[at.para].runs.split_off(i);
        self.paras[at.para].normalize();
        self.paras[at.para].touch();
        let mut p = Para::new(if is_head(kind) || tail.is_empty() { Kind::Normal } else { kind }, tail);
        p.zone = self.paras[at.para].zone;
        if p.kind.is_heading() {
            p.id = Some(new_heading_id());
        }
        if p.kind == kind {
            p.indent = self.paras[at.para].indent;
            p.spacing = self.paras[at.para].spacing.clone();
        }
        self.paras.insert(at.para + 1, p);
        Pos::new(at.para + 1, 0)
    }

    /// What text typed over `[a, b)` looks like: the first character it
    /// replaces. A link or comment carries on only if it also goes on after.
    pub fn marks_over(&self, a: Pos, b: Pos) -> Marks {
        let at = |p: Pos| {
            let mut n = 0;
            self.paras[p.para].runs.iter().find(|r| {
                n += r.text.chars().count();
                n > p.offset
            })
        };
        let Some(first) = at(a) else { return Marks::default() };
        let mut m = first.marks.for_typing();
        if let Some(next) = at(b) {
            m.link = first.marks.link.clone().filter(|l| next.marks.link.as_ref() == Some(l));
            m.comments = first.marks.comments.iter().filter(|c| next.marks.comments.contains(c)).cloned().collect();
        }
        m
    }

    /// The style keys (F4–F7, Mod-F7, Mod-F8) on `[a, b]`'s paragraphs. Text
    /// that becomes a heading or undertag takes that style's look, so its own
    /// formatting goes; a tag that becomes an analytic (or the other way) keeps
    /// it but for size and color; the same style again resets only those.
    pub fn restyle(&mut self, a: Pos, b: Pos, kind: Kind) {
        let caret = a == b;
        for i in a.para.min(b.para)..=a.para.max(b.para).min(self.paras.len() - 1) {
            let was = self.paras[i].kind;
            if was == Kind::Raw {
                continue;
            }
            let in_card = self.card_head(i).is_some();
            if (was == kind && (caret || in_card)) || (is_head(was) && is_head(kind)) {
                self.paras[i].each_mark(strip_reapply);
            } else {
                self.paras[i].each_mark(strip_promotion);
            }
            if was != kind {
                self.set_kind(Pos::new(i, 0), Pos::new(i, 0), kind);
                self.paras[i].spacing.clear();
                self.paras[i].align = None;
            }
            self.paras[i].indent = 0;
        }
    }

    /// Clear (F12). With only a caret (or over a whole paragraph) a heading or
    /// undertag also goes back to plain text; part of a paragraph only loses
    /// its formatting. Highlighting goes only with `highlight`.
    pub fn clear_to_normal(&mut self, a: Pos, b: Pos, highlight: bool) {
        let (a, b) = (self.clamp(a.min(b)), self.clamp(a.max(b)));
        for i in a.para..=b.para {
            let len = self.paras[i].len();
            if self.paras[i].kind == Kind::Raw {
                continue;
            }
            let (f, t) = (if i == a.para { a.offset } else { 0 }, if i == b.para { b.offset } else { len });
            if a == b {
                self.paras[i].each_mark(|m| strip_clear_caret(m, highlight));
            } else if f > 0 || t < len {
                self.apply_marks(Pos::new(i, f), Pos::new(i, t), |m| strip_clear(m, highlight));
                continue;
            } else {
                self.paras[i].each_mark(|m| strip_clear(m, highlight));
            }
            let p = &mut self.paras[i];
            if p.kind != Kind::Normal {
                p.kind = Kind::Normal;
                p.id = None;
                p.num_role = NumRole::None;
                p.num_restart = false;
                p.indent = 0;
                p.spacing.clear();
                p.align = None;
                p.starred = false;
                // A heading's direct underline becomes the body's Underline.
                p.normalize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Evidence, Run};
    use Kind::*;

    fn doc(ps: &[(Kind, &str)]) -> Doc {
        Doc::new(ps.iter().map(|(k, t)| Para::text_para(*k, t)).collect())
    }

    fn show(d: &Doc) -> Vec<(Kind, String)> {
        d.paras.iter().map(|p| (p.kind, p.text())).collect()
    }

    fn is(d: &Doc, want: &[(Kind, &str)]) {
        assert_eq!(show(d), want.iter().map(|(k, t)| (*k, t.to_string())).collect::<Vec<_>>());
    }

    fn p(para: usize, offset: usize) -> Pos {
        Pos::new(para, offset)
    }

    #[test]
    fn a_paste_keeps_its_lines_apart_from_the_text_around() {
        let two = [Para::text_para(Tag, "New"), Para::text_para(Normal, "card")];
        let mut d = doc(&[(Tag, "Old"), (Normal, "ab")]);
        d.insert_pasted(p(1, 1), &two);
        is(&d, &[(Tag, "Old"), (Normal, "a"), (Tag, "New"), (Normal, "card"), (Normal, "b")]);
        // One line joins the line it lands in.
        let mut d = doc(&[(Normal, "ab")]);
        assert_eq!(d.insert_pasted(p(0, 1), &[Para::text_para(Normal, "-")]), p(0, 2));
        is(&d, &[(Normal, "a-b")]);
        // A heading takes the first line of pasted text.
        let mut d = doc(&[(Tag, "")]);
        d.insert_pasted(p(0, 0), &[Para::text_para(Normal, "x"), Para::text_para(Normal, "y")]);
        is(&d, &[(Tag, "x"), (Normal, "y")]);
    }

    #[test]
    fn a_plain_paste_drops_what_pdfs_leave() {
        assert_eq!(plain_paste("co\u{ad}op\u{a0}a\u{200b}\r\nb", false), "coop a\nb");
        assert_eq!(plain_paste(" a\n  b ", true), "a b");
    }

    #[test]
    fn backspace_never_runs_card_text_into_its_tag() {
        let cards = [(Normal, "loose"), (Tag, "One"), (Normal, "body"), (Tag, "Two"), (Normal, ""), (Normal, "x")];
        let mut d = doc(&cards);
        assert_eq!(d.join_back(2), None);
        assert_eq!(d.join_back(3), None, "nor a tag into the card before");
        assert_eq!(d.join_forward(1), None);
        assert_eq!(d.join_forward(2), None);
        assert_eq!(d.join_forward(0), None);
        is(&d, &cards);
        // The empty line under a tag goes.
        assert_eq!(d.join_back(4), Some(p(3, 3)));
        is(&d, &[(Normal, "loose"), (Tag, "One"), (Normal, "body"), (Tag, "Two"), (Normal, "x")]);
        // Two bodies join.
        let mut d = doc(&[(Tag, "T"), (Normal, "a"), (Normal, "b")]);
        assert_eq!(d.join_back(2), Some(p(1, 1)));
        is(&d, &[(Tag, "T"), (Normal, "ab")]);
    }

    #[test]
    fn blank_tags_and_blank_lines_go_and_the_rest_keeps_its_style() {
        let mut d = doc(&[(Tag, "One"), (Normal, "body"), (Tag, ""), (Normal, "left")]);
        assert_eq!(d.clone().join_back(3), Some(p(1, 4)));
        assert_eq!(d.join_back(2), Some(p(1, 4)));
        is(&d, &[(Tag, "One"), (Normal, "body"), (Normal, "left")]);
        let mut d = doc(&[(Normal, ""), (Hat, "Hat")]);
        assert_eq!(d.clone().join_forward(0), Some(p(0, 0)));
        assert_eq!(d.join_back(1), Some(p(0, 0)));
        is(&d, &[(Hat, "Hat")]);
        let mut d = doc(&[(Tag, "")]);
        d.join_back(0);
        is(&d, &[(Normal, "")]);
        // Two tags in a row: the text joins and the second one's card stays.
        let mut d = doc(&[(Tag, "One"), (Tag, "Two"), (Normal, "b")]);
        assert_eq!(d.join_back(1), Some(p(0, 3)));
        is(&d, &[(Tag, "OneTwo"), (Normal, "b")]);
    }

    #[test]
    fn whole_paragraphs_go_with_their_line_breaks() {
        let all = [(Block, "B"), (Tag, "One"), (Normal, "aa"), (Normal, "bb"), (Hat, "H")];
        let del = |a, b| {
            let mut d = doc(&all);
            let at = d.delete_selected(a, b);
            (d, at)
        };
        let (d, at) = del(p(0, 0), p(0, 1));
        is(&d, &all[1..]);
        assert_eq!(at, p(0, 0));
        // A tag that is selected whole stays, empty, while it has text under it.
        let (d, _) = del(p(1, 0), p(1, 3));
        is(&d, &[(Block, "B"), (Tag, ""), (Normal, "aa"), (Normal, "bb"), (Hat, "H")]);
        let (d, at) = del(p(0, 0), p(2, 2));
        is(&d, &[(Tag, ""), (Normal, "bb"), (Hat, "H")]);
        assert_eq!(at, p(1, 0));
        // From the start of one to the middle of another: the last one's style.
        let (d, _) = del(p(0, 0), p(1, 1));
        is(&d, &[(Tag, "ne"), (Normal, "aa"), (Normal, "bb"), (Hat, "H")]);
        // A tag and what follows it, up to the start of a line.
        let (d, at) = del(p(1, 0), p(3, 0));
        is(&d, &[(Block, "B"), (Tag, ""), (Normal, "bb"), (Hat, "H")]);
        assert_eq!(at, p(2, 0));
        // Into a card from outside it: what is left keeps a tag.
        let (d, _) = del(p(0, 1), p(1, 1));
        is(&d, &[(Block, "Bne"), (Tag, ""), (Normal, "aa"), (Normal, "bb"), (Hat, "H")]);
    }

    #[test]
    fn a_style_key_again_only_resets_and_a_new_style_takes_the_formatting() {
        let m = Marks { bold: true, size: Some(30), link: Some("u".into()), evidence: Some(Evidence::Emphasis), highlight: Some("yellow".into()), ..Marks::default() };
        let mut d = Doc::new(vec![Para::new(Tag, vec![Run::new("One", m.clone())])]);
        d.restyle(p(0, 0), p(0, 0), Tag);
        assert_eq!(d.paras[0].kind, Tag, "F7 on a tag leaves it a tag");
        assert_eq!(d.paras[0].runs[0].marks, Marks { size: None, ..m.clone() });
        d.restyle(p(0, 0), p(0, 0), Block);
        assert_eq!(d.paras[0].kind, Block);
        assert_eq!(d.paras[0].runs[0].marks, Marks { link: Some("u".into()), ..Marks::default() });
    }

    #[test]
    fn clear_keeps_what_isnt_formatting_and_named_styles_at_a_caret() {
        let m = Marks { bold: true, superscript: true, comments: vec!["4".into()], shading: Some("C0C0C0".into()), highlight: Some("yellow".into()), evidence: Some(Evidence::Cite), ..Marks::default() };
        let d = Doc::new(vec![Para::new(Undertag, vec![Run::new("Smith 24", m.clone())])]);
        let mut c = d.clone();
        c.clear_to_normal(p(0, 2), p(0, 2), false);
        assert_eq!((c.paras[0].kind, &c.paras[0].runs[0].marks), (Normal, &Marks { bold: false, ..m.clone() }));
        let mut w = d.clone();
        w.clear_to_normal(p(0, 0), p(0, 8), true);
        assert_eq!((w.paras[0].kind, &w.paras[0].runs[0].marks), (Normal, &Marks { bold: false, evidence: None, highlight: None, ..m.clone() }));
        let mut part = d.clone();
        part.clear_to_normal(p(0, 0), p(0, 5), false);
        assert_eq!((part.paras[0].kind, part.paras[0].runs.len()), (Undertag, 2), "part of a line keeps its style");
        assert_eq!(part.paras[0].runs[1].marks, m);
    }

    #[test]
    fn enter_over_a_selection_leaves_tag_text_as_card_text() {
        let mut d = doc(&[(Tag, "One two three")]);
        let at = d.delete_joined(p(0, 4), p(0, 7));
        assert_eq!(d.split_replaced(at), p(1, 0));
        is(&d, &[(Tag, "One "), (Normal, " three")]);
    }
}
