//! Where the caret goes on Option/Ctrl + arrow keys and Page Up / Page Down
//! (`word-selection-keymap.ts`): by word, by paragraph, by heading. None means
//! there is nowhere further to go that way.

use crate::edit::{Pos, Selection};
use crate::model::Doc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Word,
    Space,
    Tab,
    Punct,
}

pub(crate) fn class(c: char) -> Class {
    match c {
        '\t' => Class::Tab,
        '\'' | '\u{2019}' => Class::Word,
        c if c.is_alphanumeric() => Class::Word,
        c if c.is_whitespace() => Class::Space,
        _ => Class::Punct,
    }
}

/// Part of a word: a letter, a digit or an apostrophe.
pub fn is_word(c: char) -> bool {
    class(c) == Class::Word
}

/// Start of the word or punctuation that ends at or before `at`.
fn unit_before(cs: &[Class], at: usize) -> usize {
    let mut i = at.min(cs.len());
    while i > 0 && cs[i - 1] == Class::Space {
        i -= 1;
    }
    if i == 0 || cs[i - 1] == Class::Tab {
        // A tab is a stop of its own, but not together with spaces after it.
        return if i > 0 && i == at { i - 1 } else { i };
    }
    let c = cs[i - 1];
    while i > 0 && cs[i - 1] == c {
        i -= 1;
    }
    i
}

/// Start of the next word: past this one and the spaces after it.
fn unit_after(cs: &[Class], at: usize) -> usize {
    let Some(&c) = cs.get(at) else { return cs.len() };
    if c == Class::Tab {
        return at + 1;
    }
    let mut i = at;
    while cs.get(i) == Some(&c) {
        i += 1;
    }
    while c != Class::Space && cs.get(i) == Some(&Class::Space) {
        i += 1;
    }
    i
}

impl Doc {
    fn classes(&self, para: usize) -> Vec<Class> {
        self.paras[para].runs.iter().flat_map(|r| r.text.chars()).map(class).collect()
    }

    /// Option/Ctrl + Left or Right. Without `extend` a selection collapses to
    /// its near edge, or to the edge of the word it cuts through.
    pub fn by_word(&self, sel: Selection, forward: bool, extend: bool) -> Option<Pos> {
        let step = |cs: &[Class], at| if forward { unit_after(cs, at) } else { unit_before(cs, at) };
        if !sel.is_empty() && !extend {
            let p = if forward { sel.to() } else { sel.from() };
            let cs = self.classes(p.para);
            let inside = p.offset > 0 && p.offset < cs.len() && cs[p.offset - 1] == cs[p.offset] && matches!(cs[p.offset], Class::Word | Class::Punct);
            return Some(if inside { Pos::new(p.para, step(&cs, p.offset)) } else { p });
        }
        let h = sel.head;
        if forward && h.offset >= self.paras[h.para].len() {
            return (h.para + 1 < self.paras.len()).then(|| Pos::new(h.para + 1, 0));
        }
        if !forward && h.offset == 0 {
            return h.para.checked_sub(1).map(|p| Pos::new(p, self.paras[p].len()));
        }
        Some(Pos::new(h.para, step(&self.classes(h.para), h.offset)))
    }

    /// Option/Ctrl + Up or Down. Extending down stops at paragraph ends, so
    /// what is selected is what you see.
    pub fn by_paragraph(&self, sel: Selection, forward: bool, extend: bool) -> Option<Pos> {
        let p = match (sel.is_empty() || extend, forward) {
            (true, _) => sel.head,
            (_, true) => sel.to(),
            (_, false) => return Some(Pos::new(sel.from().para, 0)),
        };
        let end = |k: usize| Pos::new(k, self.paras[k].len());
        let next = (p.para + 1 < self.paras.len()).then_some(p.para + 1);
        if !forward {
            return if p.offset > 0 { Some(Pos::new(p.para, 0)) } else { p.para.checked_sub(1).map(|k| Pos::new(k, 0)) };
        }
        if extend {
            return if p < end(p.para) { Some(end(p.para)) } else { next.map(end) };
        }
        if !sel.is_empty() {
            return Some(if p.offset == 0 { p } else { next.map_or(end(p.para), |k| Pos::new(k, 0)) });
        }
        // Nothing below: the end of this one.
        Some(next.map_or(end(p.para), |k| Pos::new(k, 0))).filter(|to| *to != p)
    }

    /// Page Up / Page Down: the start of the heading before or after `p`.
    pub fn by_heading(&self, p: Pos, forward: bool) -> Option<Pos> {
        let head = |k: &usize| self.paras[*k].kind.is_heading();
        let k = if forward { (p.para + 1..self.paras.len()).find(head) } else { (0..p.para + usize::from(p.offset > 0)).rev().find(head) };
        k.map(|k| Pos::new(k, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Para};

    fn doc() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Tag, "It's no-go,  now"),
            Para::text_para(Kind::Normal, "a\tb"),
            Para::text_para(Kind::Normal, ""),
            Para::text_para(Kind::Block, "Next"),
        ])
    }

    /// Every stop from the start on, then back.
    #[test]
    fn words_stop_at_their_starts_and_at_paragraph_edges() {
        let d = doc();
        let walk = |mut p: Pos, fwd: bool| {
            let mut out = Vec::new();
            while let Some(n) = d.by_word(Selection::caret(p), fwd, false) {
                p = n;
                out.push((p.para, p.offset));
            }
            out
        };
        assert_eq!(walk(Pos::new(0, 0), true), [(0, 5), (0, 7), (0, 8), (0, 10), (0, 13), (0, 16), (1, 0), (1, 1), (1, 2), (1, 3), (2, 0), (3, 0), (3, 4)]);
        assert_eq!(walk(Pos::new(1, 3), false), [(1, 2), (1, 1), (1, 0), (0, 16), (0, 13), (0, 10), (0, 8), (0, 7), (0, 5), (0, 0)]);
    }

    #[test]
    fn a_selection_collapses_to_the_edge_of_the_word_it_cuts() {
        let d = doc();
        let s = Selection { anchor: Pos::new(0, 1), head: Pos::new(0, 9) };
        assert_eq!(d.by_word(s, true, false), Some(Pos::new(0, 10)));
        assert_eq!(d.by_word(s, false, false), Some(Pos::new(0, 0)));
        assert_eq!(d.by_word(s, true, true), Some(Pos::new(0, 10)), "Shift moves the head");
    }

    #[test]
    fn paragraphs_and_headings() {
        let d = doc();
        let c = |p, o| Selection::caret(Pos::new(p, o));
        assert_eq!(d.by_paragraph(c(0, 4), false, false), Some(Pos::new(0, 0)));
        assert_eq!(d.by_paragraph(c(1, 0), false, false), Some(Pos::new(0, 0)));
        assert_eq!(d.by_paragraph(c(0, 4), true, false), Some(Pos::new(1, 0)));
        assert_eq!(d.by_paragraph(c(0, 4), true, true), Some(Pos::new(0, 16)));
        assert_eq!(d.by_paragraph(c(0, 16), true, true), Some(Pos::new(1, 3)));
        assert_eq!(d.by_paragraph(c(3, 0), true, false), Some(Pos::new(3, 4)));
        assert_eq!(d.by_paragraph(c(3, 4), true, false), None);
        assert_eq!(d.by_heading(Pos::new(1, 2), true), Some(Pos::new(3, 0)));
        assert_eq!(d.by_heading(Pos::new(1, 2), false), Some(Pos::new(0, 0)));
        assert_eq!(d.by_heading(Pos::new(0, 0), false), None);
    }
}
