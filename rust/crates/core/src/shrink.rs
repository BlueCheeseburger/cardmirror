//! Shrink, Smart Shrink and Regrow (`shrinkText` / `smartShrinkText` /
//! `regrowText` in `src/editor/ribbon-commands.ts`).
//!
//! Scope: body paragraphs (never a cite line) of the card or analytic at
//! the cursor, or the body paragraphs a selection touches, clipped to it.
//! Underlined, direct-underlined and emphasized text is exempt; protected
//! text (omission notes, integrity markers, …) is forced to normal size
//! when protection is on.

use std::sync::OnceLock;

use regex::Regex;

use crate::edit::Pos;
use crate::model::*;

/// Bracketed notes Shrink leaves full size (`BUILTIN_PROTECTED_REGEXES`).
fn builtin() -> &'static [Regex] {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    R.get_or_init(|| {
        let inner = [r".*?Omitted.*?", r"PARAGRAPH INTEGRITY (?:PAUSES|RESUMES)", r".*?FOOTNOTE.*?", r".*?ALT TEXT.*?", r".*?TRANSLATION BY .*?"];
        let wraps = [(r"\[\[", r"\]\]"), ("<<", ">>"), (r"\{\{", r"\}\}"), (r"\[", r"\]"), ("<", ">"), (r"\{", r"\}")];
        inner.iter().flat_map(|i| wraps.iter().map(move |(a, b)| Regex::new(&format!("(?i){a}{i}{b}")).unwrap())).collect()
    })
}

/// Built-in protections plus the user's own (literal or regex) rules.
pub fn compile_protections(custom: &[(String, bool)]) -> Vec<Regex> {
    let mut out = builtin().to_vec();
    for (pat, is_regex) in custom {
        if pat.is_empty() {
            continue;
        }
        let src = if *is_regex { pat.clone() } else { regex::escape(pat) };
        if let Ok(r) = Regex::new(&format!("(?i){src}")) {
            out.push(r);
        }
    }
    out
}

fn exempt(m: &Marks) -> bool {
    matches!(m.evidence, Some(Evidence::Underline) | Some(Evidence::Emphasis)) || m.underline_direct
}

fn body_block(p: &Para) -> bool {
    p.kind == Kind::Normal && !p.has_cite()
}

/// (paragraph, from, to) char ranges Shrink acts on.
pub fn scope(doc: &Doc, from: Pos, to: Pos) -> Vec<(usize, usize, usize)> {
    if from == to {
        let i = from.para;
        let mut h = i;
        while h > 0 && matches!(doc.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
            h -= 1;
        }
        if matches!(doc.paras[h].kind, Kind::Tag | Kind::Analytic) && doc.card_range(h).contains(&i) {
            return doc.card_range(h).filter(|&k| body_block(&doc.paras[k])).map(|k| (k, 0, doc.paras[k].len())).collect();
        }
        return if body_block(&doc.paras[i]) { vec![(i, 0, doc.paras[i].len())] } else { vec![] };
    }
    (from.para..=to.para)
        .filter(|&k| body_block(&doc.paras[k]))
        .filter_map(|k| {
            let a = if k == from.para { from.offset } else { 0 };
            let b = if k == to.para { to.offset } else { doc.paras[k].len() };
            (a < b).then_some((k, a, b))
        })
        .collect()
}

/// Char ranges in paragraph text matched by any protection.
fn protected_in(text: &str, pats: &[Regex]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for r in pats {
        for m in r.find_iter(text) {
            let a = text[..m.start()].chars().count();
            out.push((a, a + m.as_str().chars().count()));
        }
    }
    out
}

fn subtract(a: usize, b: usize, cut: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut parts = vec![(a, b)];
    for &(c0, c1) in cut {
        parts = parts
            .into_iter()
            .flat_map(|(x, y)| {
                if c1 <= x || c0 >= y {
                    vec![(x, y)]
                } else {
                    let mut v = Vec::new();
                    if c0 > x {
                        v.push((x, c0));
                    }
                    if c1 < y {
                        v.push((c1, y));
                    }
                    v
                }
            })
            .collect();
    }
    parts
}

struct Plan {
    /// (para, from, to, effective pt) eligible spans.
    eligible: Vec<(usize, usize, usize, f32)>,
    /// (para, from, to) protected spans inside the scope.
    protected: Vec<(usize, usize, usize)>,
}

fn plan(doc: &Doc, ranges: &[(usize, usize, usize)], normal_pt: f32, pats: Option<&[Regex]>) -> Plan {
    let mut eligible = Vec::new();
    let mut protected = Vec::new();
    for &(k, a, b) in ranges {
        let p = &doc.paras[k];
        let prot: Vec<(usize, usize)> = pats
            .map(|ps| protected_in(&p.text(), ps).into_iter().filter_map(|(x, y)| (x.max(a) < y.min(b)).then(|| (x.max(a), y.min(b)))).collect())
            .unwrap_or_default();
        for &(x, y) in &prot {
            protected.push((k, x, y));
        }
        let mut at = 0;
        for r in &p.runs {
            let n = r.text.chars().count();
            let (s, e) = (at.max(a), (at + n).min(b));
            at += n;
            if s >= e || exempt(&r.marks) {
                continue;
            }
            let pt = r.marks.size.map(|hp| hp as f32 / 2.0).unwrap_or(normal_pt);
            for (x, y) in subtract(s, e, &prot) {
                eligible.push((k, x, y, pt));
            }
        }
    }
    Plan { eligible, protected }
}

