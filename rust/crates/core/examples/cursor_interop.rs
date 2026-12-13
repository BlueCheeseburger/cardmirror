//! Presence-cursor interop with loro-prosemirror's cursor plugin.
//!
//! `cursor_interop make <dir>` writes `snap.bin` (a room), `cases.json`
//! (paragraph / offset pairs and where Rust locates its own cursor for
//! each) and `rust-store.bin` (an EphemeralStore with one entry per case,
//! keyed by its index, as `CursorEphemeralStore` writes them).
//! `cursor_interop check <dir>` reads `ts-store.bin` (the same cases made
//! by the TS plugin's `absolutePositionToCursor`) and prints where Rust
//! places each one.
use cardmirror_core::collab::*;
use cardmirror_core::*;

fn doc() -> Doc {
    let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
    let note = Note { endnote: false, content: vec![vec![NoteRun { text: "a note".into(), ..Default::default() }]] };
    Doc::new(vec![
        Para::text_para(Kind::Pocket, "1AC"),
        Para::text_para(Kind::Tag, "Warming \u{1F30D} bad"),
        Para::new(Kind::Normal, vec![Run::new("Smith 24", cite)]),
        Para::new(Kind::Normal, vec![Run::plain("before"), Run::note(note, Marks::default()), Run::plain("after text")]),
        Para::text_para(Kind::Normal, ""),
        Para::text_para(Kind::Analytic, "An analytic"),
        Para::text_para(Kind::Normal, "after it"),
    ])
}

/// (paragraph, offset): starts, middles, ends, both sides of the note and
/// the emoji, the empty paragraph.
const CASES: &[(usize, usize)] = &[(0, 0), (0, 3), (1, 0), (1, 8), (1, 9), (1, 10), (1, 13), (2, 4), (3, 0), (3, 3), (3, 6), (3, 7), (3, 9), (3, 17), (4, 0), (5, 2), (6, 8)];

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&a[2]);
    let ldoc = loro::LoroDoc::new();
    config_text_style(&ldoc);
    if a[1] == "make" {
        update_doc(&ldoc, &pm_doc_json(&doc()));
        std::fs::write(dir.join("snap.bin"), ldoc.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        let ix = BlockIndex::build(&ldoc);
        let store = loro::awareness::EphemeralStore::new(60_000);
        let mut cases = Vec::new();
        for (i, &(p, o)) in CASES.iter().enumerate() {
            let c = ix.cursor_at(p, o);
            let located = c.as_ref().and_then(|c| ix.locate(&ldoc, c));
            store.set(&i.to_string(), presence_value(c.as_ref(), c.as_ref(), "Rust", "hsl(0, 70%, 45%)", true));
            cases.push(serde_json::json!({ "para": p, "offset": o, "rust": located.map(|(p, o)| [p, o]) }));
        }
        std::fs::write(dir.join("rust-store.bin"), store.encode_all()).unwrap();
        std::fs::write(dir.join("cases.json"), serde_json::to_string_pretty(&cases).unwrap()).unwrap();
        println!("{} cases", cases.len());
    } else {
        ldoc.import(&std::fs::read(dir.join("snap.bin")).unwrap()).unwrap();
        let ix = BlockIndex::build(&ldoc);
        let store = loro::awareness::EphemeralStore::new(60_000);
        store.apply(&std::fs::read(dir.join("ts-store.bin")).unwrap()).unwrap();
        let mut out = serde_json::Map::new();
        for (k, v) in store.get_all_states() {
            let (anchor, _, name, _) = read_presence(&v);
            let at = anchor.as_ref().and_then(|c| ix.locate(&ldoc, c));
            out.insert(k, serde_json::json!({ "at": at.map(|(p, o)| [p, o]), "name": name }));
        }
        println!("{}", serde_json::to_string(&out).unwrap());
    }
}
