//! Converts a .docx to .cmir: `to_cmir in.docx out.cmir`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (doc, _) = cardmirror_core::import_docx(&std::fs::read(&a[1]).unwrap()).unwrap();
    std::fs::write(&a[2], cardmirror_core::serialize_native(&doc, "convert")).unwrap();
}
