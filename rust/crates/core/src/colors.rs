//! Color tools: Lock Highlighting (`lockHighlighting` in
//! `create-reference.ts`), Standardize Highlighting / Background (with an
//! exception color), Highlight ↔ Background (`uniHighlight`, `uniShade`,
//! `highlightToShading`, `shadingToHighlight` in `ribbon-commands.ts`),
//! the background / font color pens, and Unhighlight / Rehighlight Card
//! (`card-highlight-toggle.ts`).

use crate::cites::card_head;
use crate::edit::Pos;
use crate::model::*;

/// Word's 15 highlight colors: (name, RGB, label), in picker order.
pub const HIGHLIGHT_COLORS: &[(&str, &str, &str)] = &[
    ("yellow", "FFFF00", "Yellow"),
    ("green", "00FF00", "Bright Green"),
    ("cyan", "00FFFF", "Turquoise"),
    ("magenta", "FF00FF", "Pink"),
    ("blue", "0000FF", "Blue"),
    ("red", "FF0000", "Red"),
    ("darkYellow", "808000", "Dark Yellow"),
    ("darkGreen", "008000", "Dark Green"),
    ("darkCyan", "008080", "Teal"),
    ("darkMagenta", "800080", "Violet"),
    ("darkBlue", "000080", "Dark Blue"),
    ("darkRed", "800000", "Dark Red"),
    ("lightGray", "C0C0C0", "Gray 25%"),
    ("darkGray", "808080", "Gray 50%"),
    ("black", "000000", "Black"),
];

/// The background picker: the highlight colors with Salmon in place of
/// Dark Red (`WORD_SHADING_COLORS`).
pub fn shading_colors() -> Vec<(&'static str, &'static str)> {
    HIGHLIGHT_COLORS.iter().map(|&(n, rgb, l)| if n == "darkRed" { ("FA8072", "Salmon") } else { (rgb, l) }).collect()
}

pub fn highlight_label(name: &str) -> String {
    HIGHLIGHT_COLORS.iter().find(|c| c.0 == name).map(|c| c.2.to_string()).unwrap_or_else(|| name.to_string())
}

/// `shadingColorLabel`.
pub fn shading_label(hex: &str) -> String {
    let up = hex.to_uppercase();
    match up.as_str() {
        "D2D2D2" => return "Protected Grey".into(),
        "FA8072" => return "Salmon".into(),
        _ => {}
    }
    HIGHLIGHT_COLORS.iter().find(|c| c.1 == up).map(|c| c.2.to_string()).unwrap_or(format!("#{up}"))
}

/// The light gray Lock Highlighting and Create Reference use.
pub const LOCKED_GRAY: &str = "C0C0C0";

/// `nearestHighlightName`: exact RGB match, else nearest by RGB distance.
pub fn nearest_highlight_name(hex: &str) -> &'static str {
    let up = hex.to_uppercase();
    if let Some(c) = HIGHLIGHT_COLORS.iter().find(|c| c.1 == up) {
        return c.0;
    }
    let rgb = |h: &str| -> (i32, i32, i32) {
        let p = |i: usize| h.get(i..i + 2).and_then(|s| i32::from_str_radix(s, 16).ok()).unwrap_or(0);
        (p(0), p(2), p(4))
    };
    let (r, g, b) = rgb(&up);
    // The TS walks its own table order (yellow, green, cyan, …) and keeps
    // the first strict minimum.
    const ORDER: &[&str] = &[
        "yellow", "green", "cyan", "magenta", "blue", "red", "darkBlue", "darkCyan", "darkGreen", "darkMagenta", "darkRed", "darkYellow", "darkGray", "lightGray", "black",
    ];
    let mut best = ("yellow", i32::MAX);
    for name in ORDER {
        let hexv = HIGHLIGHT_COLORS.iter().find(|c| c.0 == *name).unwrap().1;
        let (tr, tg, tb) = rgb(hexv);
        let d = (r - tr).pow(2) + (g - tg).pow(2) + (b - tb).pow(2);
        if d < best.1 {
            best = (name, d);
        }
    }
    best.0
}

