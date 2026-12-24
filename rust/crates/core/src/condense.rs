//! The F3 family (`src/editor/condense.ts`): Condense (whitespace cleanup
//! with paragraph integrity on, else merge), Condense without integrity
//! (merge with spaces), Condense with pilcrows (merge, marking each old
//! break with a 6 pt ¶), Condense with warning, Uncondense and Toggle case.
//!
//! Scope, as in the TS: the selection's paragraphs, or the whole card /
//! analytic around the cursor. Only body paragraphs merge; tags, cites
//! and undertags stay their own paragraphs.

use crate::edit::Pos;
use crate::model::*;

pub const PILCROW: char = '\u{b6}';

fn foldable_space(c: char) -> bool {
    matches!(c as u32, 0x00a0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000)
}

fn unicode_break(c: char) -> bool {
    matches!(c as u32, 0x000b | 0x000c | 0x0085 | 0x2028 | 0x2029)
}

fn strippable(c: char) -> bool {
    matches!(c as u32, 0x00ad | 0x200b | 0x200c | 0x200d | 0xfeff)
}

/// `cleanTextblockContent`: drop invisibles, fold tabs / exotic spaces /
/// breaks to spaces, drop leading spaces, collapse runs. Pictures and
/// notes stay as they are.
pub fn clean_para(p: &mut Para) {
    let mut out: Vec<Run> = Vec::new();
    let mut seen_content = false;
    let mut prev_space = false;
    for r in std::mem::take(&mut p.runs) {
        if r.is_atom() {
            out.push(r);
            seen_content = true;
            prev_space = false;
            continue;
        }
        let mut t = String::new();
        for c in r.text.chars() {
            if strippable(c) {
                continue;
            }
            let c = if c == '\t' || foldable_space(c) || unicode_break(c) { ' ' } else { c };
            if c == ' ' {
                if !seen_content || prev_space {
                    continue;
                }
                prev_space = true;
            } else {
                seen_content = true;
                prev_space = false;
            }
            t.push(c);
        }
        if !t.is_empty() {
            out.push(Run::new(t, r.marks));
        }
    }
    p.runs = out;
    p.normalize();
}

fn collapsible(p: &Para) -> bool {
    p.kind == Kind::Normal && !p.has_cite()
}

/// How a selection's condense treats headings, cites and undertags
/// (`headingMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HeadingMode {
    Strict,
    #[default]
    Respect,
    Demolish,
}

/// Paragraph indices in scope: the selection's, else the card's.
pub fn scope(doc: &Doc, from: Pos, to: Pos) -> Vec<usize> {
    if from != to {
        return (from.para..=to.para).filter(|&i| doc.paras[i].kind != Kind::Raw).collect();
    }
    let mut h = from.para;
    while h > 0 && matches!(doc.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
        h -= 1;
    }
    if matches!(doc.paras[h].kind, Kind::Tag | Kind::Analytic) && doc.card_range(h).contains(&from.para) {
        return doc.card_range(h).filter(|&i| doc.paras[i].kind != Kind::Raw).collect();
    }
    vec![]
}

/// Join paragraphs into the first: spaces or pilcrows between.
pub(crate) fn merge(paras: &[Para], pilcrows: bool) -> Para {
    let mut first = paras[0].clone();
    clean_para(&mut first);
    for p in &paras[1..] {
        let mut q = p.clone();
        clean_para(&mut q);
        if pilcrows {
            first.runs.push(Run::new(PILCROW.to_string(), Marks { pilcrow: true, ..Default::default() }));
        } else {
            let marks = first.runs.last().map(|r| Marks { pilcrow: false, ..r.marks.for_typing() }).unwrap_or_default();
            first.runs.push(Run::new(" ", marks));
        }
        first.runs.extend(q.runs);
    }
    first.normalize();
    first
}

