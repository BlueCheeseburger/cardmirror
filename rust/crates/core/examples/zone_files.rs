//! Writes dir/source.cmir and dir/host.cmir (host links a source section),
//! then edits the source so the link shows "source changed".
use cardmirror_core::*;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut src = Doc::new(vec![
        Para::text_para(Kind::Block, "Warming impacts"),
        Para::text_para(Kind::Tag, "Warming causes extinction"),
        Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
        Para::text_para(Kind::Normal, "Original card text from the source file."),
        Para::text_para(Kind::Block, "Other block"),
    ]);
    let hid = src.paras[0].id.clone().unwrap();
    let mut host = Doc::new(vec![Para::text_para(Kind::Hat, "1AC"), Para::text_para(Kind::Normal, "Intro text before the linked copy."), Para::text_para(Kind::Normal, "")]);
    let sp = dir.join("source.cmir");
    host.insert_zone(Pos::new(2, 0), &src, &hid, "source.cmir", "doc", &sp.to_string_lossy(), "source.cmir", false, 1.0).unwrap();
    host.paras.push(Para::text_para(Kind::Normal, "Text after the linked copy."));
    std::fs::write(dir.join("host.cmir"), serialize_native(&host, "t")).unwrap();
    src.insert_text(Pos::new(3, 0), "UPDATED IN SOURCE: ", &Marks::default());
    std::fs::write(&sp, serialize_native(&src, "t")).unwrap();
}