/// The selection with trailing whitespace trimmed off its end ("Layer 3",
/// `trimRangesForFormatting`).
pub fn trim_trailing(doc: &Doc, from: Pos, to: Pos) -> (Pos, Pos) {
    let (from, mut to) = (doc.clamp(from.min(to)), doc.clamp(from.max(to)));
    let chars: Vec<char> = doc.paras[to.para].text().chars().collect();
    let floor = if to.para == from.para { from.offset } else { 0 };
    while to.offset > floor && chars.get(to.offset - 1).is_some_and(|c| c.is_whitespace()) {
        to.offset -= 1;
    }
    (from, to)
}

/// The card (Tag / Analytic plus body) holding `at`, as a position range.
pub fn card_span(doc: &Doc, at: Pos) -> Option<(Pos, Pos)> {
    let h = card_head(doc, at.para)?;
    let r = doc.card_range(h);
    let last = r.end - 1;
    Some((Pos::new(h, 0), Pos::new(last, doc.paras[last].len())))
}

/// `cardRangesForSelection`: the card heads the cursor and the selection
/// touch.
pub fn cards_for_selection(doc: &Doc, from: Pos, to: Pos) -> Vec<usize> {
    let (a, b) = (from.para.min(to.para), from.para.max(to.para));
    let mut heads = doc.cards_in(a, b);
    // A selection may start in a heading above the first card and run into
    // cards: cards_in already covers every touched card.
    heads.sort_unstable();
    heads.dedup();
    heads
}

/// Visit each text run piece in `[from, to)`: (para, run start, run end).
fn pieces(doc: &Doc, from: Pos, to: Pos) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for i in from.para..=to.para.min(doc.paras.len() - 1) {
        let p = &doc.paras[i];
        if p.kind == Kind::Raw {
            continue;
        }
        let (s, e) = (if i == from.para { from.offset } else { 0 }, if i == to.para { to.offset } else { p.len() });
        let mut at = 0;
        for r in &p.runs {
            let n = r.text.chars().count();
            let (a, b) = (at.max(s), (at + n).min(e));
            if a < b {
                out.push((i, a, b));
            }
            at += n;
        }
    }
    out
}

fn marks_at_piece(doc: &Doc, k: usize, a: usize) -> Marks {
    let mut at = 0;
    for r in &doc.paras[k].runs {
        let n = r.text.chars().count();
        if a < at + n {
            return r.marks.clone();
        }
        at += n;
    }
    Marks::default()
}

