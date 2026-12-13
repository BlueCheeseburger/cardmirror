//! Citation tools: Copy Previous Cite (`copyPreviousCite` /
//! `findPreviousCites` / `computeCitePasteLocation` in
//! `src/editor/ribbon-commands.ts`), Extract Card (`extract-card.ts`),
//! Copy All Cards With Matching Cite (`copy-matching-cite.ts`) and
//! Create Reference (`create-reference.ts`).
//!
//! The TS code walks ProseMirror's card tree. Here a card is the Tag /
//! Analytic paragraph plus the body paragraphs after it
//! ([`Doc::card_range`]); a cite paragraph is a Normal paragraph holding
//! cite text ([`Para::has_cite`]), as everywhere else in this crate.

use regex::Regex;
use std::sync::OnceLock;

use crate::edit::Pos;
use crate::model::*;

fn is_cite_para(p: &Para) -> bool {
    p.kind == Kind::Normal && p.has_cite()
}

fn is_body_para(p: &Para) -> bool {
    p.kind == Kind::Normal && !p.has_cite()
}

/// The Tag / Analytic heading of the card holding paragraph `i`, if any.
pub fn card_head(doc: &Doc, i: usize) -> Option<usize> {
    let mut h = i.min(doc.paras.len().saturating_sub(1));
    loop {
        match doc.paras[h].kind {
            Kind::Tag | Kind::Analytic => return Some(h),
            Kind::Normal | Kind::Undertag | Kind::Raw if h > 0 => h -= 1,
            _ => return None,
        }
    }
}

// ---------- Copy Previous Cite ----------

/// `findPreviousCites`: cites earlier in the cursor's own card win; else
/// the most recent source before it (a card with cites, or a run of
/// free-standing cite paragraphs).
pub fn previous_cites(doc: &Doc, at: Pos) -> Vec<Para> {
    let head = card_head(doc, at.para);
    if let Some(h) = head {
        let here: Vec<Para> = (h + 1..at.para).filter(|&i| is_cite_para(&doc.paras[i])).map(|i| doc.paras[i].clone()).collect();
        if !here.is_empty() {
            return here;
        }
    }
    let limit = head.unwrap_or(at.para);
    let mut best: Vec<Para> = Vec::new();
    let mut group: Vec<Para> = Vec::new();
    let mut card: Option<Vec<Para>> = None;
    let end_card = |card: &mut Option<Vec<Para>>, best: &mut Vec<Para>| {
        if let Some(found) = card.take() {
            if !found.is_empty() {
                *best = found;
            }
        }
    };
    for p in &doc.paras[..limit] {
        match p.kind {
            Kind::Tag | Kind::Analytic => {
                if !group.is_empty() {
                    best = std::mem::take(&mut group);
                }
                end_card(&mut card, &mut best);
                card = Some(Vec::new());
            }
            Kind::Pocket | Kind::Hat | Kind::Block => {
                if !group.is_empty() {
                    best = std::mem::take(&mut group);
                }
                end_card(&mut card, &mut best);
            }
            _ => match card.as_mut() {
                Some(found) => {
                    if is_cite_para(p) {
                        found.push(p.clone());
                    }
                }
                None => {
                    if is_cite_para(p) {
                        group.push(p.clone());
                    } else if !group.is_empty() {
                        best = std::mem::take(&mut group);
                    }
                }
            },
        }
    }
    end_card(&mut card, &mut best);
    if !group.is_empty() {
        best = group;
    }
    best
}

