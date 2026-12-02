//! Preset copies for sharing (`transform-for-export.ts`, `numbering-bake.ts`):
//! Send Doc (no comments, analytics or undertags), Read Doc (what read mode
//! shows), Marked Doc (marked cards only) and Starred Doc (what's starred in
//! the outline, with the headings above it). Card numbers are settled first,
//! on the whole document: frozen into the heading text or removed.

use crate::edit::is_marker_run;
use crate::model::*;

/// A top-level item of the flat document, in the TS tree's terms.
enum Item {
    /// A pocket, hat or block heading.
    Heading(usize),
    /// A card or analytic unit: its paragraph range.
    Unit(std::ops::Range<usize>),
    /// A loose paragraph (body, undertag or table) outside any card.
    Loose(usize),
}

fn items(doc: &Doc) -> Vec<Item> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < doc.paras.len() {
        match doc.paras[i].kind {
            Kind::Pocket | Kind::Hat | Kind::Block => {
                out.push(Item::Heading(i));
                i += 1;
            }
            Kind::Tag | Kind::Analytic => {
                let r = doc.card_range(i);
                i = r.end;
                out.push(Item::Unit(r));
            }
            _ => {
                out.push(Item::Loose(i));
                i += 1;
            }
        }
    }
    out
}

fn rebuild(doc: &Doc, paras: Vec<Para>) -> Doc {
    let mut d = Doc { paras, ..doc.clone() };
    d.ensure_nonempty();
    d.prune_zones();
    let live = d.thread_order();
    d.threads.retain(|t| live.contains(&t.id));
    d
}

/// What card numbers become in a copy (`NumberingExportMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    Keep,
    Freeze,
    Remove,
}

/// `applyNumberingExport`: `glyph` formats a number as the display does.
pub fn apply_numbering(doc: &Doc, mode: Numbers, glyph: &dyn Fn(&NumLabel) -> String) -> Doc {
    if mode == Numbers::Keep {
        return doc.clone();
    }
    let labels = doc.numbering();
    let mut d = doc.clone();
    for (i, l) in labels.into_iter().enumerate() {
        let Some(l) = l else { continue };
        if !matches!(d.paras[i].kind, Kind::Tag | Kind::Analytic) {
            continue;
        }
        let p = &mut d.paras[i];
        if mode == Numbers::Freeze {
            p.runs.insert(0, Run::plain(format!("{} ", glyph(&l))));
        }
        p.num_role = NumRole::None;
        p.num_restart = false;
        p.normalize();
    }
    d
}

/// Send Doc (or Custom Save): drop what's left out.
pub fn send_doc(doc: &Doc, comments: bool, analytics: bool, undertags: bool) -> Doc {
    let mut out = Vec::new();
    for it in items(doc) {
        match it {
            Item::Heading(i) | Item::Loose(i) => {
                if !undertags && doc.paras[i].kind == Kind::Undertag {
                    continue;
                }
                out.push(doc.paras[i].clone());
            }
            Item::Unit(r) => {
                if !analytics && doc.paras[r.start].kind == Kind::Analytic {
                    continue;
                }
                out.extend(r.map(|i| doc.paras[i].clone()).filter(|p| undertags || p.kind != Kind::Undertag));
            }
        }
    }
    let mut d = rebuild(doc, out);
    if !comments {
        d.threads.clear();
        for p in &mut d.paras {
            for r in &mut p.runs {
                r.marks.comments.clear();
            }
            p.normalize();
        }
    }
    d
}

/// `isBoldCiteParagraph`: a paragraph right after a tag or undertag whose
/// bold text (with a number, in a body paragraph) reads as the cite.
pub fn bold_cite(p: &Para, prev: Option<&Para>) -> bool {
    if !prev.is_some_and(|q| matches!(q.kind, Kind::Tag | Kind::Undertag)) || p.kind != Kind::Normal {
        return false;
    }
    let (mut any_bold, mut bold_digit, mut underline) = (false, false, false);
    for r in p.runs.iter().filter(|r| !r.is_atom()) {
        if matches!(r.marks.evidence, Some(Evidence::Underline) | Some(Evidence::Emphasis)) || r.marks.underline_direct {
            underline = true;
        }
        if r.marks.bold {
            any_bold = true;
            if r.text.chars().any(char::is_numeric) {
                bold_digit = true;
            }
        }
    }
    !underline && any_bold && (p.has_cite() || bold_digit)
}

