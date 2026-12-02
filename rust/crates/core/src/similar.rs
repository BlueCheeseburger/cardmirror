//! Select Similar Formatting and "select every instance of this style"
//! (`src/editor/similar-selection-plugin.ts`): the ranges a shadow
//! selection lights up. Format commands then act on all of them at once.

use crate::model::{Doc, Evidence, Kind, Marks, Run};
use crate::Pos;

/// The ProseMirror type of paragraph `i` (`doc_json`'s grouping): a Normal
/// paragraph is a cite paragraph, a card body inside a card or analytic
/// unit, or a loose paragraph.
pub fn block_type(doc: &Doc, i: usize) -> &'static str {
    let p = &doc.paras[i];
    match p.kind {
        Kind::Pocket => "pocket",
        Kind::Hat => "hat",
        Kind::Block => "block",
        Kind::Tag => "tag",
        Kind::Analytic => "analytic",
        Kind::Undertag => "undertag",
        Kind::Raw => "table",
        Kind::Normal if p.has_cite() => "cite_paragraph",
        Kind::Normal => {
            let mut j = i;
            while j > 0 {
                j -= 1;
                match doc.paras[j].kind {
                    Kind::Tag | Kind::Analytic => return "card_body",
                    Kind::Normal | Kind::Undertag | Kind::Raw => {}
                    _ => break,
                }
            }
            "paragraph"
        }
    }
}

fn is_text(r: &Run) -> bool {
    r.image.is_none() && r.note.is_none() && !r.text.is_empty()
}

fn without_size(m: &Marks) -> Marks {
    Marks { size: None, ..m.clone() }
}

/// `fingerprintAt`: the paragraph type, the marks (less size) and the
/// effective size of the run before the cursor, else the run after it.
fn fingerprint(doc: &Doc, at: Pos, pt: &dyn Fn(Kind, &Marks) -> f32) -> Option<(&'static str, Marks, f32)> {
    let p = doc.paras.get(at.para)?;
    if p.kind == Kind::Raw {
        return None;
    }
    let mut start = 0;
    let (mut before, mut after) = (None, None);
    for r in &p.runs {
        let end = start + r.text.chars().count();
        if start < at.offset && at.offset <= end {
            before = Some(r);
        }
        if start <= at.offset && at.offset < end && after.is_none() {
            after = Some(r);
        }
        start = end;
    }
    let run = before.filter(|r| is_text(r)).or(after.filter(|r| is_text(r)))?;
    Some((block_type(doc, at.para), without_size(&run.marks), pt(p.kind, &run.marks)))
}

fn clamp_scope(scope: Option<(Pos, Pos)>, doc: &Doc) -> (Pos, Pos) {
    scope.unwrap_or((Pos::new(0, 0), Pos::new(doc.paras.len().saturating_sub(1), doc.paras.last().map_or(0, |p| p.len()))))
}

/// Each run of `doc` (within `scope`), clamped to it: (para, from, to, run).
fn runs_in(doc: &Doc, scope: (Pos, Pos)) -> Vec<(usize, usize, usize, &Run)> {
    let mut out = Vec::new();
    for i in scope.0.para..=scope.1.para.min(doc.paras.len().saturating_sub(1)) {
        let mut at = 0;
        for r in &doc.paras[i].runs {
            let n = r.text.chars().count();
            let (mut a, mut b) = (at, at + n);
            if i == scope.0.para {
                a = a.max(scope.0.offset);
            }
            if i == scope.1.para {
                b = b.min(scope.1.offset);
            }
            if a < b {
                out.push((i, a, b, r));
            }
            at += n;
        }
    }
    out
}

/// `computeSimilarMatches`: every run (within `scope`) in the same kind of
/// paragraph with the same marks and the same effective size as the run at
/// `at`. Whitespace-only runs match on marks alone. `pt` = the size a run
/// shows at (the display's resolver).
pub fn similar_matches(doc: &Doc, at: Pos, scope: Option<(Pos, Pos)>, pt: &dyn Fn(Kind, &Marks) -> f32) -> Vec<(Pos, Pos)> {
    let Some((ty, marks, size)) = fingerprint(doc, at, pt) else { return Vec::new() };
    runs_in(doc, clamp_scope(scope, doc))
        .into_iter()
        .filter(|(i, _, _, r)| {
            is_text(r) && block_type(doc, *i) == ty && without_size(&r.marks) == marks && (r.text.trim().is_empty() || pt(doc.paras[*i].kind, &r.marks) == size)
        })
        .map(|(i, a, b, _)| (Pos::new(i, a), Pos::new(i, b)))
        .collect()
}