impl Doc {
    /// Copy Previous Cite (Alt+F8). Returns the new cursor (the end of the
    /// last pasted cite), or None when there's no earlier cite.
    pub fn copy_previous_cite(&mut self, at: Pos, nearest_only: bool) -> Option<Pos> {
        let at = self.clamp(at);
        let mut cites = previous_cites(self, at);
        if cites.is_empty() {
            return None;
        }
        if nearest_only && cites.len() > 1 {
            cites = vec![cites.pop().unwrap()];
        }
        let zone = self.paras[at.para].zone;
        for c in &mut cites {
            c.zone = zone;
            c.touch();
        }
        // `computeCitePasteLocation`.
        let cur = &self.paras[at.para];
        let body_like = matches!(cur.kind, Kind::Normal | Kind::Undertag);
        let idx = if body_like && cur.text().trim().is_empty() {
            self.paras.remove(at.para);
            at.para
        } else if body_like && at.offset == 0 {
            at.para
        } else {
            at.para + 1
        };
        let n = cites.len();
        for (k, c) in cites.into_iter().enumerate() {
            self.paras.insert(idx + k, c);
        }
        let last = idx + n - 1;
        Some(Pos::new(last, self.paras[last].len()))
    }

    /// Extract Card (Alt+Shift+F8): copy the selected body text into a new
    /// card right after the source card, under copies of its heading (fresh
    /// id, numbering kept but never a restart) and cite paragraphs. Returns
    /// the new card's heading index; None when the selection isn't body text
    /// inside one card.
    pub fn extract_card(&mut self, from: Pos, to: Pos) -> Option<usize> {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if from == to {
            return None;
        }
        let h = card_head(self, from.para)?;
        if h == from.para || card_head(self, to.para) != Some(h) {
            return None;
        }
        let range = self.card_range(h);
        let mut heading = self.paras[h].clone();
        heading.id = Some(new_heading_id());
        heading.num_restart = false;
        heading.touch();
        let mut out = vec![heading];
        for i in range.clone() {
            if i != h && is_cite_para(&self.paras[i]) {
                out.push(self.paras[i].clone());
            }
        }
        let mut bodies = 0;
        for (k, p) in self.slice(from, to).into_iter().enumerate() {
            // Every paragraph the selection touches (even at its very edge,
            // as in the TS) must be card body.
            if !is_body_para(&self.paras[from.para + k]) {
                return None;
            }
            if !p.is_empty() {
                out.push(p);
                bodies += 1;
            }
        }
        if bodies == 0 {
            return None;
        }
        let at = range.end;
        for (k, mut p) in out.into_iter().enumerate() {
            p.touch();
            self.paras.insert(at + k, p);
        }
        Some(at)
    }
}

// ---------- Copy All Cards With Matching Cite ----------

/// What the selection asks to match (`CiteMatchQuery`).
#[derive(Debug, Clone, PartialEq)]
pub struct CiteQuery {
    pub needle: String,
    /// True: a card's cite must equal the needle; false: contain it.
    pub whole: bool,
}

/// `normalizeCiteText`: fold curly quotes, dashes and "..." the way Find
/// does, collapse whitespace, lowercase.
pub fn normalize_cite_text(s: &str) -> String {
    static DASH: OnceLock<Regex> = OnceLock::new();
    let dash = DASH.get_or_init(|| Regex::new(r"\p{Dash}").unwrap());
    let folded: String = s
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            c => c,
        })
        .collect();
    let folded = dash.replace_all(&folded, "-").replace("...", "…");
    folded.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A paragraph's text with pictures and notes as spaces (`textBetween`
/// with a `' '` leaf text).
fn leaf_text(runs: &[Run]) -> String {
    runs.iter().map(|r| if r.is_atom() { " ".to_string() } else { r.text.clone() }).collect()
}

/// `citeQueryFromSelection`.
pub fn cite_query(doc: &Doc, from: Pos, to: Pos) -> Option<CiteQuery> {
    let (from, to) = (doc.clamp(from.min(to)), doc.clamp(from.max(to)));
    if from == to {
        let p = &doc.paras[from.para];
        return is_cite_para(p).then(|| CiteQuery { needle: normalize_cite_text(&leaf_text(&p.runs)), whole: true });
    }
    let k = (from.para..=to.para).find(|&i| is_cite_para(&doc.paras[i]))?;
    let p = &doc.paras[k];
    let a = if k == from.para { from.offset } else { 0 };
    let b = if k == to.para { to.offset } else { p.len() };
    let whole_cite = a == 0 && b >= p.len();
    let all = leaf_text(&p.runs);
    let part = if whole_cite { all.clone() } else { all.chars().skip(a).take(b.saturating_sub(a)).collect() };
    let needle = normalize_cite_text(&part);
    if needle.is_empty() {
        return Some(CiteQuery { needle: normalize_cite_text(&all), whole: true });
    }
    Some(CiteQuery { needle, whole: whole_cite })
}