impl Doc {
    /// Lock Highlighting: highlight → the light gray background in the
    /// selection, or the card at the cursor; an existing background is kept.
    /// False when there's no card (and no selection) or nothing highlighted.
    pub fn lock_highlighting(&mut self, from: Pos, to: Pos) -> bool {
        let (from, to) = if from == to {
            match card_span(self, from) {
                Some(r) => r,
                None => return false,
            }
        } else {
            (self.clamp(from.min(to)), self.clamp(from.max(to)))
        };
        let mut changed = false;
        for (k, a, b) in pieces(self, from, to) {
            let m = marks_at_piece(self, k, a);
            if m.highlight.is_none() {
                continue;
            }
            changed = true;
            let keep_shading = m.shading.is_some();
            self.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| {
                m.highlight = None;
                if !keep_shading {
                    m.shading = Some(LOCKED_GRAY.into());
                }
            });
        }
        changed
    }

    /// Standardize Highlighting (`uniHighlight`): every highlighted run in
    /// scope takes `color` (None strips it); runs in `except` are left
    /// alone. Scope: the trimmed selection, or the whole document when
    /// the selection is empty.
    pub fn standardize_highlight(&mut self, from: Pos, to: Pos, color: Option<&str>, except: Option<&str>) -> bool {
        self.uni(from, to, false, color, except)
    }

    /// Standardize Background Color (`uniShade`), hex compared
    /// case-insensitively.
    pub fn standardize_shading(&mut self, from: Pos, to: Pos, color: Option<&str>, except: Option<&str>) -> bool {
        self.uni(from, to, true, color, except)
    }

    fn uni(&mut self, from: Pos, to: Pos, shading: bool, color: Option<&str>, except: Option<&str>) -> bool {
        let (from, to) = if from == to { (self.start(), self.end()) } else { trim_trailing(self, from, to) };
        let norm = |s: &str| if shading { s.to_uppercase() } else { s.to_string() };
        let color = color.map(norm);
        let except = except.map(norm);
        let mut changed = false;
        for (k, a, b) in pieces(self, from, to) {
            let m = marks_at_piece(self, k, a);
            let cur = if shading { &m.shading } else { &m.highlight };
            let Some(cur) = cur else { continue };
            if except.as_deref() == Some(norm(cur).as_str()) {
                continue;
            }
            if color.as_deref() == Some(cur.as_str()) {
                continue;
            }
            changed = true;
            let c = color.clone();
            self.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| {
                if shading {
                    m.shading = c.clone();
                } else {
                    m.highlight = c.clone();
                }
            });
        }
        changed
    }

    /// Highlight to Background (`highlightToShading`) over the trimmed
    /// range: each highlight becomes a background of the same RGB.
    pub fn highlight_to_shading(&mut self, from: Pos, to: Pos) -> bool {
        let (from, to) = trim_trailing(self, from, to);
        let mut changed = false;
        for (k, a, b) in pieces(self, from, to) {
            let Some(name) = marks_at_piece(self, k, a).highlight else { continue };
            let hex = crate::docx_import::highlight_hex(&name).filter(|_| name != "white").unwrap_or("FFFF00").to_string();
            changed = true;
            self.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| {
                m.highlight = None;
                m.shading = Some(hex.clone());
            });
        }
        changed
    }

    /// Background to Highlight (`shadingToHighlight`): the nearest of
    /// Word's highlight colors.
    pub fn shading_to_highlight(&mut self, from: Pos, to: Pos) -> bool {
        let (from, to) = trim_trailing(self, from, to);
        let mut changed = false;
        for (k, a, b) in pieces(self, from, to) {
            let Some(hex) = marks_at_piece(self, k, a).shading else { continue };
            let name = nearest_highlight_name(&hex).to_string();
            changed = true;
            self.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| {
                m.shading = None;
                m.highlight = Some(name.clone());
            });
        }
        changed
    }

    /// The background pen (`applyShading`): repaint with `color`, or strip
    /// when the range already wears exactly that color or the pen is None.
    pub fn toggle_shading(&mut self, from: Pos, to: Pos, color: Option<&str>) -> bool {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if from == to {
            return false;
        }
        let color = color.map(|c| c.to_uppercase());
        let all = color.as_ref().is_some_and(|c| self.all_marks(from, to, |m| m.shading.as_deref().map(|s| s.to_uppercase()).as_ref() == Some(c)));
        if color.is_none() || all {
            if !pieces(self, from, to).iter().any(|&(k, a, _)| marks_at_piece(self, k, a).shading.is_some()) {
                return false;
            }
            self.apply_marks(from, to, |m| m.shading = None);
        } else {
            self.apply_marks(from, to, |m| m.shading = color.clone());
        }
        true
    }

    /// Font color (`setFontColor`): None is "Automatic" (no color mark).
    pub fn set_font_color(&mut self, from: Pos, to: Pos, color: Option<&str>) -> bool {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if from == to {
            return false;
        }
        let c = color.map(|c| c.to_uppercase());
        self.apply_marks(from, to, |m| m.color = c.clone());
        true
    }
}