/// `appendToMergeBuffer`: a space between kept chunks that don't have one.
fn push_kept(buf: &mut Vec<Run>, r: Run) {
    if let Some(last) = buf.last() {
        if !last.text.ends_with(char::is_whitespace) && !r.text.starts_with(char::is_whitespace) {
            buf.push(Run::plain(" "));
        }
    }
    buf.push(r);
}

/// `filterInlinesByMarks` for read mode: highlighted text (cite text too in
/// a cite, bold in a bold cite) and reading markers.
fn kept_runs(p: &Para, cite: bool, bold: bool) -> Vec<Run> {
    let mut out = Vec::new();
    for r in p.runs.iter().filter(|r| !r.is_atom()) {
        let m = &r.marks;
        if m.highlight.is_some() || (cite && m.evidence == Some(Evidence::Cite)) || (bold && m.bold) || is_marker_run(r) {
            push_kept(&mut out, r.clone());
        }
    }
    out
}

/// Read Doc (`applyReadModeTransform`): headings whole, each card's cites
/// filtered, its body text flowing as one paragraph; loose paragraphs,
/// undertags and tables drop.
pub fn read_doc(doc: &Doc, bold_cites: bool) -> Doc {
    let mut out = Vec::new();
    for it in items(doc) {
        match it {
            Item::Heading(i) => out.push(doc.paras[i].clone()),
            Item::Loose(_) => {}
            Item::Unit(r) => {
                let mut unit: Vec<Para> = Vec::new();
                let mut merge: Vec<Run> = Vec::new();
                let flush = |merge: &mut Vec<Run>, unit: &mut Vec<Para>| {
                    if !merge.is_empty() {
                        unit.push(Para::new(Kind::Normal, std::mem::take(merge)));
                    }
                };
                for i in r.clone() {
                    let p = &doc.paras[i];
                    let prev = (i > r.start).then(|| &doc.paras[i - 1]);
                    match p.kind {
                        Kind::Tag | Kind::Analytic => {
                            flush(&mut merge, &mut unit);
                            unit.push(p.clone());
                        }
                        Kind::Normal if p.has_cite() => {
                            flush(&mut merge, &mut unit);
                            let kept = kept_runs(p, true, bold_cites && bold_cite(p, prev));
                            if !kept.is_empty() {
                                let mut q = p.clone();
                                q.runs = kept;
                                q.normalize();
                                unit.push(q);
                            }
                        }
                        Kind::Normal => {
                            for k in kept_runs(p, false, bold_cites && bold_cite(p, prev)) {
                                push_kept(&mut merge, k);
                            }
                        }
                        // Undertags and tables drop without breaking the flow.
                        _ => {}
                    }
                }
                flush(&mut merge, &mut unit);
                if let Some(z) = doc.paras[r.start].zone {
                    for p in &mut unit {
                        p.zone = Some(z);
                    }
                }
                out.extend(unit);
            }
        }
    }
    rebuild(doc, out)
}

fn unit_marked(doc: &Doc, r: &std::ops::Range<usize>) -> bool {
    doc.paras[r.start].kind == Kind::Tag && r.clone().any(|i| doc.paras[i].runs.iter().any(is_marker_run))
}

/// Marked Doc (`extractMarkedCards`): the marked cards, flat.
pub fn marked_doc(doc: &Doc) -> Doc {
    let mut out = Vec::new();
    for it in items(doc) {
        if let Item::Unit(r) = it {
            if unit_marked(doc, &r) {
                out.extend(r.map(|i| doc.paras[i].clone()));
            }
        }
    }
    rebuild(doc, out)
}

pub fn count_marked(doc: &Doc) -> usize {
    items(doc).iter().filter(|it| matches!(it, Item::Unit(r) if unit_marked(doc, r))).count()
}

fn heading_level(k: Kind) -> Option<usize> {
    match k {
        Kind::Pocket => Some(1),
        Kind::Hat => Some(2),
        Kind::Block => Some(3),
        _ => None,
    }
}