/// A named style, for "select every instance" (`StyleSelector`): a
/// heading or undertag kind (its paragraphs' text), or a character style
/// (the runs carrying it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleSel {
    Block(Kind),
    Mark(Evidence),
}

/// `computeStyleMatches`: every instance of `sel` within `scope`;
/// character-style runs that touch are merged into one range.
pub fn style_matches(doc: &Doc, sel: StyleSel, scope: Option<(Pos, Pos)>) -> Vec<(Pos, Pos)> {
    let scope = clamp_scope(scope, doc);
    let mut out: Vec<(Pos, Pos)> = Vec::new();
    match sel {
        StyleSel::Block(k) => {
            for i in scope.0.para..=scope.1.para.min(doc.paras.len().saturating_sub(1)) {
                let p = &doc.paras[i];
                if p.kind != k {
                    continue;
                }
                let a = if i == scope.0.para { scope.0.offset } else { 0 };
                let b = if i == scope.1.para { scope.1.offset.min(p.len()) } else { p.len() };
                if a < b {
                    out.push((Pos::new(i, a), Pos::new(i, b)));
                }
            }
        }
        StyleSel::Mark(ev) => {
            for (i, a, b, r) in runs_in(doc, scope) {
                if r.marks.evidence != Some(ev) || r.text.is_empty() {
                    continue;
                }
                match out.last_mut() {
                    Some(last) if last.1 == Pos::new(i, a) => last.1 = Pos::new(i, b),
                    _ => out.push((Pos::new(i, a), Pos::new(i, b))),
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Para;

    fn pt(_: Kind, m: &Marks) -> f32 {
        m.size.map_or(11.0, |h| h as f32 / 2.0)
    }

    fn doc() -> Doc {
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let hl = Marks { highlight: Some("cyan".into()), ..ul.clone() };
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag one"),
            Para::new(Kind::Normal, vec![Run::new("plain ", Marks::default()), Run::new("read", hl.clone()), Run::new(" more", ul.clone())]),
            Para::text_para(Kind::Tag, "Tag two"),
            Para::new(Kind::Normal, vec![Run::new("x ", Marks::default()), Run::new("again", hl.clone()), Run::new("small", Marks { size: Some(16), ..hl })]),
            Para::text_para(Kind::Normal, "loose"),
        ])
    }

    #[test]
    fn matches_the_same_marks_size_and_paragraph_type() {
        let d = doc();
        // The run before the cursor: inside "read".
        let m = similar_matches(&d, Pos::new(1, 8), None, &pt);
        assert_eq!(m, vec![(Pos::new(1, 6), Pos::new(1, 10)), (Pos::new(3, 2), Pos::new(3, 7))]);
        // Plain card body text matches plain card body (the last paragraph
        // is in the second card), not plain text in a tag.
        let m = similar_matches(&d, Pos::new(1, 1), None, &pt);
        assert_eq!(m, vec![(Pos::new(1, 0), Pos::new(1, 6)), (Pos::new(3, 0), Pos::new(3, 2)), (Pos::new(4, 0), Pos::new(4, 5))]);
        assert_eq!(block_type(&d, 4), "card_body");
        // Within a scope only.
        let m = similar_matches(&d, Pos::new(1, 8), Some((Pos::new(1, 0), Pos::new(2, 0))), &pt);
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn style_instances() {
        let d = doc();
        let tags = style_matches(&d, StyleSel::Block(Kind::Tag), None);
        assert_eq!(tags, vec![(Pos::new(0, 0), Pos::new(0, 7)), (Pos::new(2, 0), Pos::new(2, 7))]);
        // Touching underline runs merge.
        let ul = style_matches(&d, StyleSel::Mark(Evidence::Underline), None);
        assert_eq!(ul, vec![(Pos::new(1, 6), Pos::new(1, 15)), (Pos::new(3, 2), Pos::new(3, 12))]);
    }
}
