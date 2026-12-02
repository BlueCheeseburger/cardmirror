//! Differential check of the plugin API's extract and jump resolution
//! (`plugin_extract.rs`) against the desktop: `plugin_check doc.json`.
use cardmirror_core::plugin_extract::*;
use cardmirror_core::*;
use serde_json::{json, Value};

fn main() {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    let doc = Doc::new(native::paras_from_slice_json(&v["doc"]));
    let cases = [((5, 3), (5, 3)), ((3, 1), (3, 1)), ((0, 1), (0, 1)), ((2, 0), (9, 3)), ((4, 2), (6, 5)), ((10, 1), (10, 1)), ((11, 2), (12, 3)), ((1, 0), (1, 0))];
    let out: Vec<Value> = cases
        .iter()
        .map(|&((a, b), (c, d))| {
            let r = extract(&doc, Pos::new(a, b), Pos::new(c, d), "doc-1", "Title");
            let resolved: Vec<Value> = r
                .as_ref()
                .map(|items| items.iter().map(|i| json!(parse_token(i["source"].as_str().unwrap()).and_then(|s| resolve_source(&doc, &s)))).collect())
                .unwrap_or_default();
            json!({ "from": [a, b], "to": [c, d], "result": match r { Ok(items) => json!(items), Err(e) => json!(e) }, "resolved": resolved })
        })
        .collect();
    println!("{}", json!(out));
}