fn set_size(doc: &mut Doc, k: usize, a: usize, b: usize, pt: f32) {
    let hp = (pt * 2.0).round() as u32;
    doc.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| m.size = Some(hp));
}

/// The next size in the cycle 8 → 7 → 6 → 5 → 4 → normal (`nextShrinkSize`).
pub fn next_size(sizes: &[f32], normal: f32) -> f32 {
    let mut uniq: Vec<f32> = sizes.to_vec();
    uniq.sort_by(|a, b| a.partial_cmp(b).unwrap());
    uniq.dedup();
    if uniq.len() != 1 {
        return 8.0;
    }
    match uniq[0] {
        c if c > 8.0 => 8.0,
        c if c == 8.0 => 7.0,
        c if c == 7.0 => 6.0,
        c if c == 6.0 => 5.0,
        c if c == 5.0 => 4.0,
        _ => normal,
    }
}

impl Doc {
    /// Shrink (cycle) or Regrow (`regrow`). Returns false when nothing applies.
    pub fn shrink(&mut self, from: Pos, to: Pos, normal_pt: f32, protect: Option<&[Regex]>, regrow: bool) -> bool {
        let ranges = scope(self, from, to);
        if ranges.is_empty() {
            return false;
        }
        let pl = plan(self, &ranges, normal_pt, protect);
        if pl.eligible.is_empty() && pl.protected.is_empty() {
            return false;
        }
        let sizes: Vec<f32> = pl.eligible.iter().map(|e| e.3).collect();
        let new = if regrow { normal_pt } else { next_size(&sizes, normal_pt) };
        for &(k, a, b, _) in &pl.eligible {
            set_size(self, k, a, b, new);
        }
        for &(k, a, b) in &pl.protected {
            set_size(self, k, a, b, normal_pt);
        }
        true
    }

    /// Smart Shrink: 5 pt for paragraphs with no underline or emphasis,
    /// 8 pt for the connective text of marked ones; idempotent.
    pub fn smart_shrink(&mut self, from: Pos, to: Pos, normal_pt: f32, protect: Option<&[Regex]>) -> bool {
        let ranges = scope(self, from, to);
        if ranges.is_empty() {
            return false;
        }
        let pl = plan(self, &ranges, normal_pt, protect);
        let mut changed = false;
        for &(k, a, b, cur) in &pl.eligible {
            let marked = self.paras[k].runs.iter().any(|r| exempt(&r.marks));
            let pt = if marked { 8.0 } else { 5.0 };
            if cur != pt {
                changed = true;
            }
            set_size(self, k, a, b, pt);
        }
        for &(k, a, b) in &pl.protected {
            set_size(self, k, a, b, normal_pt);
        }
        changed || !pl.protected.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Doc {
        let u = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
            Para::new(Kind::Normal, vec![Run::plain("filler "), Run::new("read", u), Run::plain(" more [Table Omitted] end")]),
            Para::text_para(Kind::Normal, "wholly unread paragraph"),
        ])
    }

    fn sizes(d: &Doc, k: usize) -> Vec<(String, Option<u32>)> {
        d.paras[k].runs.iter().map(|r| (r.text.clone(), r.marks.size)).collect()
    }

    #[test]
    fn shrink_cycles_and_protects() {
        let mut d = card();
        let p = compile_protections(&[]);
        assert!(d.shrink(Pos::new(2, 3), Pos::new(2, 3), 11.0, Some(&p), false));
        let s = sizes(&d, 2);
        assert_eq!(s[0], ("filler ".into(), Some(16)));
        assert_eq!(s[1].1, None, "underlined text is exempt");
        assert!(s.iter().any(|(t, sz)| t == "[Table Omitted]" && *sz == Some(22)), "{s:?}");
        assert_eq!(d.paras[1].runs[0].marks.size, None, "cite line untouched");
        for want in [14, 12, 10, 8, 22] {
            d.shrink(Pos::new(2, 3), Pos::new(2, 3), 11.0, Some(&p), false);
            assert_eq!(d.paras[3].runs[0].marks.size, Some(want));
        }
        d.shrink(Pos::new(2, 3), Pos::new(2, 3), 11.0, Some(&p), false);
        assert!(d.shrink(Pos::new(2, 3), Pos::new(2, 3), 11.0, Some(&p), true));
        assert_eq!(d.paras[3].runs[0].marks.size, Some(22));
        // The tag (no body paragraph at the caret's card head is still in scope).
        let mut e = Doc::new(vec![Para::text_para(Kind::Hat, "Hat only")]);
        assert!(!e.shrink(Pos::new(0, 1), Pos::new(0, 1), 11.0, Some(&p), false));
    }

    #[test]
    fn smart_shrink_is_per_paragraph_and_idempotent() {
        let mut d = card();
        let p = compile_protections(&[]);
        assert!(d.smart_shrink(Pos::new(3, 0), Pos::new(3, 0), 11.0, Some(&p)));
        assert_eq!(d.paras[2].runs[0].marks.size, Some(16));
        assert_eq!(d.paras[3].runs[0].marks.size, Some(10));
        let before = d.paras.clone();
        d.smart_shrink(Pos::new(3, 0), Pos::new(3, 0), 11.0, Some(&p));
        assert_eq!(d.paras, before);
        assert_eq!(next_size(&[11.0, 8.0], 11.0), 8.0);
    }
}
