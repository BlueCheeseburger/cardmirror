//! Loro interop with the TS binding: `loro_interop <in.snapshot> <out.update>`
//! imports a TS-made room, prints it, edits paragraph text, writes the update.
//! `loro_interop merge <snapshot> <ts.update>` imports and prints again.
use cardmirror_core::collab::*;
use cardmirror_core::*;
fn show(d: &Doc) {
    for p in &d.paras {
        let hl: Vec<String> = p.runs.iter().filter(|r| r.marks.highlight.is_some()).map(|r| r.text.clone()).collect();
        println!("  {:8} {:45.45} hl={:?} num={:?}", p.kind.label(), p.text(), hl, p.num_role);
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let ldoc = loro::LoroDoc::new();
    config_text_style(&ldoc);
    if a[1] == "merge" {
        ldoc.import(&std::fs::read(&a[2]).unwrap()).unwrap();
        ldoc.import(&std::fs::read(&a[3]).unwrap()).unwrap();
        ldoc.import(&std::fs::read(&a[4]).unwrap()).unwrap();
        println!("rust after merge:");
        show(&doc_from_pm_json(&read_doc(&ldoc).unwrap()));
        return;
    }
    ldoc.import(&std::fs::read(&a[1]).unwrap()).unwrap();
    let vv = ldoc.oplog_vv();
    let mut d = doc_from_pm_json(&read_doc(&ldoc).expect("seeded"));
    println!("rust read TS room:");
    show(&d);
    // Edit: prefix the last body paragraph, add a card at the end.
    let last = d.paras.len() - 1;
    d.insert_text(Pos::new(last, 0), "RUST EDIT ", &Marks::default());
    d.paras.push(Para::text_para(Kind::Tag, "Card added by Rust"));
    d.paras.push(Para::new(Kind::Normal, vec![Run::new("rust highlight", Marks { highlight: Some("green".into()), ..Default::default() })]));
    update_doc(&ldoc, &pm_doc_json(&d));
    std::fs::write(&a[2], ldoc.export(loro::ExportMode::updates(&vv)).unwrap()).unwrap();
}