// ---------- Unhighlight / Rehighlight Card ----------

/// What an Unhighlight Card removed from one paragraph.
#[derive(Clone, Debug)]
struct StashPara {
    /// The card's heading id and this paragraph's offset in the card.
    card: String,
    offset: usize,
    /// The paragraph's text when it was unhighlighted.
    text: Vec<char>,
    /// (from, to, color) highlights removed.
    spans: Vec<(usize, usize, String)>,
}

/// The memory Rehighlight Card reads. The TS maps stashed positions through
/// every later edit; the Rust editor has no position mapping, so a
/// paragraph is found again by its card's heading id and its place in the
/// card (or, failing that, identical text in the card), and offsets are
/// carried across an edit inside it by matching the unchanged text before
/// and after the edit.
#[derive(Clone, Debug, Default)]
pub struct HighlightStash {
    paras: Vec<StashPara>,
}

impl HighlightStash {
    pub fn is_empty(&self) -> bool {
        self.paras.is_empty()
    }
}

fn card_ids(doc: &Doc, heads: &[usize]) -> Vec<(usize, String)> {
    heads.iter().filter_map(|&h| doc.paras[h].id.clone().map(|id| (h, id))).collect()
}

/// Whether anything in these cards is highlighted.
pub fn cards_have_highlight(doc: &Doc, heads: &[usize]) -> bool {
    heads.iter().any(|&h| doc.card_range(h).any(|i| doc.paras[i].runs.iter().any(|r| r.marks.highlight.is_some())))
}

/// Map an offset in `old` to `new` when only the middle changed.
fn map_offset(old: &[char], new: &[char], at: usize, assoc_right: bool) -> Option<usize> {
    if old == new {
        return Some(at);
    }
    let pre = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let max_suf = old.len().min(new.len()) - pre;
    let suf = old.iter().rev().zip(new.iter().rev()).take(max_suf).take_while(|(a, b)| a == b).count();
    let (in_pre, in_suf) = (at <= pre, at >= old.len() - suf);
    let shifted = (at + new.len()).checked_sub(old.len());
    if in_pre && in_suf {
        // The edit was a pure insertion right here.
        if assoc_right { shifted } else { Some(at) }
    } else if in_pre {
        Some(at)
    } else if in_suf {
        shifted
    } else {
        // Inside the changed text: clamp to its edge.
        Some(if assoc_right { pre + (new.len() - suf - pre) } else { pre })
    }
}

impl Doc {
    /// Unhighlight Card: strip every highlight in these cards; returns
    /// what was removed (empty when nothing was highlighted).
    pub fn unhighlight_cards(&mut self, heads: &[usize]) -> HighlightStash {
        let mut stash = HighlightStash::default();
        for (h, id) in card_ids(self, heads) {
            for (offset, i) in self.card_range(h).enumerate() {
                let p = &mut self.paras[i];
                let mut at = 0;
                let mut spans = Vec::new();
                for r in &mut p.runs {
                    let n = r.text.chars().count();
                    if let Some(c) = r.marks.highlight.take() {
                        spans.push((at, at + n, c));
                    }
                    at += n;
                }
                if !spans.is_empty() {
                    let text = p.text().chars().collect();
                    p.normalize();
                    stash.paras.push(StashPara { card: id.clone(), offset, text, spans });
                }
            }
        }
        stash
    }

