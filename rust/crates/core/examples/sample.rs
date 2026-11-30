//! Writes a sample debate file: `cargo run -p cardmirror-core --example sample -- out.docx`
use cardmirror_core::*;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "sample.docx".into());
    let ul = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), ..Default::default() });
    let hl = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), highlight: Some("cyan".into()), ..Default::default() });
    let em = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Emphasis), highlight: Some("cyan".into()), ..Default::default() });
    let cite = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() });
    let small = |t: &str| Run::new(t, Marks { size: Some(16), ..Default::default() });
    let mut paras = vec![
        Para::text_para(Kind::Pocket, "1AC"),
        Para::text_para(Kind::Hat, "Advantage One: Warming"),
        Para::text_para(Kind::Block, "Warming is real and anthropogenic"),
    ];
    let n: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    for i in 0..n {
        paras.push(Para::text_para(Kind::Tag, &format!("Warming causes extinction — tipping points are close ({})", i + 1)));
        paras.push(Para::new(Kind::Normal, vec![cite("Smith 24"), Run::plain(" (Jane Smith, Professor of Climate Science at MIT, \"Tipping Points,\" Nature, 3-14-2024, accessed 11-30-2026)")]));
        paras.push(Para::new(Kind::Normal, vec![
            small("Researchers have long debated the question. "),
            hl("Global temperatures are rising faster than models predicted"),
            small(", and the consequences for ecosystems "),
            ul("could be catastrophic"),
            small(". In particular, "),
            em("multiple tipping points"),
            small(" may be crossed "),
            hl("within the next decade"),
            small(", triggering cascading failures across food systems, ocean circulation, and polar ice sheets that no adaptation strategy can offset."),
        ]));
    }
    if let Ok(path) = std::env::var("SAMPLE_IMAGE") {
        let data = std::fs::read(&path).unwrap();
        let img = Image { data, content_type: "image/png".into(), width_emu: 600 * 9525, height_emu: 300 * 9525, alt: "chart".into() };
        paras.insert(6, Para::new(Kind::Normal, vec![Run::plain("Figure 1: "), Run::image(img, Marks::default()), Run::plain(" (source: NOAA)")]));
    }
    paras.push(Para::text_para(Kind::Analytic, "Extend this — they dropped the tipping point warrant"));
    let doc = Doc::new(paras);
    std::fs::write(&out, export_docx(&doc, &ExportOptions::default())).unwrap();
    std::fs::write(std::path::Path::new(&out).with_extension("cmir"), serialize_native(&doc, None, "sample")).unwrap();
    eprintln!("wrote {out}");
}