/// `cardsWithMatchingCite`: every card whose cite matches, in document
/// order, its numbering cleared. Cards in a live view are skipped (they
/// mirror cards found elsewhere); cards in a linked copy count.
pub fn cards_with_matching_cite(doc: &Doc, q: &CiteQuery) -> Vec<Para> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        if !matches!(p.kind, Kind::Tag | Kind::Analytic) {
            i += 1;
            continue;
        }
        let range = doc.card_range(i);
        let live = p.zone.and_then(|z| doc.zone(z)).is_some_and(|z| z.live_view);
        let hit = !live
            && range.clone().any(|k| {
                let c = &doc.paras[k];
                if !is_cite_para(c) {
                    return false;
                }
                let hay = normalize_cite_text(&leaf_text(&c.runs));
                if q.whole { hay == q.needle } else { hay.contains(&q.needle) }
            });
        if hit {
            for k in range.clone() {
                let mut c = doc.paras[k].clone();
                if k == i {
                    c.num_role = NumRole::None;
                    c.num_restart = false;
                }
                c.zone = None;
                out.push(c);
            }
        }
        i = range.end;
    }
    out
}

// ---------- Create Reference ----------

/// What highlighted runs become in a reference excerpt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RefHighlight {
    /// Light gray background (`C0C0C0`).
    Shading,
    /// A background in the highlight's own color.
    Convert,
    Keep,
    Remove,
}

/// `CreateReferenceOptions`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RefOptions {
    pub include_heading: bool,
    /// "[", "[[", "<", "<<", "{" or "{{".
    pub delimiter: String,
    pub include_cite: bool,
    pub custom_heading: String,
    pub heading_bold: bool,
    pub heading_italic: bool,
    pub heading_emphasized: bool,
    pub heading_underlined: bool,
    pub shrink: bool,
    pub shrink_pt: f32,
    pub highlight: RefHighlight,
    pub gray50: bool,
}

impl Default for RefOptions {
    fn default() -> Self {
        RefOptions {
            include_heading: true,
            delimiter: "<<".into(),
            include_cite: true,
            custom_heading: String::new(),
            heading_bold: false,
            heading_italic: false,
            heading_emphasized: false,
            heading_underlined: false,
            shrink: true,
            shrink_pt: 3.0,
            highlight: RefHighlight::Shading,
            gray50: false,
        }
    }
}

/// The closing bracket for an opening one (`condenseWarningCloseFor`).
pub fn close_for(open: &str) -> &'static str {
    match open {
        "[[" => "]]",
        "<" => ">",
        "<<" => ">>",
        "{" => "}",
        "{{" => "}}",
        _ => "]",
    }
}

/// `collectCiteText`: the cite-styled runs of a card, joined, with
/// whitespace between two cite runs kept.
pub fn collect_cite_text(paras: &[Para]) -> String {
    let runs: Vec<(&str, bool)> = paras.iter().flat_map(|p| p.runs.iter()).map(|r| (r.text.as_str(), r.marks.evidence == Some(Evidence::Cite))).collect();
    let mut out = String::new();
    let mut started = false;
    for (i, (t, cite)) in runs.iter().enumerate() {
        if *cite {
            out.push_str(t);
            started = true;
        } else if started && !t.is_empty() && t.trim().is_empty() && runs[i + 1..].iter().any(|(_, c)| *c) {
            out.push_str(t);
        }
    }
    // `fixAmpersandSpacing`.
    static AMP: OnceLock<Regex> = OnceLock::new();
    AMP.get_or_init(|| Regex::new(r"(^|\s)&(\S)").unwrap()).replace_all(&out, "$1& $2").into_owned()
}