/// Starred Doc (`extractStarred`): a starred card or analytic whole,
/// everything under a starred pocket / hat / block, and the pocket / hat /
/// block headings above each kept piece (written once).
pub fn starred_doc(doc: &Doc) -> Doc {
    let mut out: Vec<Para> = Vec::new();
    let mut keep_below = 0usize;
    let mut scope: [Option<usize>; 3] = [None; 3];
    let mut written = [false; 3];
    let keep = |out: &mut Vec<Para>, scope: &[Option<usize>; 3], written: &mut [bool; 3], paras: &mut dyn Iterator<Item = Para>, below: usize| {
        for l in 0..below.min(3) {
            if let (Some(h), false) = (scope[l], written[l]) {
                out.push(doc.paras[h].clone());
                written[l] = true;
            }
        }
        out.extend(paras);
    };
    for it in items(doc) {
        match it {
            Item::Heading(i) => {
                let level = heading_level(doc.paras[i].kind).unwrap();
                scope[level - 1] = Some(i);
                written[level - 1] = false;
                for l in level..3 {
                    scope[l] = None;
                    written[l] = false;
                }
                if keep_below > 0 && level > keep_below {
                    keep(&mut out, &scope, &mut written, &mut std::iter::once(doc.paras[i].clone()), level - 1);
                    written[level - 1] = true;
                    continue;
                }
                keep_below = 0;
                if doc.paras[i].starred {
                    keep_below = level;
                    keep(&mut out, &scope, &mut written, &mut std::iter::once(doc.paras[i].clone()), level - 1);
                    written[level - 1] = true;
                }
            }
            Item::Unit(r) => {
                if keep_below > 0 || doc.paras[r.start].starred {
                    keep(&mut out, &scope, &mut written, &mut r.map(|i| doc.paras[i].clone()), 3);
                }
            }
            Item::Loose(i) => {
                if keep_below > 0 {
                    keep(&mut out, &scope, &mut written, &mut std::iter::once(doc.paras[i].clone()), 3);
                }
            }
        }
    }
    rebuild(doc, out)
}

pub fn count_starred(doc: &Doc) -> usize {
    items(doc)
        .iter()
        .filter(|it| match it {
            Item::Heading(i) => doc.paras[*i].starred,
            Item::Unit(r) => doc.paras[r.start].starred,
            Item::Loose(_) => false,
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl(t: &str) -> Run {
        Run::new(t, Marks { highlight: Some("cyan".into()), ..Default::default() })
    }
    fn cite(t: &str) -> Run {
        Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() })
    }

    fn doc() -> Doc {
        let mut d = Doc::new(vec![
            Para::text_para(Kind::Pocket, "P"),
            Para::text_para(Kind::Hat, "H1"),
            Para::text_para(Kind::Block, "B1"),
            Para::text_para(Kind::Tag, "T1"),
            Para::text_para(Kind::Undertag, "u"),
            Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" quals")]),
            Para::new(Kind::Normal, vec![Run::plain("a "), hl("read"), Run::plain(" b")]),
            Para::new(Kind::Normal, vec![hl("more")]),
            Para::text_para(Kind::Analytic, "An"),
            Para::text_para(Kind::Block, "B2"),
            Para::text_para(Kind::Tag, "T2"),
            Para::text_para(Kind::Normal, "Marked 7:32"),
            Para::text_para(Kind::Hat, "H2"),
            Para::text_para(Kind::Block, "B3"),
        ]);
        d.paras[11].runs[0].marks.color = Some("FF0000".into());
        d.paras[3].num_role = NumRole::Number;
        d.paras[10].num_role = NumRole::Number;
        d
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.paras.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn send_drops_analytics_and_undertags() {
        let d = send_doc(&doc(), false, false, false);
        assert!(!texts(&d).contains(&"u".into()));
        assert!(!texts(&d).contains(&"An".into()));
        assert_eq!(d.paras.len(), 12);
    }

    #[test]
    fn read_keeps_what_is_read() {
        let d = read_doc(&doc(), true);
        assert_eq!(texts(&d), vec!["P", "H1", "B1", "T1", "Smith 24", "read more", "An", "B2", "T2", "Marked 7:32", "H2", "B3"]);
    }

    #[test]
    fn marked_and_numbers() {
        let d = apply_numbering(&doc(), Numbers::Freeze, &|l| format!("{}.", l.text()));
        let m = marked_doc(&d);
        assert_eq!(texts(&m), vec!["1. T2", "Marked 7:32"], "B2 restarts the count");
        assert_eq!(count_marked(&doc()), 1);
        let r = apply_numbering(&doc(), Numbers::Remove, &|_| String::new());
        assert!(r.paras.iter().all(|p| p.num_role == NumRole::None));
    }

    #[test]
    fn starred_keeps_headings_above() {
        let mut d = doc();
        d.paras[10].starred = true; // T2 under P / H1 / B2
        assert_eq!(texts(&starred_doc(&d)), vec!["P", "H1", "B2", "T2", "Marked 7:32"]);
        let mut d = doc();
        d.paras[1].starred = true; // H1 and everything under it, not H2
        assert_eq!(texts(&starred_doc(&d)).len(), 12);
        assert_eq!(count_starred(&d), 1);
    }
}