impl Doc {
    /// Condense with paragraph integrity on ("branch C"): clean each
    /// paragraph's whitespace; empty body paragraphs go away.
    pub fn condense_clean(&mut self, from: Pos, to: Pos) -> bool {
        let idx = scope(self, from, to);
        if idx.is_empty() {
            return false;
        }
        let before = self.paras.clone();
        for &i in idx.iter().rev() {
            clean_para(&mut self.paras[i]);
            if self.paras[i].is_empty() && self.paras[i].kind == Kind::Normal && self.paras.len() > 1 {
                self.paras.remove(i);
            }
        }
        self.ensure_nonempty();
        self.paras != before
    }

    /// Merge each run of consecutive body paragraphs in scope into one
    /// (`condenseMerge`, heading mode "respect"). Returns false if nothing
    /// changed.
    pub fn condense_merge(&mut self, from: Pos, to: Pos, pilcrows: bool) -> bool {
        let idx = scope(self, from, to);
        if idx.is_empty() {
            return false;
        }
        let before = self.paras.clone();
        // Walk runs from the end so indices stay valid.
        let mut k = idx.len();
        while k > 0 {
            let end = idx[k - 1];
            let mut start_k = k - 1;
            if collapsible(&self.paras[end]) {
                while start_k > 0 && idx[start_k - 1] + 1 == idx[start_k] && collapsible(&self.paras[idx[start_k - 1]]) {
                    start_k -= 1;
                }
                let start = idx[start_k];
                let merged = merge(&self.paras[start..=end], pilcrows);
                self.paras.splice(start..=end, [merged]);
            } else {
                clean_para(&mut self.paras[end]);
            }
            k = start_k;
        }
        self.paras != before
    }

    /// The merging condense with the heading mode (`condenseMerge`): a
    /// caret condenses its card whatever the mode; a selection follows
    /// `mode` (Strict refuses one that touches a heading, cite or undertag;
    /// Respect keeps those as they are; Demolish merges everything).
    pub fn condense_merge_mode(&mut self, from: Pos, to: Pos, pilcrows: bool, mode: HeadingMode) -> bool {
        if from == to {
            return self.condense_merge(from, to, pilcrows);
        }
        match mode {
            HeadingMode::Respect => self.condense_merge(from, to, pilcrows),
            HeadingMode::Strict => {
                let touches = (from.para..=to.para).any(|i| self.paras[i].kind != Kind::Raw && !collapsible(&self.paras[i]));
                !touches && self.condense_merge(from, to, pilcrows)
            }
            HeadingMode::Demolish => self.condense_demolish(from, to, pilcrows),
        }
    }

    /// Demolish (`condenseMergeSelectionDemolish`): every paragraph the
    /// selection touches becomes one, of the first one's kind; the rest of
    /// the cards it reached stay around it (whitespace cleaned) and regroup
    /// under whatever heading now precedes them. Cards it reached are
    /// rebuilt without their numbering, as the desktop's are. A table in
    /// the way stops it.
    fn condense_demolish(&mut self, from: Pos, to: Pos, pilcrows: bool) -> bool {
        let head = |doc: &Doc, i: usize| {
            let mut h = i;
            while h > 0 && matches!(doc.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
                h -= 1;
            }
            (matches!(doc.paras[h].kind, Kind::Tag | Kind::Analytic) && doc.card_range(h).contains(&i)).then_some(h)
        };
        let start = head(self, from.para).unwrap_or(from.para);
        let end = head(self, to.para).map_or(to.para, |h| self.card_range(h).end - 1);
        if self.paras[start..=end].iter().any(|p| p.kind == Kind::Raw) {
            return false;
        }
        let before = self.paras.clone();
        let mut seq: Vec<Para> = Vec::new();
        for p in &self.paras[start..from.para] {
            let mut q = p.clone();
            clean_para(&mut q);
            seq.push(q);
        }
        seq.push(merge(&self.paras[from.para..=to.para], pilcrows));
        for p in &self.paras[to.para + 1..=end] {
            let mut q = p.clone();
            clean_para(&mut q);
            seq.push(q);
        }
        // `reconstituteContainers`: body before any card heading in the
        // region is a plain paragraph (an undertag can't stand alone), and
        // rebuilt cards start with no numbering.
        // The region starts at a card's heading or a top-level paragraph, so
        // no card is open yet.
        let mut in_card = false;
        for q in &mut seq {
            match q.kind {
                Kind::Tag | Kind::Analytic => {
                    in_card = true;
                    q.num_role = NumRole::None;
                    q.num_restart = false;
                }
                Kind::Pocket | Kind::Hat | Kind::Block => in_card = false,
                Kind::Undertag if !in_card => q.kind = Kind::Normal,
                _ => {}
            }
            q.touch();
        }
        self.paras.splice(start..=end, seq);
        self.paras != before
    }