/// `referenceHeadingText`.
pub fn reference_heading(cite: &str, o: &RefOptions) -> String {
    let cite_part = if o.include_cite { cite.trim().to_uppercase() } else { String::new() };
    let custom = o.custom_heading.trim();
    let label = if !custom.is_empty() {
        static CITE: OnceLock<Regex> = OnceLock::new();
        let re = CITE.get_or_init(|| Regex::new(r"(?i)%cite%").unwrap());
        let l = if re.is_match(custom) {
            re.replace_all(custom, cite_part.as_str()).into_owned()
        } else if !cite_part.is_empty() {
            format!("{cite_part} {custom}")
        } else {
            custom.to_string()
        };
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() { "FOR REFERENCE".to_string() } else { l }
    } else if cite_part.is_empty() {
        "FOR REFERENCE".to_string()
    } else {
        format!("{cite_part} FOR REFERENCE")
    };
    format!("{}{label}{}", o.delimiter, close_for(&o.delimiter))
}

/// `buildReferenceNodes`: the heading line and the selected body
/// paragraphs (whole paragraphs, as in the TS), restyled. None unless every
/// paragraph the selection touches is body text of one card (Tag cards
/// only, as in the TS). `pt_of` is a run's size as displayed
/// (`effectivePtForNode`), so Shrink takes each run down from its own size.
pub fn reference_paras(doc: &Doc, from: Pos, to: Pos, pt_of: &dyn Fn(Kind, &Marks) -> f32, o: &RefOptions) -> Option<Vec<Para>> {
    let (from, to) = (doc.clamp(from.min(to)), doc.clamp(from.max(to)));
    if from == to {
        return None;
    }
    let h = card_head(doc, from.para)?;
    if doc.paras[h].kind != Kind::Tag || card_head(doc, to.para) != Some(h) {
        return None;
    }
    if !(from.para..=to.para).all(|i| is_body_para(&doc.paras[i])) {
        return None;
    }
    let card: Vec<Para> = doc.card_range(h).map(|i| doc.paras[i].clone()).collect();
    let mut out = Vec::new();
    if o.include_heading {
        let mut m = Marks { bold: o.heading_bold, italic: o.heading_italic, ..Default::default() };
        if o.heading_emphasized {
            m.evidence = Some(Evidence::Emphasis);
        } else if o.heading_underlined {
            m.evidence = Some(Evidence::Underline);
        }
        out.push(Para::new(Kind::Normal, vec![Run::new(reference_heading(&collect_cite_text(&card), o), m)]));
    }
    let body_color = if o.gray50 { "808080" } else { "000000" };
    for i in from.para..=to.para {
        let mut p = doc.paras[i].clone();
        p.zone = None;
        for r in &mut p.runs {
            if r.is_atom() {
                continue;
            }
            let m = &mut r.marks;
            let had = m.highlight.take();
            if o.highlight == RefHighlight::Keep {
                m.highlight = had.clone();
            }
            // An existing background color is left as it is.
            if let Some(name) = had.filter(|_| m.shading.is_none()) {
                match o.highlight {
                    RefHighlight::Shading => m.shading = Some("C0C0C0".into()),
                    RefHighlight::Convert => m.shading = Some(crate::docx_import::highlight_hex(&name).unwrap_or("FFFF00").to_string()),
                    _ => {}
                }
            }
            if o.shrink {
                let pt = m.size.map(|hp| hp as f32 / 2.0).unwrap_or_else(|| pt_of(p.kind, m));
                let new = (pt - o.shrink_pt).max(1.0);
                m.size = Some((new * 2.0).round() as u32);
            }
            m.color = Some(body_color.into());
        }
        p.normalize();
        out.push(p);
    }
    Some(out)
}

