//! Differential check of Select Similar (`similar.rs`) against the desktop:
//! `similar_check doc.json` (a `clipboard_check` output) prints, for a
//! cursor at every few characters and for each named style, the ranges the
//! Rust matcher finds. A tsx script runs `computeSimilarMatches` /
//! `computeStyleMatches` with the plain size resolver and compares.
use cardmirror_core::similar::{similar_matches, style_matches, StyleSel};
use cardmirror_core::*;
use serde_json::{json, Value};

fn main() {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    let doc = Doc::new(native::paras_from_slice_json(&v["doc"]));
    let pt = |_: Kind, m: &Marks| m.size.map_or(11.0, |h| h as f32 / 2.0);
    let r = |m: Vec<(Pos, Pos)>| m.into_iter().map(|(a, b)| json!([a.para, a.offset, b.para, b.offset])).collect::<Vec<_>>();
    let mut cases = Vec::new();
    for (i, p) in doc.paras.iter().enumerate() {
        for o in (0..=p.len()).step_by(3) {
            cases.push(json!({ "at": [i, o], "scope": null, "m": r(similar_matches(&doc, Pos::new(i, o), None, &pt)) }));
        }
    }
    let scope = (Pos::new(3, 4), Pos::new(9, 6));
    cases.push(json!({ "at": [5, 20], "scope": [3, 4, 9, 6], "m": r(similar_matches(&doc, Pos::new(5, 20), Some(scope), &pt)) }));
    let mut styles = Vec::new();
    for (name, sel) in [
        ("pocket", StyleSel::Block(Kind::Pocket)), ("hat", StyleSel::Block(Kind::Hat)), ("block", StyleSel::Block(Kind::Block)),
        ("tag", StyleSel::Block(Kind::Tag)), ("analytic", StyleSel::Block(Kind::Analytic)), ("undertag", StyleSel::Block(Kind::Undertag)),
        ("cite_mark", StyleSel::Mark(Evidence::Cite)), ("underline_mark", StyleSel::Mark(Evidence::Underline)), ("emphasis_mark", StyleSel::Mark(Evidence::Emphasis)),
    ] {
        styles.push(json!({ "name": name, "scope": null, "m": r(style_matches(&doc, sel, None)) }));
        styles.push(json!({ "name": name, "scope": [3, 4, 9, 6], "m": r(style_matches(&doc, sel, Some(scope))) }));
    }
    println!("{}", json!({ "cases": cases, "styles": styles }));
}
