//! Writes a .cmir with a linked copy whose hashes Rust computed (for
//! cross-checking against the TS `contentHash` / `idIndependentHash`).
use cardmirror_core::native::{content_hash, shape_hash};
use cardmirror_core::*;
fn main() {
    let out = std::env::args().nth(1).unwrap();
    let m = |f: fn(&mut Marks)| { let mut x = Marks::default(); f(&mut x); x };
    let mut tag = Para::text_para(Kind::Tag, "Warming → extinction “quoted” é 🔥");
    tag.num_role = NumRole::Number;
    let img = Image { data: vec![1, 2, 3], content_type: "image/png".into(), width_emu: 9525, height_emu: 9525, alt: "a".into() };
    let mut zone_paras = vec![
        tag,
        Para::new(Kind::Normal, vec![Run::new("Smith 24", m(|m| m.evidence = Some(Evidence::Cite))), Run::plain(" quals")]),
        Para::new(Kind::Normal, vec![
            Run::new("small ", m(|m| m.size = Some(16))),
            Run::new("read", m(|m| { m.evidence = Some(Evidence::Underline); m.highlight = Some("cyan".into()); })),
            Run::new(" emph", m(|m| m.evidence = Some(Evidence::Emphasis))),
            Run::new(" link", m(|m| m.link = Some("https://x.org".into()))),
            Run::note(Note::from_plain(false, "fn text"), Marks::default()),
            Run::image(img, Marks::default()),
            Run::new(" red", m(|m| { m.color = Some("C00000".into()); m.bold = true; m.font = Some("Arial".into()); })),
            Run::new(" commented", m(|m| m.comments = vec!["5".into()])),
        ]),
        Para::text_para(Kind::Block, "Inner block"),
        Para::text_para(Kind::Analytic, "An analytic"),
        Para::text_para(Kind::Undertag, "under"),
    ];
    zone_paras[2].indent = 720;
    zone_paras[2].spacing = vec![("w:after".into(), "0".into())];
    for p in &mut zone_paras { p.zone = Some(1); }
    let mut paras = vec![Para::text_para(Kind::Hat, "Host hat")];
    paras.extend(zone_paras.clone());
    paras.push(Para::text_para(Kind::Normal, "after"));
    let mut doc = Doc::new(paras);
    doc.zones = vec![Zone {
        id: 1,
        source_ref: "src.cmir".into(),
        source_ref_base: "doc".into(),
        source_heading_id: "h1".into(),
        source_content_hash: content_hash(&zone_paras),
        source_shape_hash: shape_hash(&zone_paras),
        last_refreshed: 1.0,
        source_label: "src › Heading".into(),
        ..Default::default()
    }];
    eprintln!("rust content {} shape {}", doc.zones[0].source_content_hash, doc.zones[0].source_shape_hash);
    std::fs::write(out, serialize_native(&doc, "t")).unwrap();
}
