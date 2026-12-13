//! Logos card search (`logos-search.ts`): the shapes of its two endpoints and
//! turning a card from it into paragraphs. Logos indexes cards cut from the
//! round docs teams open-source on opencaselist. The network calls live in the
//! app; this is everything that can be tested without them.
//!
//! Formatting ranges on a full card are `[paragraph, start, end]` with `end`
//! exclusive, where paragraph 0 is the tag, 1 the cite and 2+ index `body`
//! (`body[i]` is paragraph `i + 2`). The cite's own bold span comes separately
//! as `cite_emphasis: [start, end][]`. Offsets are UTF-16 code units, as in
//! JavaScript strings.

use crate::model::{Evidence, Kind, Marks, Para, Run};
use serde::Deserialize;

pub const LOGOS_API: &str = "https://logos-debate.duckdns.org";

/// One row of a search.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct LogosResult {
    pub id: String,
    pub tag: String,
    pub cite: String,
    #[serde(default)]
    pub division: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub school: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
}

/// A full card from `/card`.
#[derive(Clone, Debug, Deserialize, Default)]
pub struct LogosCard {
    #[serde(default)]
    pub id: String,
    pub tag: String,
    pub cite: String,
    #[serde(default)]
    pub cite_emphasis: Vec<(usize, usize)>,
    pub body: Vec<String>,
    #[serde(default)]
    pub highlights: Vec<(usize, usize, usize)>,
    #[serde(default)]
    pub underlines: Vec<(usize, usize, usize)>,
    #[serde(default)]
    pub emphasis: Vec<(usize, usize, usize)>,
}

/// `/query` -> its results (rows missing a field are dropped).
pub fn parse_results(json: &str) -> Vec<LogosResult> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    v.get("results")
        .and_then(|r| r.as_array())
        .map(|a| a.iter().filter_map(|r| serde_json::from_value::<LogosResult>(r.clone()).ok()).collect())
        .unwrap_or_default()
}

pub fn parse_card(json: &str) -> Result<LogosCard, String> {
    serde_json::from_str::<LogosCard>(json).map_err(|_| "Logos returned a card in an unexpected shape".to_string())
}

/// The right-hand text of a Logos row: just the school (`logosRowMeta`).
pub fn row_meta(r: &LogosResult) -> String {
    r.school.as_deref().unwrap_or("").trim().to_string()
}

/// The preview's subtitle (`logosPreviewMeta`): "College policy · 2025
/// caselist · UTD · Neg".
pub fn preview_meta(r: &LogosResult) -> String {
    let div = match r.division.as_deref() {
        Some("ndtceda") => "College policy",
        Some("hspolicy") => "HS policy",
        _ => "",
    };
    let y = r.year.as_deref().unwrap_or("").trim();
    let year = match y {
        "" => String::new(),
        y if y.len() == 2 && y.bytes().all(|b| b.is_ascii_digit()) => format!("20{y} caselist"),
        y => format!("{y} caselist"),
    };
    let side = match r.side.as_deref() {
        Some("A") => "Aff",
        Some("N") => "Neg",
        _ => "",
    };
    [div, &year, &row_meta(r), side].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" \u{b7} ")
}

