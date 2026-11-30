//! Writes a small file with footnotes and an endnote.
use cardmirror_core::*;
fn main() {
    let out = std::env::args().nth(1).unwrap();
    let n = |t: &str| Run::note(Note::from_plain(false, t), Marks::default());
    let doc = Doc::new(vec![
        Para::text_para(Kind::Tag, "Footnotes render as numbers"),
        Para::new(Kind::Normal, vec![Run::plain("A claim with a source"), n("Smith, Climate Report, 2024, p. 12"), Run::plain(" and another"), n("Jones 2023"), Run::plain(" and an endnote"), Run::note(Note::from_plain(true, "End"), Marks::default()), Run::plain(".")]),
    ]);
    std::fs::write(out, export_docx(&doc, &ExportOptions::default())).unwrap();
}