    /// Condense with warning: the selected body paragraphs of one card,
    /// merged with spaces, between the two marker lines.
    pub fn condense_with_warning(&mut self, from: Pos, to: Pos, pause: &str, resume: &str) -> Result<Pos, &'static str> {
        if from == to {
            return Err("Select the paragraphs to condense first");
        }
        if pause.is_empty() || resume.is_empty() {
            return Err("Set both custom markers first, in Settings \u{2192} Editing");
        }
        let idx: Vec<usize> = (from.para..=to.para).collect();
        let head = self.card_head(from.para);
        let one_card = head.is_some_and(|h| self.paras[h].kind == Kind::Tag) && head == self.card_head(to.para);
        if !one_card || !idx.iter().all(|&i| collapsible(&self.paras[i])) {
            return Err("Condense with warning works on body text inside one card");
        }
        let merged = merge(&self.paras[from.para..=to.para], false);
        let pause = Para::text_para(Kind::Normal, pause);
        let resume = Para::text_para(Kind::Normal, resume);
        self.paras.splice(from.para..=to.para, [pause, merged, resume]);
        Ok(Pos::new(from.para + 1, 0))
    }

    /// Split paragraphs back apart at each pilcrow, removing it.
    pub fn uncondense(&mut self, from: Pos, to: Pos) -> bool {
        let idx = scope(self, from, to);
        let mut changed = false;
        for &i in idx.iter().rev() {
            // Offsets of pilcrow markers, last first.
            let mut at = 0;
            let mut cuts = Vec::new();
            for r in &self.paras[i].runs {
                let n = r.text.chars().count();
                let is_marker = r.marks.pilcrow || r.marks.size == Some(12);
                if is_marker {
                    for (k, c) in r.text.chars().enumerate() {
                        if c == PILCROW {
                            cuts.push(at + k);
                        }
                    }
                }
                at += n;
            }
            for &c in cuts.iter().rev() {
                self.delete(Pos::new(i, c), Pos::new(i, c + 1));
                let p = &mut self.paras[i];
                let k = p.split_at(c);
                let tail = p.runs.split_off(k);
                p.normalize();
                let mut np = Para::new(p.kind, tail);
                np.zone = p.zone;
                self.paras.insert(i + 1, np);
                changed = true;
            }
        }
        changed
    }

    /// Toggle case: lowercase → UPPERCASE → Title Case → lowercase (mixed → lower).
    pub fn toggle_case(&mut self, from: Pos, to: Pos) -> bool {
        if from == to {
            return false;
        }
        let text = self.text_in(from, to);
        let (up, low) = (text.chars().any(|c| c.is_ascii_uppercase()), text.chars().any(|c| c.is_ascii_lowercase()));
        let mode = if !up && low {
            0
        } else if up && !low {
            1
        } else if is_title(&text) {
            2
        } else {
            3
        };
        let mut changed = false;
        for i in from.para..=to.para {
            let p = &mut self.paras[i];
            let a = if i == from.para { from.offset } else { 0 };
            let b = if i == to.para { to.offset } else { p.len() };
            let (s, e) = (p.split_at(a), p.split_at(b));
            // Title case needs word starts across run boundaries.
            let mut in_word = a > 0 && p.text().chars().nth(a - 1).is_some_and(|c| c.is_alphanumeric() || c == '\'');
            for r in &mut p.runs[s..e] {
                if r.is_atom() {
                    continue;
                }
                let new: String = match mode {
                    0 => r.text.to_uppercase(),
                    1 => r
                        .text
                        .chars()
                        .map(|c| {
                            let w = c.is_alphanumeric() || c == '\'';
                            let out = if w && !in_word { c.to_uppercase().collect::<String>() } else { c.to_lowercase().collect() };
                            in_word = w;
                            out
                        })
                        .collect(),
                    _ => r.text.to_lowercase(),
                };
                if new != r.text && new.chars().count() == r.text.chars().count() {
                    r.text = new;
                    changed = true;
                }
            }
            p.normalize();
        }
        changed
    }
}

