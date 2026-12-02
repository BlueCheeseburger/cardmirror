//! The named-style commands as the desktop app runs them
//! (`ribbon-commands.ts`): F8 Cite and F10 Emphasis apply (pressing again
//! re-applies; Ctrl+F10 removes emphasis), F9 Underline toggles, the
//! acronym commands, and Emphasis + Background Color.
//!
//! Shared rules:
//! - A bare cursor acts on the word under it (`wordRangeAtCursor`): letters,
//!   digits and apostrophes (' and ’); anything else ends the word.
//! - A selection loses one trailing space picked up by double-click
//!   (`trimRangesForFormatting`), unless it is nothing but spaces.
//! - Cite and Emphasis are body-text styles: tags, analytics, undertags and
//!   pocket / hat / block headings are skipped (`NAMED_STYLE_SKIP_BLOCKS`).
//! - Applying a named style strips direct formatting except highlight
//!   (`APPLY_DIRECT_FORMATTING_STRIP_NAMES`); F9's toggle-off strips all of it,
//!   highlight included, when the setting says so (Verbatim's "F9 twice").

use crate::edit::Pos;
use crate::model::{Doc, Evidence, Kind, Marks};

/// `isWordChar`: letters, digits, and the two apostrophes.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}'
}

/// Tag, analytic, undertag and the headings: named body styles skip them,
/// and underline there is the direct kind.
pub fn structural(k: Kind) -> bool {
    matches!(k, Kind::Tag | Kind::Analytic | Kind::Undertag | Kind::Pocket | Kind::Hat | Kind::Block)
}

/// What adding a named style clears (highlight survives).
fn strip_on_apply(m: &mut Marks) {
    m.size = None;
    m.color = None;
    m.font = None;
    m.bold = false;
    m.italic = false;
    m.strike = false;
    m.shading = None;
}

/// All direct formatting (`DIRECT_FORMATTING_MARK_NAMES`).
fn strip_all(m: &mut Marks) {
    strip_on_apply(m);
    m.bold_off = false;
    m.highlight = None;
}

/// A custom acronym entry (Settings → Editing → Acronym marking): when the
/// whole-word selection is exactly `phrase` (any case), only these
/// characters are marked.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AcronymPattern {
    pub phrase: String,
    /// Character offsets into `phrase`, sorted, never whitespace.
    pub chars: Vec<usize>,
}

impl AcronymPattern {
    /// `sanitizeAcronymPattern`: offsets in range and not on whitespace,
    /// sorted and deduplicated.
    pub fn sanitized(&self) -> AcronymPattern {
        let cs: Vec<char> = self.phrase.chars().collect();
        let mut chars: Vec<usize> = self.chars.iter().copied().filter(|&c| c < cs.len() && !cs[c].is_whitespace()).collect();
        chars.sort_unstable();
        chars.dedup();
        AcronymPattern { phrase: self.phrase.clone(), chars }
    }
}

/// How an acronym command marks its letters.
#[derive(Clone, Debug, PartialEq)]
pub enum AcronymMark {
    Emphasis,
    Underline,
    /// The highlight pen; None strips highlight from the letters.
    Highlight(Option<String>),
}

impl Doc {
    /// The word under a bare cursor, or None on a space / empty paragraph.
    pub fn word_range(&self, at: Pos) -> Option<(Pos, Pos)> {
        let chars: Vec<char> = self.paras.get(at.para)?.text().chars().collect();
        let mut a = at.offset.min(chars.len());
        let mut b = a;
        while a > 0 && is_word_char(chars[a - 1]) {
            a -= 1;
        }
        while b < chars.len() && is_word_char(chars[b]) {
            b += 1;
        }
        (a < b).then(|| (Pos::new(at.para, a), Pos::new(at.para, b)))
    }

    /// One trailing space off a selection, unless that would leave only spaces.
    pub fn formatting_range(&self, a: Pos, b: Pos) -> (Pos, Pos) {
        if a >= b || b.offset == 0 {
            return (a, b);
        }
        let Some(last) = self.paras[b.para].text().chars().nth(b.offset - 1) else { return (a, b) };
        if !last.is_whitespace() || last == '\t' {
            return (a, b);
        }
        let cut = Pos::new(b.para, b.offset - 1);
        let rest_has_text = self.para_segments(a, cut).iter().any(|&(p, f, t)| self.paras[p].text().chars().skip(f).take(t - f).any(|c| !c.is_whitespace()));
        if rest_has_text {
            (a, cut)
        } else {
            (a, b)
        }
    }

