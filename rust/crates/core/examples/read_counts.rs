//! Prints read-aloud counts per paragraph and reading positions for a
//! `.cmir`, as JSON, for checking against the TS (`countReadAloudSplit`,
//! `posAtReadSeconds`): `cargo run -p cardmirror-core --example read_counts -- FILE.cmir`
use cardmirror_core::readtime::{para_counts, CountTable, Reader};
use cardmirror_core::*;

fn main() {
    let path = std::env::args().nth(1).expect("file.cmir");
    let doc = parse_native(&std::fs::read(&path).unwrap()).unwrap().doc;
    let per: Vec<(usize, usize)> = doc.paras.iter().map(|p| { let c = para_counts(p); (c.body, c.other) }).collect();
    let t = CountTable::new(&doc);
    let r = Reader { tag_wpm: Some(260.0), ..Reader::new("A", 200.0) };
    let total = readtime::read_seconds(t.whole(), &r, false).unwrap_or(0.0);
    let pos: Vec<(f64, usize, usize)> = (0..=10).map(|k| { let s = total * (k as f64 + 0.37) / 11.0; let p = t.pos_at_seconds(&doc, s, &r, false).unwrap(); (s, p.para, p.offset) }).collect();
    let cont: Vec<Option<(String, usize, usize)>> = (0..doc.paras.len()).map(|i| readtime::enclosing_container(&doc, Pos::new(i, 0)).map(|(l, a, b)| { let c = readtime::range_counts(&doc, a, b); (l.to_string(), c.body, c.other) })).collect();
    println!("{}", serde_json::json!({ "per": per, "pos": pos, "cont": cont }));
}
