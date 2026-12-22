use cardmirror_core::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let mut d = if a[1].ends_with("docx") { docx_import::import_docx(&b).unwrap().0 } else { native::parse_native(&b).unwrap().doc };
    if a.len() > 3 {
        // Type in one cell, as the editor does.
        let i = d.paras.iter().position(|p| p.grid.is_some()).unwrap();
        let mut g = d.paras[i].table_grid().unwrap();
        g.text[1][1] = g.text[1][1].replace("urgent", "very urgent");
        d.paras[i].set_table_grid(g);
    }
    let out = if a[2].ends_with("docx") { docx_export::export_docx(&d, &Default::default()) } else { native::serialize_native(&d, "0") };
    std::fs::write(&a[2], out).unwrap();
}
