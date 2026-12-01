//! Fixtures for checking the cleanup tools and spellcheck against the TS:
//! `cargo run -p cardmirror-core --example cleanup_tools -- DIR CORPUS.txt`
//! writes `in.cmir`, one `<scenario>.cmir` per command, and `words.json`
//! (URLs, link-href guesses, misspellings and repair matches for each line
//! of the corpus).
use cardmirror_core::cleanup::{self, GapClass};
use cardmirror_core::*;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("output folder"));
    let corpus = std::fs::read_to_string(args.next().expect("corpus")).unwrap();
    let ul = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), ..Default::default() });
    let em = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Emphasis), ..Default::default() });
    let hl = |t: &str, c: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), highlight: Some(c.into()), ..Default::default() });
    let small = |t: &str| Run::new(t, Marks { size: Some(16), ..Default::default() });
    let cite = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() });
    let doc = Doc::new(vec![
        Para::text_para(Kind::Block, "Block"),
        Para::text_para(Kind::Analytic, "Bare analytic"),
        Para::text_para(Kind::Normal, "analytic body"),
        Para::text_para(Kind::Analytic, "Cited analytic"),
        Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" quals")]),
        Para::text_para(Kind::Tag, "Tag one"),
        Para::text_para(Kind::Undertag, "existing undertag"),
        Para::new(Kind::Normal, vec![hl("one", "cyan"), small(", "), hl("two", "cyan"), Run::plain(" "), hl("three", "yellow"), small(" and "), em("four"), Run::plain(" "), ul("five"), Run::plain(". "), em("six"), Run::plain("; "), em("seven")]),
        Para::new(Kind::Normal, vec![ul("alpha"), Run::plain(" beta "), ul("gamma"), Run::plain(" delta. Epsilon "), em("zeta"), Run::plain(" eta")]),
        Para::text_para(Kind::Normal, "Links: www.example.com, (see https://x.org/a) and https://en.wikipedia.org/wiki/Foo_(bar)."),
    ]);
    let write = |name: &str, d: &Doc| std::fs::write(dir.join(format!("{name}.cmir")), serialize_native(d, "test")).unwrap();
    write("in", &doc);
    let pt = |m: &Marks| m.size.map(|hp| hp as f32 / 2.0).unwrap_or(if m.evidence == Some(Evidence::Cite) { 13.0 } else { 11.0 });
    let run = |name: &str, f: &dyn Fn(&mut Doc)| {
        let mut d = doc.clone();
        f(&mut d);
        write(name, &d);
    };
    run("fixgaps", &|d| {
        d.fix_formatting_gaps(Pos::new(0, 0), Pos::new(0, 0), GapClass::Both, &pt);
    });
    run("fixgaps_ws", &|d| {
        d.fix_formatting_gaps(Pos::new(0, 0), Pos::new(0, 0), GapClass::Whitespace, &pt);
    });
    run("a2t", &|d| {
        d.analytics_to_tags(Pos::new(0, 0), Pos::new(0, 0), false);
    });
    run("a2t_cited", &|d| {
        d.analytics_to_tags(Pos::new(0, 0), Pos::new(0, 0), true);
    });
    run("undertag", &|d| {
        d.extract_undertag(Pos::new(8, 6), Pos::new(8, 16), false);
    });
    run("linkurls", &|d| {
        d.link_urls(Pos::new(0, 0), Pos::new(0, 0));
    });
    // Format commands followed by the automatic bridge, as the editor runs them.
    let apply = |d: &mut Doc, a: Pos, b: Pos, named: bool, f: &dyn Fn(&mut Marks)| {
        d.apply_marks(a, b, f);
        let (a, b) = colors::trim_trailing(d, a, b);
        d.bridge_gaps(&[(a, b)], named, GapClass::Both, None);
    };
    run("ul_beta", &|d| apply(d, Pos::new(8, 6), Pos::new(8, 10), true, &|m| m.evidence = Some(Evidence::Underline)));
    run("ul_beta_space", &|d| apply(d, Pos::new(8, 6), Pos::new(8, 11), true, &|m| m.evidence = Some(Evidence::Underline)));
    run("em_eta", &|d| apply(d, Pos::new(8, 37), Pos::new(8, 40), true, &|m| m.evidence = Some(Evidence::Emphasis)));
    run("hl_two_three", &|d| apply(d, Pos::new(7, 5), Pos::new(7, 14), false, &|m| m.highlight = Some("yellow".into())));
    run("ul_delta_period", &|d| apply(d, Pos::new(8, 17), Pos::new(8, 23), true, &|m| m.evidence = Some(Evidence::Underline)));
    // Per-line results for the corpus.
    let mut sp = spell::Speller::new(&[]);
    let mut lines = Vec::new();
    for line in corpus.lines() {
        let p = Para::text_para(Kind::Normal, line);
        let mut check = |w: &str| sp.is_correct(w);
        let miss: Vec<(usize, usize)> = spell::misspelled(&p, &mut check, true);
        let urls: Vec<(usize, usize, String)> = cleanup::find_urls(line);
        let href = cleanup::detect_link_href(line.split_whitespace().next().unwrap_or(""));
        let d = Doc::new(vec![Para::text_para(Kind::Tag, "T"), p.clone()]);
        let q: String = line.chars().skip(4).take(3).collect();
        let reps = cleanup::repair_matches(&d, 0, &q);
        let sub = |a: usize, b: usize| -> String { line.chars().skip(a).take(b - a).collect() };
        let miss: Vec<String> = miss.iter().map(|&(a, b)| sub(a, b)).collect();
        let urls: Vec<(String, String)> = urls.iter().map(|(a, b, h)| (sub(*a, *b), h.clone())).collect();
        let reps: Vec<String> = reps.iter().map(|r| sub(r.1, r.2)).collect();
        lines.push(serde_json::json!({ "line": line, "miss": miss, "urls": urls, "href": href, "q": q, "reps": reps }));
    }
    std::fs::write(dir.join("words.json"), serde_json::to_string(&lines).unwrap()).unwrap();
}
