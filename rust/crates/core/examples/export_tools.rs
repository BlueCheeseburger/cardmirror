//! Fixtures for checking the preset copies against the TS
//! (`transformForExport`, `applyNumberingExport`):
//! `cargo run -p cardmirror-core --example export_tools -- DIR`
use cardmirror_core::export::{self, Numbers};
use cardmirror_core::*;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output folder"));
    let hl = |t: &str| Run::new(t, Marks { highlight: Some("cyan".into()), ..Default::default() });
    let cite = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() });
    let bold = |t: &str| Run::new(t, Marks { bold: true, ..Default::default() });
    let red = |t: &str| Run::new(t, Marks { color: Some("FF0000".into()), ..Default::default() });
    let mut paras = vec![
        Para::text_para(Kind::Pocket, "1AC"),
        Para::text_para(Kind::Normal, "loose intro"),
        Para::text_para(Kind::Hat, "Adv 1"),
        Para::text_para(Kind::Block, "Block A"),
        Para::text_para(Kind::Tag, "Tag one"),
        Para::text_para(Kind::Undertag, "an undertag"),
        Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" professor "), hl("cite highlight")]),
        Para::new(Kind::Normal, vec![Run::plain("plain "), hl("read this"), Run::plain(" not that"), hl("joined")]),
        Para::new(Kind::Normal, vec![hl("second body"), red("Marked 7:32")]),
        Para::text_para(Kind::Analytic, "An analytic"),
        Para::new(Kind::Normal, vec![hl("analytic body")]),
        Para::text_para(Kind::Tag, "Tag two"),
        Para::new(Kind::Normal, vec![bold("Jones 2023"), Run::plain(" bold cite")]),
        Para::new(Kind::Normal, vec![hl("body two")]),
        Para::text_para(Kind::Block, "Block B"),
        Para::text_para(Kind::Tag, "Tag three"),
        Para::new(Kind::Normal, vec![hl("x"), red("Marked at 1:05")]),
        Para::text_para(Kind::Hat, "Adv 2"),
        Para::text_para(Kind::Block, "Block C"),
        Para::text_para(Kind::Tag, "Tag four"),
        Para::new(Kind::Normal, vec![hl("y")]),
    ];
    for (i, role) in [(4, NumRole::Number), (11, NumRole::Number), (15, NumRole::Sub), (19, NumRole::Number), (9, NumRole::Number)] {
        paras[i].num_role = role;
    }
    paras[11].starred = true;
    paras[17].starred = true;
    let doc = Doc::new(paras);
    let write = |name: &str, d: &Doc| std::fs::write(dir.join(format!("{name}.cmir")), serialize_native(d, "test")).unwrap();
    write("in", &doc);
    std::fs::write(dir.join("in.docx"), export_docx(&doc, &ExportOptions::default())).unwrap();
    let glyph = |l: &NumLabel| format!("{}.", l.text());
    let frozen = export::apply_numbering(&doc, Numbers::Freeze, &glyph);
    write("send", &export::send_doc(&frozen, false, false, false));
    write("read", &export::read_doc(&doc, true));
    write("marked", &export::marked_doc(&frozen));
    write("starred", &export::starred_doc(&frozen));
    write("removed", &export::send_doc(&export::apply_numbering(&doc, Numbers::Remove, &glyph), true, true, true));
    let back = import_docx(&std::fs::read(dir.join("in.docx")).unwrap()).unwrap().0;
    println!("stars after docx round trip: {:?}", back.paras.iter().filter(|p| p.starred).map(|p| p.text()).collect::<Vec<_>>());
    println!("marked {} starred {}", export::count_marked(&doc), export::count_starred(&doc));
}
