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

    pub fn any_marks(&self, a: Pos, b: Pos, f: impl Fn(&Marks) -> bool) -> bool {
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

/// A highlight colour that erases rather than paints (`isBlankHighlightColor`).
pub fn blank_highlight(c: &str) -> bool {
    c.eq_ignore_ascii_case("white") || c.eq_ignore_ascii_case("none")
}

/// A "word" for the underlined-only filter: a double-click's word plus the
/// symbols that ride on numbers (% ‰ ° and currency signs).
fn is_paint_word_char(c: char) -> bool {
    is_word_char(c) || matches!(c, '%' | '‰' | '°' | '$' | '€' | '£' | '¥' | '¢' | '₹' | '₩' | '₽' | '₺' | '₪' | '₫' | '₦' | '₱' | '₴' | '₸' | '₿')
}

impl Doc {
    /// "Highlight underlined text only" (`restrictToUnderlinedText`): the
    /// pieces of the range that are underlined or emphasized. Per word, the
    /// emphasized part when the selected part of the word has any emphasis,
    /// else the underlined part. Punctuation and symbols are judged on their
    /// own: kept when underlined, whatever the words beside them did; an
    /// apostrophe is part of a word only between two letters. Spaces are never
    /// kept (the gap bridge fills them). Tags, cite lines, analytics and the
    /// headings are painted whole.
    pub fn underlined_pieces(&self, a: Pos, b: Pos) -> Vec<(Pos, Pos)> {
        let mut out: Vec<(Pos, Pos)> = Vec::new();
        let mut push = |p: usize, f: usize, t: usize| match out.last_mut() {
            Some(last) if last.1 == Pos::new(p, f) => last.1 = Pos::new(p, t),
            _ => out.push((Pos::new(p, f), Pos::new(p, t))),
        };
        for (p, lo, hi) in self.para_segments(a, b) {
            let para = &self.paras[p];
            let exempt = matches!(para.kind, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag | Kind::Analytic) || (para.kind == Kind::Normal && para.has_cite());
            if exempt {
                push(p, lo, hi);
                continue;
            }
            let mut ch = Vec::new();
            let mut und = Vec::new();
            let mut emp = Vec::new();
            for r in &para.runs {
                let u = r.marks.underline_direct || matches!(r.marks.evidence, Some(Evidence::Underline | Evidence::Emphasis));
                let e = r.marks.evidence == Some(Evidence::Emphasis);
                for c in r.text.chars() {
                    // Pictures and notes end a word, like a space.
                    ch.push(if r.is_atom() { ' ' } else { c });
                    und.push(u);
                    emp.push(e);
                }
            }
            let size = ch.len();
            let mut kept = vec![false; size];
            let tick = |c: char| c == '\'' || c == '\u{2019}';
            let letter = |k: usize| k < size && is_paint_word_char(ch[k]) && !tick(ch[k]);
            let wordish = |k: usize| letter(k) || (tick(ch[k]) && k > 0 && letter(k - 1) && letter(k + 1));
            let mut i = 0;
            while i < size {
                if !wordish(i) {
                    if und[i] && !ch[i].is_whitespace() {
                        kept[i] = true;
                    }
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < size && wordish(j) {
                    j += 1;
                }
                let in_range = j > lo && i < hi;
                let span = if in_range { i.max(lo)..j.min(hi) } else { i..j };
                let use_emp = emp[span].iter().any(|&x| x);
                for k in i..j {
                    if if use_emp { emp[k] } else { und[k] } {
                        kept[k] = true;
                    }
                }
                i = j;
            }
            for k in lo..hi {
                if kept[k] {
                    push(p, k, k + 1);
                }
            }
        }
        out
    }

    /// F11 / Ctrl+Shift+F11 on a selection (`applyHighlight` / `applyShading`):
    /// off when everything to paint already wears THIS colour (a different
    /// colour repaints), the "no colour" pen strips; with `underlined_only`
    /// only the underlined pieces are painted, and when none are, the key
    /// strips whatever is there. A blank highlight (white) erases across the
    /// whole selection, filter or not. False when there was nothing to do.
    pub fn apply_paint(&mut self, a: Pos, b: Pos, shading: bool, color: Option<&str>, underlined_only: bool) -> bool {
        let get = |m: &Marks| if shading { m.shading.clone() } else { m.highlight.clone() };
        let paint = if !underlined_only || (!shading && color.is_some_and(blank_highlight)) { vec![(a, b)] } else { self.underlined_pieces(a, b) };
        let remove_only = paint.is_empty();
        if remove_only && !self.any_marks(a, b, |m| get(m).is_some()) {
            return false;
        }
        let same = |m: &Marks| match (get(m), color) {
            (Some(x), Some(c)) => x.eq_ignore_ascii_case(c),
            (Some(_), None) => true,
            (None, _) => false,
        };
        let mut all_same = true;
        let mut any_text = remove_only;
        for &(f, t) in &paint {
            let (sf, st) = self.trim_whitespace(f, t);
            if !self.para_segments(sf, st).is_empty() {
                any_text = true;
            }
            if !self.all_marks(sf, st, same) {
                all_same = false;
            }
        }
        if !any_text {
            return false;
        }
        if remove_only || all_same || color.is_none() {
            self.apply_marks(a, b, |m| if shading { m.shading = None } else { m.highlight = None });
        } else {
            let c = color.map(|c| if shading { c.to_uppercase() } else { c.to_string() });
            for (f, t) in paint {
                self.apply_marks(f, t, |m| if shading { m.shading = c.clone() } else { m.highlight = c.clone() });
            }
        }
        true
    }
}

/// One top-level outline item for Move Container (`docChildLevel`):
/// [start, end) paragraphs and its level (a card or analytic 4, a pocket /
/// hat / block heading line 1–3, loose content deeper than any heading).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    start: usize,
    end: usize,
    level: u8,
}

const CONTENT_LEVEL: u8 = u8::MAX;

impl Doc {
    fn outline_items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        let n = self.paras.len();
        let mut i = 0;
        while i < n {
            match self.paras[i].kind {
                Kind::Pocket | Kind::Hat | Kind::Block => {
                    out.push(Item { start: i, end: i + 1, level: self.paras[i].kind.outline_level().unwrap_or(CONTENT_LEVEL) });
                    i += 1;
                }
                Kind::Tag | Kind::Analytic => {
                    let mut j = i + 1;
                    while j < n && !self.paras[j].kind.is_heading() {
                        j += 1;
                    }
                    out.push(Item { start: i, end: j, level: 4 });
                    i = j;
                }
                _ => {
                    out.push(Item { start: i, end: i + 1, level: CONTENT_LEVEL });
                    i += 1;
                }
            }
        }
        out
    }

    /// The cursor's container (`unitRangeAtPos`): its card or analytic unit,
    /// else the heading section it sits in. [start, end) and level.
    pub fn container_at(&self, para: usize) -> Option<(usize, usize, u8)> {
        let items = self.outline_items();
        let k = items.iter().position(|it| para >= it.start && para < it.end)?;
        if items[k].level == 4 {
            return Some((items[k].start, items[k].end, 4));
        }
        // The nearest heading line at or above, if the cursor is in its subtree.
        let r = (0..=k).rev().find(|&r| (1..=3).contains(&items[r].level))?;
        let lvl = items[r].level;
        let end = items[r + 1..].iter().find(|it| it.level <= lvl).map_or(self.paras.len(), |it| it.start);
        (para < end).then_some((items[r].start, end, lvl))
    }

    /// Move Container Up / Down (`moveContainer`): the container moves one
    /// spot among outline items, skipping deeper items (a sibling's
    /// contents) and landing beside the first at its level or shallower. A
    /// card beside a heading crosses into that section; a block hops a whole
    /// sibling block. Returns the container's new first paragraph, or None
    /// when there's nowhere to go (or it's a linked copy).
    pub fn move_container(&mut self, para: usize, up: bool) -> Option<usize> {
        let (start, end, level) = self.container_at(para)?;
        if self.paras[start..end].iter().any(|p| p.zone.is_some()) {
            return None;
        }
        let items = self.outline_items();
        let ri0 = items.iter().position(|it| it.start == start)?;
        let ri1 = items.iter().position(|it| it.end == end)? + 1;
        let insert = if up {
            let mut i = ri0 as isize - 1;
            while i >= 0 && items[i as usize].level > level {
                i -= 1;
            }
            if i < 0 {
                return None;
            }
            items[i as usize].start
        } else {
            if ri1 >= items.len() {
                return None;
            }
            let mut j = ri1 + 1;
            while j < items.len() && items[j].level > level {
                j += 1;
            }
            if j < items.len() {
                items[j].start
            } else {
                self.paras.len()
            }
        };
        let block: Vec<_> = self.paras.drain(start..end).collect();
        let at = if insert > start { insert - (end - start) } else { insert };
        for (k, p) in block.into_iter().enumerate() {
            self.paras.insert(at + k, p);
        }
        Some(at)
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

    #[test]
    fn highlight_paint_rules() {
        let mut d = body("alpha beta gamma");
        // On, then the same colour again: off.
        assert!(d.apply_paint(Pos::new(1, 0), Pos::new(1, 5), false, Some("cyan"), false));
        assert_eq!(d.paras[1].marks_at(2).highlight.as_deref(), Some("cyan"));
        // A different colour repaints instead of erasing.
        d.apply_paint(Pos::new(1, 0), Pos::new(1, 5), false, Some("yellow"), false);
        assert_eq!(d.paras[1].marks_at(2).highlight.as_deref(), Some("yellow"));
        d.apply_paint(Pos::new(1, 0), Pos::new(1, 5), false, Some("yellow"), false);
        assert!(d.paras[1].marks_at(2).highlight.is_none());
        // Underlined only: just the underlined word, and "well-known" whole.
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let mut u = body("x");
        u.paras[1].runs = vec![Run::plain("the "), Run::new("well-known", ul.clone()), Run::plain(" plain "), Run::new("fact", ul)];
        u.apply_paint(Pos::new(1, 0), Pos::new(1, 25), false, Some("cyan"), true);
        let hl: Vec<String> = u.paras[1].runs.iter().filter(|r| r.marks.highlight.is_some()).map(|r| r.text.clone()).collect();
        assert_eq!(hl, ["well-known", "fact"]);
        // Quotes and symbols that are underlined are painted with the word;
        // a tick beside a word is a quote mark, one inside it is the word's.
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let mut q = body("x");
        q.paras[1].runs = vec![Run::plain("x "), Run::new("\u{2018}don\u{2019}t\u{2019},", ul.clone()), Run::plain(" \u{2018}y\u{2019} "), Run::new("\u{2014}", ul)];
        q.apply_paint(Pos::new(1, 0), Pos::new(1, 16), false, Some("cyan"), true);
        let hl: Vec<String> = q.paras[1].runs.iter().filter(|r| r.marks.highlight.is_some()).map(|r| r.text.clone()).collect();
        assert_eq!(hl, ["\u{2018}don\u{2019}t\u{2019},", "\u{2014}"]);
        // Nothing underlined in reach: the key strips instead.
        let mut s = body("plain text");
        s.paras[1].runs[0].marks.highlight = Some("cyan".into());
        assert!(s.apply_paint(Pos::new(1, 0), Pos::new(1, 10), false, Some("cyan"), true));
        assert!(s.paras[1].runs[0].marks.highlight.is_none());
        // Tags are painted whole even with the filter.
        let mut t = body("x");
        t.apply_paint(Pos::new(0, 0), Pos::new(0, 8), false, Some("cyan"), true);
        assert!(t.paras[0].runs.iter().all(|r| r.marks.highlight.is_some()));
    }

    #[test]
    fn move_container_follows_the_outline() {
        let t = |k: Kind, s: &str| Para::text_para(k, s);
        let names = |d: &Doc| d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("|");
        let mut d = Doc::new(vec![
            t(Kind::Block, "B1"), t(Kind::Tag, "A"), t(Kind::Normal, "a"), t(Kind::Tag, "C"), t(Kind::Normal, "c"),
            t(Kind::Block, "B2"), t(Kind::Tag, "D"), t(Kind::Normal, "d"),
        ]);
        // Card C up: swaps with card A.
        assert_eq!(d.move_container(3, true), Some(1));
        assert_eq!(names(&d), "B1|C|c|A|a|B2|D|d");
        // Card D up: hops the B2 heading, into block 1 (one spot).
        assert_eq!(d.move_container(6, true), Some(5));
        assert_eq!(names(&d), "B1|C|c|A|a|D|d|B2");
        // Block B1 down: hops all of block B2's section.
        let mut e = Doc::new(vec![t(Kind::Block, "B1"), t(Kind::Tag, "A"), t(Kind::Normal, "a"), t(Kind::Block, "B2"), t(Kind::Tag, "D")]);
        // Card A down: hops the B2 heading, first card of block 2.
        assert_eq!(e.move_container(2, false), Some(2));
        assert_eq!(names(&e), "B1|B2|A|a|D");
        let mut f = Doc::new(vec![t(Kind::Block, "B1"), t(Kind::Tag, "A"), t(Kind::Block, "B2"), t(Kind::Tag, "D")]);
        assert_eq!(f.move_container(0, false), Some(2));
        assert_eq!(names(&f), "B2|D|B1|A");
        // Nothing above: no-op.
        assert_eq!(f.move_container(0, true), None);
        let _ = e;
    }
}