    /// Rehighlight Card: put back what `stash` holds for these cards, never
    /// over a highlight that's there now. Restored paragraphs leave the
    /// stash. False when nothing could be restored.
    pub fn rehighlight_cards(&mut self, heads: &[usize], stash: &mut HighlightStash) -> bool {
        let cards = card_ids(self, heads);
        let mut changed = false;
        stash.paras.retain(|sp| {
            let Some(&(h, _)) = cards.iter().find(|(_, id)| *id == sp.card) else { return true };
            let range = self.card_range(h);
            let i = Some(h + sp.offset)
                .filter(|i| range.contains(i) && self.paras[*i].kind != Kind::Raw)
                .filter(|&i| {
                    // Same place: the same paragraph if its text is a light
                    // edit of the stashed text (shares a start or an end).
                    let t: Vec<char> = self.paras[i].text().chars().collect();
                    t == sp.text || t.first() == sp.text.first() || t.last() == sp.text.last()
                })
                .or_else(|| range.clone().find(|&i| self.paras[i].text().chars().eq(sp.text.iter().copied())));
            let Some(i) = i else { return true };
            let new: Vec<char> = self.paras[i].text().chars().collect();
            for (a, b, color) in &sp.spans {
                let (Some(a), Some(b)) = (map_offset(&sp.text, &new, *a, true), map_offset(&sp.text, &new, *b, false)) else { continue };
                if a >= b {
                    continue;
                }
                for (k, x, y) in pieces(self, Pos::new(i, a), Pos::new(i, b)) {
                    if marks_at_piece(self, k, x).highlight.is_some() {
                        continue;
                    }
                    changed = true;
                    let c = color.clone();
                    self.apply_marks(Pos::new(k, x), Pos::new(k, y), |m| m.highlight = Some(c.clone()));
                }
            }
            false
        });
        changed
    }

