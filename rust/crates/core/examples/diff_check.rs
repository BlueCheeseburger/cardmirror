//! Check the Rust Compare / Merge against TS results dumped to
//! `diff-cases.json` (line diffs with rows and word segments, and per
//! .docx pair the extracted lines and the merge plan).
use cardmirror_core::doc_diff::*;
use serde_json::{json, Value};

fn cell(c: &Cell) -> Vec<Value> {
    let ty = match c.ty {
        CellType::Equal => "equal",
        CellType::Add => "add",
        CellType::Remove => "remove",
        CellType::Blank => "blank",
    };
    let segs = c.segments.as_ref().map(|s| s.iter().map(|x| json!({"text": x.text, "changed": x.changed})).collect::<Vec<_>>());
    vec![json!(ty), json!(c.text), json!(segs)]
}

fn main() {
    let dir = std::env::args().nth(1).expect("folder");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/diff-cases.json")).unwrap()).unwrap();
    let (mut ok, mut bad) = (0, 0);
    for (n, c) in v["cases"].as_array().unwrap().iter().enumerate() {
        let a: Vec<&str> = c["a"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        let b: Vec<&str> = c["b"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        let d = diff_lines(&a, &b);
        let dj: Vec<Value> = d
            .iter()
            .map(|l| json!([match l.ty { LineType::Equal => "equal", LineType::Add => "add", LineType::Remove => "remove" }, l.text]))
            .collect();
        let rows: Vec<Value> = to_rows(&d).iter().map(|r| { let mut x = cell(&r.left); x.extend(cell(&r.right)); json!(x) }).collect();
        if json!(dj) == c["diff"] && json!(rows) == c["rows"] {
            ok += 1;
        } else {
            bad += 1;
            if bad < 3 {
                eprintln!("case {n} differs\nTS rows {}\nRS rows {}", c["rows"], json!(rows));
            }
        }
    }
    for d in v["docs"].as_array().unwrap() {
        let i = d["i"].as_u64().unwrap();
        let load = |k: u64| cardmirror_core::import_docx(&std::fs::read(format!("{dir}/in-{k}.docx")).unwrap()).unwrap().0;
        let (da, db) = (load(i), load(i + 1));
        let la: Vec<String> = extract_lines(&da).into_iter().map(|l| l.text).collect();
        let lb: Vec<String> = extract_lines(&db).into_iter().map(|l| l.text).collect();
        let plan = plan_merge(&da, &db);
        let mj: Vec<Value> = plan
            .items
            .iter()
            .map(|it| match it {
                MergeItem::Unit { unit, from } => json!(["unit", match from { From::Both => "both", From::A => "a", From::B => "b" }, unit.text]),
                MergeItem::Conflict { a, b, .. } => json!(["conflict", a.text, b.text]),
            })
            .collect();
        let mut fine = true;
        if json!(la) != d["la"] || json!(lb) != d["lb"] {
            fine = false;
            eprintln!("doc {i}: lines differ\nTS {}\nRS {}", d["la"], json!(la));
        } else if json!(mj) != d["merge"] {
            fine = false;
            eprintln!("doc {i}: merge differs\nTS {}\nRS {}", d["merge"], json!(mj));
        }
        if fine { ok += 1 } else { bad += 1 }
    }
    println!("{ok} match, {bad} differ");
}
