//! Prints a summary of a .docx or .cmir:
//! `cargo run -p cardmirror-core --example inspect -- file`
fn main() {
    let path = std::env::args().nth(1).expect("path");
    let bytes = std::fs::read(&path).unwrap();
    let doc = if path.ends_with(".cmir") {
        let f = cardmirror_core::parse_native(&bytes).unwrap();
        println!("skipped: {:?}", f.report.skipped);
        f.doc
    } else {
        let (doc, report) = cardmirror_core::import_docx(&bytes).unwrap();
        println!("report: {report:?}");
        doc
    };
    for p in doc.paras.iter().take(12) {
        let marks: Vec<String> = p
            .runs
            .iter()
            .filter(|r| !r.marks.is_plain())
            .take(2)
            .map(|r| {
                format!("{:?}{}", r.marks.evidence, r.marks.highlight.as_deref().map(|h| format!("+{h}")).unwrap_or_default())
            })
            .collect();
        println!("{:9} {:50.50} {}", p.kind.label(), p.text(), marks.join(" "));
    }
    println!("... {} paragraphs, {} words", doc.paras.len(), doc.word_count());
}