    /// Whether Rehighlight would restore anything in these cards.
    pub fn can_rehighlight(&self, heads: &[usize], stash: &HighlightStash) -> bool {
        let mut probe = self.clone();
        let mut s = stash.clone();
        probe.rehighlight_cards(heads, &mut s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl(t: &str, c: &str) -> Run {
        Run::new(t, Marks { highlight: Some(c.into()), ..Default::default() })
    }

    fn doc() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag"),
            Para::new(Kind::Normal, vec![hl("aa", "cyan"), Run::plain(" bb "), hl("cc", "yellow")]),
            Para::text_para(Kind::Tag, "Two"),
            Para::new(Kind::Normal, vec![hl("dd", "green"), Run::new("ee", Marks { shading: Some("ff0000".into()), ..Default::default() })]),
        ])
    }

    #[test]
    fn lock_card_or_selection() {
        let mut d = doc();
        assert!(d.lock_highlighting(Pos::new(1, 1), Pos::new(1, 1)));
        assert!(d.paras[1].runs.iter().all(|r| r.marks.highlight.is_none()));
        assert_eq!(d.paras[1].runs[0].marks.shading.as_deref(), Some("C0C0C0"));
        assert_eq!(d.paras[3].runs[0].marks.highlight.as_deref(), Some("green"), "other card untouched");
        assert!(!d.lock_highlighting(Pos::new(1, 1), Pos::new(1, 1)), "nothing left");
        let mut d = Doc::new(vec![Para::text_para(Kind::Block, "B"), Para::new(Kind::Normal, vec![hl("x", "cyan")])]);
        assert!(!d.lock_highlighting(Pos::new(1, 0), Pos::new(1, 0)), "not in a card");
    }

    #[test]
    fn standardize_with_exception_and_null_pen() {
        let mut d = doc();
        assert!(d.standardize_highlight(Pos::new(0, 0), Pos::new(0, 0), Some("magenta"), Some("yellow")));
        let colors: Vec<_> = d.paras.iter().flat_map(|p| p.runs.iter()).filter_map(|r| r.marks.highlight.clone()).collect();
        assert_eq!(colors, vec!["magenta", "yellow", "magenta"]);
        assert!(d.standardize_highlight(Pos::new(0, 0), Pos::new(0, 0), None, None));
        assert!(d.paras.iter().flat_map(|p| p.runs.iter()).all(|r| r.marks.highlight.is_none()));
        let mut d = doc();
        assert!(d.standardize_shading(Pos::new(3, 0), Pos::new(3, 4), Some("c0c0c0"), None));
        assert_eq!(d.paras[3].runs[1].marks.shading.as_deref(), Some("C0C0C0"));
        let mut d = doc();
        assert!(!d.standardize_shading(Pos::new(0, 0), Pos::new(0, 0), Some("00ff00"), Some("FF0000")));
    }

    #[test]
    fn convert_both_ways() {
        let mut d = doc();
        assert!(d.highlight_to_shading(Pos::new(1, 0), Pos::new(1, 8)));
        assert_eq!(d.paras[1].runs[0].marks.shading.as_deref(), Some("00FFFF"));
        assert_eq!(d.paras[1].runs.last().unwrap().marks.shading.as_deref(), Some("FFFF00"));
        assert!(d.shading_to_highlight(Pos::new(1, 0), Pos::new(1, 8)));
        assert_eq!(d.paras[1].runs[0].marks.highlight.as_deref(), Some("cyan"));
        assert_eq!(nearest_highlight_name("D2D2D2"), "lightGray");
        assert_eq!(nearest_highlight_name("FA8072"), "lightGray");
    }

    #[test]
    fn trailing_space_is_trimmed() {
        let mut d = doc();
        // "aa bb " — selecting through the space after bb leaves it alone.
        d.paras[1].runs = vec![hl("aa bb ", "cyan")];
        d.highlight_to_shading(Pos::new(1, 0), Pos::new(1, 6));
        assert_eq!(d.paras[1].runs[1].text, " ");
        assert_eq!(d.paras[1].runs[1].marks.highlight.as_deref(), Some("cyan"));
    }

    #[test]
    fn shading_pen_toggles_same_color_only() {
        let mut d = doc();
        assert!(d.toggle_shading(Pos::new(3, 2), Pos::new(3, 4), Some("FF0000")));
        assert_eq!(d.paras[3].runs[1].marks.shading, None, "same color strips");
        assert!(d.toggle_shading(Pos::new(3, 0), Pos::new(3, 4), Some("ffff00")));
        assert!(d.paras[3].runs.iter().all(|r| r.marks.shading.as_deref() == Some("FFFF00")));
        assert!(d.set_font_color(Pos::new(3, 0), Pos::new(3, 1), Some("ff0000")));
        assert_eq!(d.paras[3].runs[0].marks.color.as_deref(), Some("FF0000"));
    }

    #[test]
    fn unhighlight_then_rehighlight_after_edits() {
        let mut d = doc();
        let heads = vec![0];
        let mut stash = d.unhighlight_cards(&heads);
        assert!(!cards_have_highlight(&d, &heads));
        assert!(cards_have_highlight(&d, &[2]), "other card kept");
        // Type at the start of the paragraph, and highlight one word anew.
        d.insert_text(Pos::new(1, 0), "XY", &Marks::default());
        d.apply_marks(Pos::new(1, 8), Pos::new(1, 10), |m| m.highlight = Some("red".into()));
        assert!(d.can_rehighlight(&heads, &stash));
        assert!(d.rehighlight_cards(&heads, &mut stash));
        let runs: Vec<_> = d.paras[1].runs.iter().map(|r| (r.text.clone(), r.marks.highlight.clone())).collect();
        assert_eq!(
            runs,
            vec![("XY".into(), None), ("aa".into(), Some("cyan".into())), (" bb ".into(), None), ("cc".into(), Some("red".into()))],
            "restored where it was, never over the new highlight"
        );
        assert!(stash.is_empty());
    }

    #[test]
    fn map_offsets_across_an_edit() {
        let o: Vec<char> = "hello world".chars().collect();
        let n: Vec<char> = "hello big world".chars().collect();
        assert_eq!(map_offset(&o, &n, 6, true), Some(10));
        assert_eq!(map_offset(&o, &n, 5, false), Some(5));
        assert_eq!(map_offset(&o, &n, 11, false), Some(15));
    }
}