    /// The range per paragraph: (paragraph, from, to), non-empty pieces only.
    pub fn para_segments(&self, a: Pos, b: Pos) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        if a >= b {
            return out;
        }
        for p in a.para..=b.para.min(self.paras.len().saturating_sub(1)) {
            let len = self.paras[p].len();
            let f = if p == a.para { a.offset.min(len) } else { 0 };
            let t = if p == b.para { b.offset.min(len) } else { len };
            if f < t && self.paras[p].kind != Kind::Raw {
                out.push((p, f, t));
            }
        }
        out
    }

    /// F8 / F10 (`applyBodyMark`): put `ev` on the range's body text, skip
    /// structural paragraphs, strip direct formatting (highlight stays).
    /// `then_shading`: Emphasis + Background paints this background
    /// afterwards (Some(None) = the "No background" pen: none). False when
    /// nothing was in reach.
    pub fn apply_body_mark(&mut self, a: Pos, b: Pos, ev: Evidence, then_shading: Option<Option<&str>>) -> bool {
        let segs: Vec<_> = self.para_segments(a, b).into_iter().filter(|&(p, _, _)| !structural(self.paras[p].kind)).collect();
        if segs.is_empty() {
            return false;
        }
        for (p, f, t) in segs {
            self.apply_marks(Pos::new(p, f), Pos::new(p, t), |m| {
                m.evidence = Some(ev);
                m.underline_direct = false;
                strip_on_apply(m);
                if let Some(sh) = then_shading {
                    m.shading = sh.map(str::to_string);
                }
            });
        }
        true
    }

    /// Ctrl+F10 (`removeEmphasis`): emphasized text drops back to underline
    /// (direct underline in a structural paragraph). False when nothing in
    /// the range is emphasized.
    pub fn remove_emphasis(&mut self, a: Pos, b: Pos) -> bool {
        if !self.any_marks(a, b, |m| m.evidence == Some(Evidence::Emphasis)) {
            return false;
        }
        for (p, f, t) in self.para_segments(a, b) {
            let st = structural(self.paras[p].kind);
            self.apply_marks(Pos::new(p, f), Pos::new(p, t), |m| {
                if m.evidence == Some(Evidence::Emphasis) {
                    if st {
                        m.evidence = None;
                        m.underline_direct = true;
                    } else {
                        m.evidence = Some(Evidence::Underline);
                    }
                }
            });
        }
        true
    }

    /// F9 (`applyUnderline`): off when every character already has
    /// underline (emphasis counts); then underline and emphasis go, and with
    /// `clear_on_off` all direct formatting too. Otherwise on: direct
    /// underline in structural paragraphs, the Underline style in body text,
    /// emphasized pieces left alone, direct formatting stripped (highlight
    /// stays). False when the range holds no text.
    pub fn apply_underline(&mut self, a: Pos, b: Pos, clear_on_off: bool) -> bool {
        let segs = self.para_segments(a, b);
        if segs.is_empty() {
            return false;
        }
        // The check ignores the range's leading and trailing whitespace.
        let (sa, sb) = self.trim_whitespace(a, b);
        let underlined = |m: &Marks| m.underline_direct || matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis));
        let every = self.all_marks(sa, sb, underlined);
        for (p, f, t) in segs {
            let st = structural(self.paras[p].kind);
            self.apply_marks(Pos::new(p, f), Pos::new(p, t), |m| {
                if every {
                    if matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis)) {
                        m.evidence = None;
                    }
                    m.underline_direct = false;
                    if clear_on_off {
                        strip_all(m);
                    }
                } else if m.evidence != Some(Evidence::Emphasis) {
                    if st {
                        m.underline_direct = true;
                        if m.evidence == Some(Evidence::Underline) {
                            m.evidence = None;
                        }
                    } else {
                        m.evidence = Some(Evidence::Underline);
                        m.underline_direct = false;
                    }
                    strip_on_apply(m);
                }
            });
        }
        true
    }

    /// `toggleScanRange`: the range without its outer whitespace.
    fn trim_whitespace(&self, a: Pos, b: Pos) -> (Pos, Pos) {
        let ch = |p: Pos| self.paras[p.para].text().chars().nth(p.offset);
        let (mut f, mut t) = (a, b);
        while f < t && f.para == a.para && ch(f).is_some_and(char::is_whitespace) {
            f = Pos::new(f.para, f.offset + 1);
        }
        while t > f && t.offset > 0 && ch(Pos::new(t.para, t.offset - 1)).is_some_and(char::is_whitespace) {
            t = Pos::new(t.para, t.offset - 1);
        }
        if f < t {
            (f, t)
        } else {
            (a, b)
        }
    }

    fn any_marks(&self, a: Pos, b: Pos, f: impl Fn(&Marks) -> bool) -> bool {
        self.para_segments(a, b).into_iter().any(|(p, from, to)| {
            let mut at = 0;
            self.paras[p].runs.iter().any(|r| {
                let n = r.text.chars().count();
                let hit = at < to && at + n > from && f(&r.marks);
                at += n;
                hit
            })
        })
    }

    /// `acronymTargetRanges`: the selection widened to whole words per
    /// paragraph; a single paragraph whose words match a custom entry marks
    /// that entry's letters, else every word's first letter.
    pub fn acronym_ranges(&self, a: Pos, b: Pos, skip_structural: bool, patterns: &[AcronymPattern]) -> Vec<(Pos, Pos)> {
        struct Block {
            para: usize,
            from: usize,
            text: String,
            firsts: Vec<usize>,
        }
        let mut blocks = Vec::new();
        for (p, f, t) in self.para_segments(a, b) {
            if skip_structural && structural(self.paras[p].kind) {
                continue;
            }
            let chars: Vec<char> = self.paras[p].text().chars().collect();
            let w = |i: usize| chars.get(i).is_some_and(|c| is_word_char(*c));
            let (Some(left), Some(right)) = ((f..t).find(|&i| w(i)), (f..t).rev().find(|&i| w(i))) else { continue };
            let mut from = left;
            let mut to = right + 1;
            while from > 0 && w(from - 1) {
                from -= 1;
            }
            while to < chars.len() && w(to) {
                to += 1;
            }
            let firsts = (from..to).filter(|&i| w(i) && (i == from || !w(i - 1))).collect();
            blocks.push(Block { para: p, from, text: chars[from..to].iter().collect(), firsts });
        }
        if let [only] = blocks.as_slice() {
            let lower = only.text.to_lowercase();
            if let Some(hit) = patterns.iter().map(AcronymPattern::sanitized).find(|pt| !pt.chars.is_empty() && pt.phrase.to_lowercase() == lower) {
                let len = only.text.chars().count();
                return hit.chars.into_iter().filter(|&c| c < len).map(|c| (Pos::new(only.para, only.from + c), Pos::new(only.para, only.from + c + 1))).collect();
            }
        }
        blocks.into_iter().flat_map(|bl| bl.firsts.into_iter().map(move |i| (Pos::new(bl.para, i), Pos::new(bl.para, i + 1)))).collect()
    }

    /// Alt+F10 / Underline Acronym / Alt+F11 on a selection. Emphasis and
    /// underline skip structural paragraphs and strip direct formatting;
    /// highlight goes anywhere and touches nothing else. False when no
    /// letter was in reach.
    pub fn mark_acronym(&mut self, a: Pos, b: Pos, how: &AcronymMark, patterns: &[AcronymPattern]) -> bool {
        let skip = !matches!(how, AcronymMark::Highlight(_));
        let ranges = self.acronym_ranges(a, b, skip, patterns);
        if ranges.is_empty() {
            return false;
        }
        for (f, t) in ranges {
            self.apply_marks(f, t, |m| match how {
                AcronymMark::Emphasis => {
                    m.evidence = Some(Evidence::Emphasis);
                    m.underline_direct = false;
                    strip_on_apply(m);
                }
                AcronymMark::Underline => {
                    m.evidence = Some(Evidence::Underline);
                    m.underline_direct = false;
                    strip_on_apply(m);
                }
                AcronymMark::Highlight(c) => m.highlight = c.clone(),
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Para, Run};

    fn body(text: &str) -> Doc {
        Doc::new(vec![Para::text_para(Kind::Tag, "Tag line"), Para::text_para(Kind::Normal, text)])
    }

    fn ev_at(d: &Doc, p: usize, off: usize) -> Option<Evidence> {
        d.paras[p].marks_at(off + 1).evidence
    }

    #[test]
    fn words_and_trailing_space() {
        let d = body("they're U.S.A. here ");
        assert_eq!(d.word_range(Pos::new(1, 2)), Some((Pos::new(1, 0), Pos::new(1, 7))), "an apostrophe is part of the word");
        assert_eq!(d.word_range(Pos::new(1, 9)), Some((Pos::new(1, 8), Pos::new(1, 9))), "U.S.A. is three words");
        assert_eq!(d.word_range(Pos::new(1, 7)), Some((Pos::new(1, 0), Pos::new(1, 7))));
        assert_eq!(d.formatting_range(Pos::new(1, 15), Pos::new(1, 20)), (Pos::new(1, 15), Pos::new(1, 19)));
        let sp = body("a   b");
        assert_eq!(sp.formatting_range(Pos::new(1, 1), Pos::new(1, 3)), (Pos::new(1, 1), Pos::new(1, 3)), "only spaces: kept");
    }

    #[test]
    fn cite_and_emphasis_apply_and_skip_tags() {
        let mut d = body("plain words here");
        d.paras[1].runs = vec![Run::new("plain words here", Marks { bold: true, highlight: Some("cyan".into()), shading: Some("D9D9D9".into()), ..Default::default() })];
        assert!(d.apply_body_mark(Pos::new(0, 0), Pos::new(1, 5), Evidence::Emphasis, None));
        assert_eq!(d.paras[0].runs[0].marks.evidence, None, "the tag is skipped");
        let m = d.paras[1].marks_at(1);
        assert_eq!(m.evidence, Some(Evidence::Emphasis));
        assert!(!m.bold && m.shading.is_none() && m.highlight.as_deref() == Some("cyan"), "direct formatting strips, highlight stays");
        // Again: still emphasized (apply, not toggle).
        d.apply_body_mark(Pos::new(1, 0), Pos::new(1, 5), Evidence::Emphasis, None);
        assert_eq!(ev_at(&d, 1, 0), Some(Evidence::Emphasis));
        // Only a tag in reach: nothing to do.
        assert!(!d.apply_body_mark(Pos::new(0, 0), Pos::new(0, 3), Evidence::Cite, None));
        // Ctrl+F10: back to underline.
        assert!(d.remove_emphasis(Pos::new(1, 0), Pos::new(1, 5)));
        assert_eq!(ev_at(&d, 1, 0), Some(Evidence::Underline));
        assert!(!d.remove_emphasis(Pos::new(1, 0), Pos::new(1, 5)), "nothing left to remove");
        // Emphasis + Background: the pen's background after the strip.
        d.apply_body_mark(Pos::new(1, 6), Pos::new(1, 11), Evidence::Emphasis, Some(Some("FFFF00")));
        assert_eq!(d.paras[1].marks_at(7).shading.as_deref(), Some("FFFF00"));
    }

    #[test]
    fn underline_toggles_with_the_desktop_rules() {
        let mut d = body("one two three");
        d.paras[1].runs = vec![Run::plain("one "), Run::new("two", Marks { evidence: Some(Evidence::Emphasis), ..Default::default() }), Run::new(" three", Marks { italic: true, highlight: Some("yellow".into()), ..Default::default() })];
        // On: emphasis left alone, italic stripped, highlight kept.
        d.apply_underline(Pos::new(1, 0), Pos::new(1, 13), true);
        assert_eq!(ev_at(&d, 1, 0), Some(Evidence::Underline));
        assert_eq!(ev_at(&d, 1, 4), Some(Evidence::Emphasis));
        let m = d.paras[1].marks_at(10);
        assert!(m.evidence == Some(Evidence::Underline) && !m.italic && m.highlight.as_deref() == Some("yellow"));
        // Off (everything underlined, emphasis counts): all of it goes, highlight too.
        d.apply_underline(Pos::new(1, 0), Pos::new(1, 13), true);
        assert!(d.paras[1].runs.iter().all(|r| r.marks.evidence.is_none() && r.marks.highlight.is_none()));
        // In a tag it's direct underline.
        d.apply_underline(Pos::new(0, 0), Pos::new(0, 3), true);
        assert!(d.paras[0].marks_at(1).underline_direct && d.paras[0].marks_at(1).evidence.is_none());
    }

    #[test]
    fn acronyms() {
        let mut d = body("United States Capitol Police");
        assert!(d.mark_acronym(Pos::new(1, 2), Pos::new(1, 24), &AcronymMark::Emphasis, &[]));
        let em: String = d.paras[1].runs.iter().filter(|r| r.marks.evidence == Some(Evidence::Emphasis)).map(|r| r.text.clone()).collect();
        assert_eq!(em, "USCP", "the selection widens to whole words; first letters");
        // A custom entry picks its own letters.
        let pats = [AcronymPattern { phrase: "weapons of mass destruction".into(), chars: vec![0, 11, 16] }];
        let mut w = body("Weapons of Mass Destruction");
        w.mark_acronym(Pos::new(1, 0), Pos::new(1, 27), &AcronymMark::Highlight(Some("cyan".into())), &pats);
        let hl: String = w.paras[1].runs.iter().filter(|r| r.marks.highlight.is_some()).map(|r| r.text.clone()).collect();
        assert_eq!(hl, "WMD");
        // Highlight goes into tags; emphasis doesn't.
        let mut t = body("x");
        assert!(!t.mark_acronym(Pos::new(0, 0), Pos::new(0, 8), &AcronymMark::Emphasis, &[]));
        assert!(t.mark_acronym(Pos::new(0, 0), Pos::new(0, 8), &AcronymMark::Highlight(Some("yellow".into())), &[]));
        assert_eq!(AcronymPattern { phrase: "a b".into(), chars: vec![2, 1, 2, 9] }.sanitized().chars, vec![2]);
    }
}
