//! Fixtures for checking the citation and color tools against the TS
//! commands: writes `in.cmir` and one `<scenario>.cmir` per command into
//! the given folder. `cargo run -p cardmirror-core --example cite_tools -- DIR`
use cardmirror_core::cites::{self, RefOptions};
use cardmirror_core::*;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let cite = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() });
    let hl = |t: &str, c: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), highlight: Some(c.into()), ..Default::default() });
    let sh = |t: &str, c: &str| Run::new(t, Marks { shading: Some(c.into()), ..Default::default() });
    let doc = Doc::new(vec![
        Para::text_para(Kind::Block, "Block"),
        Para::new(Kind::Normal, vec![cite("Loose 20"), Run::plain(" loose quals")]),
        Para::text_para(Kind::Tag, "Tag one"),
        Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" (Jane Smith, “Tipping Points…”)")]),
        Para::new(Kind::Normal, vec![hl("first", "cyan"), Run::plain(" body "), hl("words", "yellow"), Run::plain(" "), sh("shaded", "FA8072")]),
        Para::text_para(Kind::Tag, "Tag two"),
        Para::text_para(Kind::Normal, "second body"),
        Para::text_para(Kind::Tag, "Tag three"),
        Para::new(Kind::Normal, vec![cite("Jones 23"), Run::plain(" a")]),
        Para::new(Kind::Normal, vec![cite("Jones 23b"), Run::plain(" b")]),
        Para::new(Kind::Normal, vec![hl("third", "green"), Run::plain(" body")]),
        Para::text_para(Kind::Tag, "Tag four"),
        Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" (Jane Smith, \"Tipping Points...\")")]),
        Para::text_para(Kind::Normal, "x"),
    ]);
    let write = |name: &str, d: &Doc| std::fs::write(dir.join(format!("{name}.cmir")), serialize_native(d, "test")).unwrap();
    write("in", &doc);
    let run = |name: &str, f: &dyn Fn(&mut Doc)| {
        let mut d = doc.clone();
        f(&mut d);
        write(name, &d);
    };
    run("prevcite_mid", &|d| {
        d.copy_previous_cite(Pos::new(6, 3), true);
    });
    run("prevcite_start", &|d| {
        d.copy_previous_cite(Pos::new(6, 0), true);
    });
    run("prevcite_group", &|d| {
        d.copy_previous_cite(Pos::new(13, 1), false);
    });
    run("prevcite_loose", &|d| {
        d.copy_previous_cite(Pos::new(3, 0), true);
    });
    run("extract", &|d| {
        d.extract_card(Pos::new(10, 0), Pos::new(10, 7));
    });
    run("lock_card", &|d| {
        d.lock_highlighting(Pos::new(4, 2), Pos::new(4, 2));
    });
    run("uni_except", &|d| {
        d.standardize_highlight(Pos::new(0, 0), Pos::new(0, 0), Some("magenta"), Some("yellow"));
    });
    run("h2s", &|d| {
        d.highlight_to_shading(Pos::new(4, 0), Pos::new(4, 20));
    });
    run("s2h", &|d| {
        d.shading_to_highlight(Pos::new(4, 0), Pos::new(4, 20));
    });
    let r = cites::reference_paras(&doc, Pos::new(4, 1), Pos::new(4, 3), &|_, _| 11.0, &RefOptions::default()).unwrap();
    write("reference", &Doc::new(r));
    let q = cites::cite_query(&doc, Pos::new(3, 2), Pos::new(3, 2)).unwrap();
    write("match_whole", &Doc::new(cites::cards_with_matching_cite(&doc, &q)));
    let q = cites::cite_query(&doc, Pos::new(8, 0), Pos::new(8, 5)).unwrap();
    write("match_part", &Doc::new(cites::cards_with_matching_cite(&doc, &q)));
}