/// A cite cut after its year (`logosShortCite`): "Burger 26 MSOL, RN, …" →
/// "Burger 26". With no year it is cut at its first comma, bracket or
/// parenthesis; one that is all name stays whole.
pub fn short_cite(cite: &str) -> String {
    let c = cite.split_whitespace().collect::<Vec<_>>().join(" ");
    let cs: Vec<char> = c.chars().collect();
    let sep = |ch: char| ch.is_whitespace() || matches!(ch, ',' | '(' | '[');
    // Where a date or year starting at `i` ends, if one does.
    let year_end = |i: usize| -> Option<usize> {
        let digits = |mut p: usize, max: usize| {
            let s = p;
            while p < cs.len() && p - s < max && cs[p].is_ascii_digit() {
                p += 1;
            }
            p - s
        };
        let ok = |e: usize| e >= cs.len() || !(cs[e].is_ascii_digit() || cs[e] == '/');
        let cut = |p: usize| p < cs.len() && matches!(cs[p], '/' | '.' | '-');
        for d1 in (1..=digits(i, 2)).rev() {
            let p = i + d1;
            if !cut(p) {
                continue;
            }
            for d2 in (1..=digits(p + 1, 2)).rev() {
                let q = p + 1 + d2;
                if cut(q) {
                    for d3 in (2..=digits(q + 1, 4)).rev() {
                        if ok(q + 1 + d3) {
                            return Some(q + 1 + d3);
                        }
                    }
                }
            }
        }
        let i = if i < cs.len() && matches!(cs[i], '\'' | '\u{2018}' | '\u{2019}') { i + 1 } else { i };
        [4, 2].into_iter().find(|&n| digits(i, n) == n && ok(i + n)).map(|n| i + n)
    };
    for i in 1..cs.len() {
        if !sep(cs[i - 1]) {
            continue;
        }
        if let Some(e) = year_end(i) {
            let mut a = i;
            while a > 0 && sep(cs[a - 1]) {
                a -= 1;
            }
            let name: String = cs[..a].iter().collect();
            if !name.trim().is_empty() {
                return format!("{name} {}", cs[i..e].iter().collect::<String>());
            }
        }
    }
    let cut = c.split([',', '(', '[']).next().unwrap_or("").trim();
    if cut.is_empty() { c.clone() } else { cut.to_string() }
}

type Layer<'a> = (Vec<(usize, usize)>, &'a dyn Fn(&mut Marks));