/// Plain text for the clipboard: paragraphs joined by blank lines.
pub fn reference_plain(paras: &[Para]) -> String {
    paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cite(t: &str) -> Para {
        Para::new(Kind::Normal, vec![Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() }), Run::plain(" quals")])
    }
    fn body(t: &str) -> Para {
        Para::text_para(Kind::Normal, t)
    }

    fn doc() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Block, "Block"),
            Para::text_para(Kind::Tag, "Tag one"),
            cite("Smith 24"),
            body("first body"),
            Para::text_para(Kind::Tag, "Tag two"),
            body("second body"),
            Para::text_para(Kind::Tag, "Tag three"),
            cite("Jones 23"),
            cite("Jones 23b"),
            body("third body"),
        ])
    }

    #[test]
    fn previous_cite_sources() {
        let d = doc();
        // In card two (no cite): the previous card's cite.
        let c = previous_cites(&d, Pos::new(5, 3));
        assert_eq!(c.iter().map(|p| p.text()).collect::<Vec<_>>(), vec!["Smith 24 quals"]);
        // In card three's body: its own cites win.
        assert_eq!(previous_cites(&d, Pos::new(9, 0)).len(), 2);
        // On the cite line itself: that cite isn't "before" the cursor.
        assert_eq!(previous_cites(&d, Pos::new(7, 2))[0].text(), "Smith 24 quals");
    }

    #[test]
    fn previous_cite_paste_places() {
        // Mid-body: after the paragraph, cursor at the end of the cite.
        let mut d = doc();
        let p = d.copy_previous_cite(Pos::new(5, 3), true).unwrap();
        assert_eq!(p, Pos::new(6, "Smith 24 quals".chars().count()));
        assert_eq!(d.paras[6].text(), "Smith 24 quals");
        // At offset 0 of a body paragraph: before it.
        let mut d = doc();
        d.copy_previous_cite(Pos::new(5, 0), true).unwrap();
        assert_eq!(d.paras[5].text(), "Smith 24 quals");
        assert_eq!(d.paras[6].text(), "second body");
        // A blank body paragraph is replaced.
        let mut d = doc();
        d.paras[5] = body("  ");
        let n = d.paras.len();
        d.copy_previous_cite(Pos::new(5, 1), true).unwrap();
        assert_eq!(d.paras.len(), n);
        assert!(d.paras[5].has_cite());
        // Nearest only vs the whole group.
        let mut d = doc();
        d.paras.push(Para::text_para(Kind::Tag, "Tag four"));
        d.paras.push(body("x"));
        let last = d.paras.len() - 1;
        d.copy_previous_cite(Pos::new(last, 1), false).unwrap();
        assert_eq!(d.paras.len(), last + 3);
        let mut d2 = doc();
        d2.paras.push(Para::text_para(Kind::Tag, "Tag four"));
        d2.paras.push(body("x"));
        d2.copy_previous_cite(Pos::new(last, 1), true).unwrap();
        assert_eq!(d2.paras[last + 1].text(), "Jones 23b quals");
    }

    #[test]
    fn free_floating_cites_count() {
        let d = Doc::new(vec![Para::text_para(Kind::Block, "B"), cite("Loose 20"), body("plain"), Para::text_para(Kind::Tag, "T"), body("b")]);
        assert_eq!(previous_cites(&d, Pos::new(4, 0))[0].text(), "Loose 20 quals");
    }

    #[test]
    fn extract_card_copies_selection() {
        let mut d = doc();
        let at = d.extract_card(Pos::new(9, 0), Pos::new(9, 5)).unwrap();
        assert_eq!(at, 10);
        assert_eq!(d.paras[10].text(), "Tag three");
        assert_ne!(d.paras[10].id, d.paras[6].id);
        assert_eq!(d.paras[11].text(), "Jones 23 quals");
        assert_eq!(d.paras[13].text(), "third");
        assert_eq!(d.paras[9].text(), "third body", "source untouched");
        // Reaching into a cite or another card refuses.
        let mut d = doc();
        assert!(d.extract_card(Pos::new(8, 0), Pos::new(9, 3)).is_none());
        assert!(d.extract_card(Pos::new(5, 0), Pos::new(9, 3)).is_none());
        assert!(d.extract_card(Pos::new(9, 2), Pos::new(9, 2)).is_none());
    }

    #[test]
    fn matching_cite_whole_and_part() {
        let mut d = doc();
        d.paras.push(Para::text_para(Kind::Tag, "Tag four"));
        d.paras.push(cite("Smith 24"));
        d.paras[10].num_role = NumRole::Number;
        let q = cite_query(&d, Pos::new(2, 3), Pos::new(2, 3)).unwrap();
        assert!(q.whole);
        let cards = cards_with_matching_cite(&d, &q);
        assert_eq!(cards.iter().filter(|p| p.kind == Kind::Tag).count(), 2);
        assert!(cards.iter().all(|p| p.num_role == NumRole::None));
        // Part of a cite: contains.
        let q = cite_query(&d, Pos::new(7, 0), Pos::new(7, 5)).unwrap();
        assert_eq!(q, CiteQuery { needle: "jones".into(), whole: false });
        assert_eq!(cards_with_matching_cite(&d, &q).iter().filter(|p| p.kind == Kind::Tag).count(), 1);
        // No cite touched.
        assert!(cite_query(&d, Pos::new(3, 1), Pos::new(3, 1)).is_none());
        assert_eq!(normalize_cite_text("  Smith’s  —  “x”... "), "smith's - \"x\"…");
    }

    #[test]
    fn create_reference_restyles() {
        let mut d = doc();
        d.paras[3].runs = vec![
            Run::new("read", Marks { highlight: Some("cyan".into()), evidence: Some(Evidence::Underline), ..Default::default() }),
            Run::plain(" rest"),
        ];
        let o = RefOptions::default();
        let out = reference_paras(&d, Pos::new(3, 1), Pos::new(3, 2), &|_, _| 11.0, &o).unwrap();
        assert_eq!(out[0].text(), "<<SMITH 24 FOR REFERENCE>>");
        let r = &out[1].runs[0].marks;
        assert_eq!((r.highlight.clone(), r.shading.as_deref(), r.size, r.color.as_deref()), (None, Some("C0C0C0"), Some(16), Some("000000")));
        assert_eq!(out[1].text(), "read rest", "whole paragraphs");
        let conv = RefOptions { highlight: RefHighlight::Convert, shrink: false, include_heading: false, ..Default::default() };
        let out = reference_paras(&d, Pos::new(3, 1), Pos::new(3, 2), &|_, _| 11.0, &conv).unwrap();
        assert_eq!(out[0].runs[0].marks.shading.as_deref(), Some("00FFFF"));
        assert_eq!(out[0].runs[0].marks.size, None);
        // Touching a cite refuses.
        assert!(reference_paras(&d, Pos::new(2, 0), Pos::new(3, 2), &|_, _| 11.0, &o).is_none());
        let custom = RefOptions { custom_heading: "see %cite% too".into(), delimiter: "[".into(), ..Default::default() };
        assert_eq!(reference_heading("Smith 24", &custom), "[see SMITH 24 too]");
        let nocite = RefOptions { include_cite: false, custom_heading: "%cite% ref".into(), ..Default::default() };
        assert_eq!(reference_heading("Smith 24", &nocite), "<<ref>>");
    }

    #[test]
    fn cite_text_bridges_only_between_cites() {
        let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        let p = Para::new(Kind::Normal, vec![Run::new("Smith", cite.clone()), Run::plain(" "), Run::new("&Jones 24", cite.clone()), Run::plain(" ")]);
        assert_eq!(collect_cite_text(&[p]), "Smith & Jones 24");
    }
}
