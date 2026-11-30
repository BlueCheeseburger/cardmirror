//! Prints one line per paragraph: "<Kind>\t<text>" (for comparing with the TS importer).
fn main() {
    let path = std::env::args().nth(1).expect("path");
    let (doc, _) = cardmirror_core::import_docx(&std::fs::read(&path).unwrap()).unwrap();
    for p in &doc.paras {
        let t: String = p.text().chars().take(40).collect();
        println!("{}\t{}", p.kind.label(), t.replace('\u{FFFC}', ""));
    }
}
