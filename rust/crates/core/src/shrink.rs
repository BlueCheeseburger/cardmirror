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

/// Whether a regex protection rule compiles (an invalid one is skipped).
pub fn rule_is_valid(pattern: &str) -> bool {
    Regex::new(&format!("(?i){pattern}")).is_ok()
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

impl Doc {
    /// Shrink All (Doc menu, `shrinkAllText`): plain Shrink's first step over
    /// the selection, or every body paragraph in the document. Everything
    /// that can shrink goes to 8 pt, never a 5 / 8 split; done again it
    /// changes nothing (and says so).
    pub fn shrink_all(&mut self, from: Pos, to: Pos, normal_pt: f32, protect: Option<&[Regex]>) -> bool {
        let last = self.paras.len().saturating_sub(1);
        let (from, to) = if from != to { (from, to) } else { (Pos::new(0, 0), Pos::new(last, self.paras.get(last).map_or(0, |p| p.len()))) };
        let ranges = scope(self, from, to);
        let pl = plan(self, &ranges, normal_pt, protect);
        let before: Vec<_> = self.paras.iter().map(|p| p.runs.clone()).collect();
        for &(k, a, b, _) in &pl.eligible {
            set_size(self, k, a, b, 8.0);
        }
        for &(k, a, b) in &pl.protected {
            set_size(self, k, a, b, normal_pt);
        }
        self.paras.iter().zip(&before).any(|(p, b)| p.runs != *b)
    }

    /// Shrink to Size With Warnings (Card menu "Shrink to N pt",
    /// `shrinkToSizeWithWarning`): for the card at the cursor, or each card
    /// a selection reaches, merge the body paragraphs (that the selection
    /// touches) into one between the two warning lines (an empty one is
    /// left out), take off every highlight, underline and emphasis, and set
    /// all of its text to `target_pt`. A run already between the warnings
    /// is stripped and resized again, not wrapped twice. False when there
    /// is no card body to shrink.
    pub fn shrink_to_size(&mut self, from: Pos, to: Pos, before: &str, after: &str, target_pt: f32) -> bool {
        let (from, to) = (from.min(to), from.max(to));
        let empty = from == to;
        // The cards: Tag-headed only (`node(1).type.name === 'card'`).
        let head_of = |doc: &Doc, i: usize| {
            let mut h = i;
            while h > 0 && matches!(doc.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
                h -= 1;
            }
            (doc.paras[h].kind == Kind::Tag && doc.card_range(h).contains(&i)).then_some(h)
        };
        let mut heads: Vec<usize> = Vec::new();
        if empty {
            heads.extend(head_of(self, from.para));
        } else {
            for i in from.para..=to.para {
                if let Some(h) = head_of(self, i) {
                    if !heads.contains(&h) {
                        heads.push(h);
                    }
                }
            }
        }
        let body = |p: &Para| p.kind == Kind::Normal && !p.has_cite();
        // Runs of touched body paragraphs, as paragraph index ranges.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for &h in &heads {
            let mut start: Option<usize> = None;
            for i in self.card_range(h) {
                let touched = body(&self.paras[i]) && (empty || (from.para..=to.para).contains(&i));
                match (touched, start) {
                    (true, None) => start = Some(i),
                    (false, Some(a)) => {
                        runs.push((a, i - 1));
                        start = None;
                    }
                    _ => {}
                }
            }
            if let Some(a) = start {
                runs.push((a, self.card_range(h).end - 1));
            }
        }
        if runs.is_empty() {
            return false;
        }
        let before_paras = self.paras.clone();
        let hp = (target_pt * 2.0).round() as u32;
        for &(a, b) in runs.iter().rev() {
            let n = b - a + 1;
            let bracketed = n >= 2
                && (!before.is_empty() || !after.is_empty())
                && (before.is_empty() || self.paras[a].text() == before)
                && (after.is_empty() || self.paras[b].text() == after);
            let mut mid = None;
            if bracketed {
                let (x, y) = (a + usize::from(!before.is_empty()), b - usize::from(!after.is_empty()));
                if x <= y && y >= a {
                    mid = Some((x, y));
                }
            }
            let (x, y) = match mid {
                Some(m) => m,
                None => {
                    let merged = crate::condense::merge(&self.paras[a..=b], false);
                    let mut new = Vec::new();
                    if !before.is_empty() {
                        new.push(Para::text_para(Kind::Normal, before));
                    }
                    let at = a + new.len();
                    new.push(merged);
                    if !after.is_empty() {
                        new.push(Para::text_para(Kind::Normal, after));
                    }
                    self.paras.splice(a..=b, new);
                    (at, at)
                }
            };
            for p in &mut self.paras[x..=y] {
                for r in &mut p.runs {
                    r.marks.highlight = None;
                    r.marks.underline_direct = false;
                    if matches!(r.marks.evidence, Some(Evidence::Underline) | Some(Evidence::Emphasis)) {
                        r.marks.evidence = None;
                    }
                    if !r.text.is_empty() {
                        r.marks.size = Some(hp);
                    }
                }
                p.normalize();
                p.touch();
            }
        }
        self.paras != before_paras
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

    #[test]
    fn shrink_to_size_wraps_strips_and_resizes_once() {
        let mut d = card();
        let (b, a) = ("<<TEXT CONDENSED, NONE OMITTED>>", "<<PARAGRAPH BREAKS RESUME>>");
        assert!(d.shrink_to_size(Pos::new(2, 0), Pos::new(2, 0), b, a, 4.0));
        let t: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert_eq!(t, vec!["Tag", "Smith 24", b, "filler read more [Table Omitted] end wholly unread paragraph", a]);
        assert!(d.paras[3].runs.iter().all(|r| r.marks.size == Some(8) && r.marks.evidence.is_none() && r.marks.highlight.is_none()));
        assert_eq!(d.paras[2].runs[0].marks.size, None, "warning lines stay normal");
        // Again with a new size: resized in place, not wrapped twice.
        assert!(d.shrink_to_size(Pos::new(3, 2), Pos::new(3, 2), b, a, 6.0));
        assert_eq!(d.paras.len(), 5);
        assert!(d.paras[3].runs.iter().all(|r| r.marks.size == Some(12)));
        // No card at the cursor: nothing.
        let mut e = Doc::new(vec![Para::text_para(Kind::Normal, "loose")]);
        assert!(!e.shrink_to_size(Pos::new(0, 0), Pos::new(0, 0), b, a, 4.0));
        // Shrink All with a caret covers every card.
        let mut f = card();
        assert!(f.shrink_all(Pos::new(0, 0), Pos::new(0, 0), 11.0, None));
        // Plain Shrink: 8 pt everywhere, never Smart Shrink's 5; done again it changes nothing.
        assert_eq!(f.paras[3].runs[0].marks.size, Some(16));
        assert!(!f.shrink_all(Pos::new(0, 0), Pos::new(0, 0), 11.0, None));
    }
}
