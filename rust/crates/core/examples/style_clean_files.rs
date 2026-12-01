//! Clean every `in-N.docx` in a folder with the Rust stylepox cleaner,
//! writing `rs-N.docx` (or `rs-N.err`). `manifest.json` (from the TS side)
//! gives each file's protected style names. Used to diff against the TS
//! `cleanDocumentBytes` on the same inputs.
use cardmirror_core::style_clean::{clean_document_bytes, CleanOptions};

fn main() {
    let dir = std::env::args().nth(1).expect("folder");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/manifest.json")).unwrap()).unwrap();
    for entry in manifest.as_array().unwrap() {
        let i = entry["i"].as_u64().unwrap();
        let prot: Vec<String> =
            entry["prot"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        let bytes = std::fs::read(format!("{dir}/in-{i}.docx")).unwrap();
        match clean_document_bytes(&bytes, CleanOptions { protected_style_names: prot, progress: None }) {
            Ok(out) => std::fs::write(format!("{dir}/rs-{i}.docx"), out).unwrap(),
            Err(e) => std::fs::write(format!("{dir}/rs-{i}.err"), e).unwrap(),
        }
    }
}
