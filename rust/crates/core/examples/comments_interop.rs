//! Comment-thread interop with collab-comments.ts:
//! `comments_interop write <snap>` writes two threads into a room;
//! `comments_interop read <snap>` prints the threads a room holds (JSON).
use cardmirror_core::collab::*;
use cardmirror_core::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let doc = loro::LoroDoc::new();
    if a[1] == "write" {
        let c = |id: &str, parent: Option<&str>, text: &str, resolved: bool| Comment { id: id.into(), author: "Rust".into(), initials: "R".into(), date: format!("2026-12-02T10:0{id}:00Z"), text: text.into(), kind: "human".into(), parent_id: parent.map(Into::into), resolved };
        let threads = vec![
            Thread { id: "7".into(), comments: vec![c("7", None, "Rust root", true), c("8", Some("7"), "Rust reply", false)] },
            Thread { id: "9".into(), comments: vec![c("9", None, "Second thread", false)] },
        ];
        write_thread_changes(&doc, &[], &threads);
        std::fs::write(&a[2], doc.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
    } else {
        doc.import(&std::fs::read(&a[2]).unwrap()).unwrap();
        println!("{}", serde_json::to_string(&read_threads(&doc)).unwrap());
    }
}
