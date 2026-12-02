//! Differential check of flashcard anchors, the scheduler and the store
//! (`learn.rs`) against the desktop: `learn_check doc.json [ts-store.json]`
//! (a `clipboard_check` output). Prints anchors built for several ranges
//! with their resolution, a graded schedule sequence and a store blob; with
//! a store written by the desktop, also what Rust reads from it.
use cardmirror_core::learn::*;
use cardmirror_core::*;
use serde_json::{json, Value};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let doc = Doc::new(native::paras_from_slice_json(&v["doc"]));
    let flat = flatten(&doc);
    let ranges = [((3, 0), (3, 7)), ((5, 3), (5, 40)), ((5, 14), (5, 24)), ((4, 2), (6, 4)), ((0, 0), (12, 5)), ((9, 3), (9, 9)), ((12, 0), (12, 4))];
    let anchors: Vec<Value> = ranges
        .iter()
        .map(|&((p1, o1), (p2, o2))| {
            let an = build_anchor(&flat, Pos::new(p1, o1), Pos::new(p2, o2));
            let r = resolve(&flat, &an).map(|(x, y, amb)| json!([x.para, x.offset, y.para, y.offset, amb]));
            json!({ "range": [p1, o1, p2, o2], "anchor": an, "resolved": r })
        })
        .collect();
    let mut s = new_schedule("c", "2026-12-30");
    let mut seq = Vec::new();
    for (g, today) in [(Grade::Remembered, "2026-12-30"), (Grade::Remembered, "2026-12-31"), (Grade::Remembered, "2027-01-04"), (Grade::Forgot, "2027-01-20"), (Grade::Remembered, "2027-01-21"), (Grade::Remembered, "2027-01-22")] {
        s = grade_card(&s, g, today, "2026-12-30T10:00:00.000Z", 0.5).0;
        seq.push(serde_json::to_value(&s).unwrap());
    }
    let mut st = LearnStore::default();
    st.upsert_card(CardDef { id: "card-1".into(), ty: CardType::Qa, front: "Q?".into(), back: "A.".into() }, "2026-12-01");
    st.upsert_card(CardDef { id: "card-2".into(), ty: CardType::Cloze, front: "The {{answer}} here".into(), back: String::new() }, "2026-12-02");
    st.set_anchor("card-1", "doc-1", Some(build_anchor(&flat, Pos::new(5, 3), Pos::new(5, 40))));
    st.register_doc("doc-1", Some("/tmp/x.cmir"), "x.cmir", Some("cmir"));
    st.grade("card-1", Grade::Remembered, "2026-12-03", "2026-12-03T09:00:00.000Z", 0.5);
    let mut out = json!({ "anchors": anchors, "seq": seq, "store": st.to_json(), "queue": st.queue(&Scope::All, "2026-12-05"), "due": st.due_count(&Scope::File("doc-1".into()), "2026-12-05") });
    if let Some(p) = a.get(2) {
        let ts = LearnStore::from_json(&std::fs::read_to_string(p).unwrap()).unwrap();
        out["fromTs"] = json!({ "cards": ts.cards.len(), "queue": ts.queue(&Scope::All, "2026-12-05"), "notes": ts.notes.len(), "anchor": ts.anchors.first().map(|a| a.anchor.clone()) });
    }
    println!("{out}");
}
