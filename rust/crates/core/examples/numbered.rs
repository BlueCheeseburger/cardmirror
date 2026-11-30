//! Writes a file exercising card numbering (number, sub, skip, continue, restart).
use cardmirror_core::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let card = |role: NumRole, restart: bool, t: &str| {
        let mut p = Para::text_para(Kind::Tag, t);
        p.num_role = role;
        p.num_restart = restart;
        p
    };
    let mut cont = Para::text_para(Kind::Block, "continue block");
    cont.num_restart = false;
    let doc = Doc::new(vec![
        Para::text_para(Kind::Hat, "Hat"),
        card(NumRole::Number, false, "one"),
        card(NumRole::Sub, false, "one-a"),
        card(NumRole::None, false, "skipped"),
        card(NumRole::Number, false, "two"),
        cont,
        card(NumRole::Number, false, "three"),
        card(NumRole::Number, true, "restart one"),
        Para::text_para(Kind::Block, "restart block"),
        card(NumRole::Number, false, "one again"),
    ]);
    std::fs::write(&a[1], export_docx(&doc, &ExportOptions::default())).unwrap();
    std::fs::write(&a[2], serialize_native(&doc, "t")).unwrap();
}