fn is_title(t: &str) -> bool {
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    !words.is_empty() && words.iter().all(|w| {
        let mut cs = w.chars();
        cs.next().is_some_and(|c| c.is_uppercase()) && cs.all(|c| !c.is_uppercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
            Para::text_para(Kind::Normal, "  first\u{a0}\u{a0}para\u{200b}graph\twith   gaps"),
            Para::text_para(Kind::Normal, "   "),
            Para::text_para(Kind::Normal, "second"),
            Para::text_para(Kind::Normal, "third"),
        ])
    }

    #[test]
    fn clean_keeps_paragraphs() {
        let mut d = card();
        assert!(d.condense_clean(Pos::new(2, 0), Pos::new(2, 0)));
        assert_eq!(d.plain_text(), "Tag\nSmith 24\nfirst paragraph with gaps\nsecond\nthird");
    }

    #[test]
    fn merge_with_spaces_or_pilcrows_then_uncondense() {
        let mut d = card();
        assert!(d.condense_merge(Pos::new(4, 0), Pos::new(4, 0), false));
        assert_eq!(d.plain_text(), "Tag\nSmith 24\nfirst paragraph with gaps  second third");
        let mut d = card();
        d.condense_clean(Pos::new(2, 0), Pos::new(2, 0));
        d.condense_merge(Pos::new(4, 0), Pos::new(4, 0), true);
        assert_eq!(d.paras[2].text(), "first paragraph with gaps\u{b6}second\u{b6}third");
        assert!(d.paras[2].runs.iter().any(|r| r.marks.pilcrow));
        // Pilcrows survive .docx (as 6 pt ¶) and come back as markers.
        let (back, _) = crate::import_docx(&crate::export_docx(&d, &Default::default())).unwrap();
        assert!(back.paras[2].runs.iter().any(|r| r.marks.pilcrow && r.marks.size.is_none()));
        assert!(d.uncondense(Pos::new(2, 0), Pos::new(2, 0)));
        assert_eq!(d.plain_text(), "Tag\nSmith 24\nfirst paragraph with gaps\nsecond\nthird");
    }

    #[test]
    fn warning_and_case() {
        let mut d = card();
        d.condense_with_warning(Pos::new(4, 0), Pos::new(5, 5), "[PARAGRAPH INTEGRITY PAUSES]", "[PARAGRAPH INTEGRITY RESUMES]").unwrap();
        assert_eq!(&d.plain_text()[d.plain_text().find("[PARA").unwrap()..], "[PARAGRAPH INTEGRITY PAUSES]\nsecond third\n[PARAGRAPH INTEGRITY RESUMES]");
        assert!(d.condense_with_warning(Pos::new(0, 0), Pos::new(1, 3), "a", "b").is_err());
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "hello world it's here")]);
        let (a, b) = (Pos::new(0, 0), Pos::new(0, 21));
        d.toggle_case(a, b);
        assert_eq!(d.paras[0].text(), "HELLO WORLD IT'S HERE");
        d.toggle_case(a, b);
        assert_eq!(d.paras[0].text(), "Hello World It's Here");
        d.toggle_case(a, b);
        assert_eq!(d.paras[0].text(), "hello world it's here");
    }
}