/// `text` cut at every range boundary, each piece carrying the marks whose
/// ranges cover it. Ranges are in UTF-16 units, clamped; empty ones skipped.
/// Layers apply in order, so a later one's marks win where they overlap.
fn marked_runs(text: &str, layers: &[Layer]) -> Vec<Run> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let n = units.len();
    let clamped: Vec<(Vec<(usize, usize)>, &dyn Fn(&mut Marks))> = layers
        .iter()
        .map(|(rs, f)| (rs.iter().map(|&(s, e)| (s.min(n), e.min(n))).filter(|(s, e)| e > s).collect(), *f))
        .collect();
    let mut cuts: Vec<usize> = vec![0, n];
    for (rs, _) in &clamped {
        for &(s, e) in rs {
            cuts.push(s);
            cuts.push(e);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<Run> = Vec::new();
    for w in cuts.windows(2) {
        let (from, to) = (w[0], w[1]);
        let mut m = Marks::default();
        for (rs, f) in &clamped {
            if rs.iter().any(|&(s, e)| s <= from && to <= e) {
                f(&mut m);
            }
        }
        let piece = String::from_utf16_lossy(&units[from..to]);
        match out.last_mut() {
            Some(l) if l.marks == m => l.text.push_str(&piece),
            _ => out.push(Run::new(piece, m)),
        }
    }
    out
}

fn ranges_for(list: &[(usize, usize, usize)], paragraph: usize) -> Vec<(usize, usize)> {
    list.iter().filter(|r| r.0 == paragraph).map(|r| (r.1, r.2)).collect()
}

/// A card ready to insert: its tag, its cite (the `cite_emphasis` span as the
/// Cite style), then one body paragraph per non-empty `body` entry carrying
/// underline, emphasis and highlight. Emphasis wins over underline where both
/// cover a run (the named-style marks exclude each other). `highlight` is the
/// OOXML highlight name to use (the user's).
pub fn build_card_paras(card: &LogosCard, highlight: &str) -> Vec<Para> {
    let mut out = vec![Para::text_para(Kind::Tag, card.tag.trim())];
    if !card.cite.is_empty() {
        let cite = |m: &mut Marks| m.evidence = Some(Evidence::Cite);
        out.push(Para::new(Kind::Normal, marked_runs(&card.cite, &[(card.cite_emphasis.clone(), &cite)])));
    } else {
        out.push(Para::new(Kind::Normal, Vec::new()));
    }
    for (i, text) in card.body.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        let paragraph = i + 2;
        let underline = |m: &mut Marks| m.evidence = Some(Evidence::Underline);
        let emphasis = |m: &mut Marks| m.evidence = Some(Evidence::Emphasis);
        let hl = highlight.to_string();
        let highlight_mark = move |m: &mut Marks| m.highlight = Some(hl.clone());
        let runs = marked_runs(
            text,
            &[
                (ranges_for(&card.underlines, paragraph), &underline),
                (ranges_for(&card.emphasis, paragraph), &emphasis),
                (ranges_for(&card.highlights, paragraph), &highlight_mark),
            ],
        );
        out.push(Para::new(Kind::Normal, runs));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cites_are_cut_after_the_year() {
        for (c, w) in [
            ("Burger 26 MSOL, RN, NEA-BC, LNC, is the Founder and CEO", "Burger 26"),
            ("Smith and Lee '21 [prof at Yale]", "Smith and Lee '21"),
            ("Waldenström, 2019, Uppsala", "Waldenström 2019"),
            ("Doe 2/3/24 \"Title\"", "Doe 2/3/24"),
            ("Kim, prof at Yale", "Kim"),
            ("Jones", "Jones"),
        ] {
            assert_eq!(short_cite(c), w);
        }
    }

    #[test]
    fn a_card_becomes_tag_cite_and_marked_body() {
        let json = r#"{"id":"7","tag":" Nukes bad ","cite":"Smith 24","cite_emphasis":[[0,5]],
            "body":["abcdefghij","","second"],
            "underlines":[[2,0,6],[4,0,6]],"emphasis":[[2,2,4]],"highlights":[[2,3,8],[4,0,3]]}"#;
        let card = parse_card(json).unwrap();
        let p = build_card_paras(&card, "yellow");
        assert_eq!(p.len(), 4); // tag, cite, first body, last body (the empty one is dropped)
        assert_eq!(p[0].kind, Kind::Tag);
        assert_eq!(p[0].text(), "Nukes bad");
        assert_eq!(p[1].runs[0].marks.evidence, Some(Evidence::Cite));
        assert_eq!(p[1].runs[0].text, "Smith");
        assert_eq!(p[1].runs[1].text, " 24");
        // "abcdefghij": underline 0-6, emphasis 2-4 wins over it, highlight 3-8.
        let r = &p[2].runs;
        let texts: Vec<&str> = r.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, vec!["ab", "c", "d", "ef", "gh", "ij"]);
        assert_eq!(r[0].marks.evidence, Some(Evidence::Underline));
        assert_eq!(r[1].marks.evidence, Some(Evidence::Emphasis)); // "c": 2-3 emphasis, no highlight
        assert_eq!(r[2].marks.highlight.as_deref(), Some("yellow")); // "d": emphasis + highlight
        assert_eq!(r[2].marks.evidence, Some(Evidence::Emphasis));
        assert_eq!(r[3].marks.evidence, Some(Evidence::Underline)); // "ef": underline + highlight
        assert_eq!(r[3].marks.highlight.as_deref(), Some("yellow"));
        assert_eq!(r[4].marks.evidence, None); // "gh": highlight only
        assert_eq!(r[4].marks.highlight.as_deref(), Some("yellow"));
        assert!(r[5].marks.is_plain()); // "ij"
        assert_eq!(p[3].runs[0].text, "sec");
        assert_eq!(p[3].runs[0].marks.evidence, Some(Evidence::Underline));
    }

    #[test]
    fn results_drop_malformed_rows_and_meta_reads_like_the_desktop() {
        let json = r#"{"results":[{"id":"1","tag":"T","cite":"C","division":"hspolicy","year":"24","school":"Lowell","side":"N"},{"tag":"no id"}]}"#;
        let r = parse_results(json);
        assert_eq!(r.len(), 1);
        assert_eq!(row_meta(&r[0]), "Lowell");
        assert_eq!(preview_meta(&r[0]), "HS policy \u{b7} 2024 caselist \u{b7} Lowell \u{b7} Neg");
        assert!(parse_results("not json").is_empty());
        assert!(parse_card(r#"{"tag":"x"}"#).is_err());
    }

    #[test]
    fn ranges_count_utf16_units_like_javascript() {
        // "😀" is two UTF-16 units: a range 2-3 covers the "b" after it.
        let card = LogosCard { tag: "t".into(), cite: String::new(), body: vec!["😀b".into()], underlines: vec![(2, 2, 3)], ..Default::default() };
        let p = build_card_paras(&card, "yellow");
        let b = &p[2].runs;
        assert_eq!(b[0].text, "😀");
        assert_eq!(b[1].text, "b");
        assert_eq!(b[1].marks.evidence, Some(Evidence::Underline));
    }
}
