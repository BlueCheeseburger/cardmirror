//! Times import / export / .cmir on a large generated file.
use cardmirror_core::*;
use std::time::Instant;

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(5000);
    let ul = |t: &str| Run::new(t, Marks { evidence: Some(Evidence::Underline), highlight: Some("cyan".into()), ..Default::default() });
    let small = |t: &str| Run::new(t, Marks { size: Some(16), ..Default::default() });
    let mut paras = vec![Para::text_para(Kind::Pocket, "Big file")];
    for i in 0..n {
        paras.push(Para::text_para(Kind::Tag, &format!("Card {i} tag text that is moderately long")));
        paras.push(Para::new(Kind::Normal, vec![Run::new("Author 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() }), Run::plain(" qualifications and a long citation string here")]));
        let mut runs = Vec::new();
        for k in 0..12 {
            runs.push(small("some unread filler words in between the read parts "));
            runs.push(ul(&format!("the underlined highlighted part {k} ")));
        }
        paras.push(Para::new(Kind::Normal, runs));
    }
    let doc = Doc::new(paras);
    let t = Instant::now();
    let bytes = export_docx(&doc, &ExportOptions::default());
    let te = t.elapsed();
    let t = Instant::now();
    let (back, _) = import_docx(&bytes).unwrap();
    let ti = t.elapsed();
    let t = Instant::now();
    let c = serialize_native(&back, None, "bench");
    let tc = t.elapsed();
    let t = Instant::now();
    let _ = parse_native(&c).unwrap();
    let tp = t.elapsed();
    let t = Instant::now();
    let j = cardmirror_core::native::doc_json(&back);
    let tj = t.elapsed();
    let t = Instant::now();
    let st = serde_json::to_string(&j).unwrap();
    println!("doc_json {tj:?}, to_string {:?} ({} MB)", t.elapsed(), st.len() / 1_000_000);
    {
        use std::io::Read;
        let t = Instant::now();
        let mut s = String::new();
        flate2::read::GzDecoder::new(&c[..]).read_to_string(&mut s).unwrap();
        let tg = t.elapsed();
        let t = Instant::now();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        println!("gunzip {tg:?}, json->Value {:?} ({} top keys)", t.elapsed(), v.as_object().unwrap().len());
    }
    println!("{} cards, {} paragraphs, docx {} KB, cmir {} KB", n, back.paras.len(), bytes.len() / 1024, c.len() / 1024);
    println!("export docx {te:?} | import docx {ti:?} | write cmir {tc:?} | read cmir {tp:?}");
}
