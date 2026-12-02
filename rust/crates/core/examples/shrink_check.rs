//! Differential check of Shrink to Size and Shrink All (`shrink.rs`)
//! against the desktop: `shrink_check doc.json ts.json` runs the cases the
//! tsx script ran and compares paragraph kinds, texts and run sizes / marks.
use cardmirror_core::*;
use serde_json::Value;

fn norm(ps: &[Para]) -> Vec<(String, String, Vec<(String, Option<u32>, Option<Evidence>, Option<String>, bool)>)> {
    ps.iter()
        .map(|p| {
            let mut q = p.clone();
            q.normalize();
            (format!("{:?}", q.kind), q.text(), q.runs.iter().map(|r| (r.text.clone(), r.marks.size, r.marks.evidence, r.marks.highlight.clone(), r.marks.underline_direct)).collect())
        })
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let ts: Value = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
    let base = Doc::new(native::paras_from_slice_json(&v["doc"]));
    let mut bad = 0;
    for c in ts["cases"].as_array().unwrap() {
        let p = |k: &str, i: usize| c[k][i].as_u64().unwrap() as usize;
        let (from, to) = (Pos::new(p("a", 0), p("a", 1)), Pos::new(p("b", 0), p("b", 1)));
        let (before, after) = (c["warn"]["before"].as_str().unwrap(), c["warn"]["after"].as_str().unwrap());
        let mut d = base.clone();
        let ok = d.shrink_to_size(from, to, before, after, c["size"].as_f64().unwrap() as f32);
        let want = c["doc"].as_object().map(|_| native::paras_from_slice_json(&c["doc"]));
        match (&want, ok) {
            (None, false) => println!("case {from:?}: both no-op"),
            (Some(w), true) if norm(w) == norm(&d.paras) => println!("case {from:?}: same"),
            _ => {
                bad += 1;
                println!("case {from:?}: DIFFERENT ok={ok}");
                if let Some(w) = &want {
                    for (x, y) in norm(w).iter().zip(norm(&d.paras).iter()) {
                        if x != y {
                            println!("  ts   {x:?}\n  rust {y:?}");
                            break;
                        }
                    }
                }
            }
        }
        if ok {
            // Again at 6 pt, the caret where the first run left it (the range start).
            let start = from.min(to);
            let mut e = d.clone();
            e.shrink_to_size(start, start, before, after, 6.0);
            let w = native::paras_from_slice_json(&c["again"]);
            if norm(&w) == norm(&e.paras) {
                println!("  again: same");
            } else {
                bad += 1;
                println!("  again: DIFFERENT");
            }
        }
    }
    let mut d = base.clone();
    d.shrink_all(Pos::new(0, 0), Pos::new(0, 0), 11.0, Some(&shrink::compile_protections(&[])));
    let w = native::paras_from_slice_json(&ts["all"]);
    if norm(&w) == norm(&d.paras) {
        println!("shrink all: same");
    } else {
        bad += 1;
        println!("shrink all: DIFFERENT");
    }
    for c in ts["cond"].as_array().unwrap() {
        let p = |k: &str, i: usize| c[k][i].as_u64().unwrap() as usize;
        let (from, to) = (Pos::new(p("a", 0), p("a", 1)), Pos::new(p("b", 0), p("b", 1)));
        let mode = match c["mode"].as_str().unwrap() {
            "strict" => condense::HeadingMode::Strict,
            "demolish" => condense::HeadingMode::Demolish,
            _ => condense::HeadingMode::Respect,
        };
        let mut d = base.clone();
        let ok = d.condense_merge_mode(from, to, c["pil"].as_bool().unwrap(), mode);
        let want = c["doc"].as_object().map(|_| native::paras_from_slice_json(&c["doc"]));
        let same = match (&want, ok) {
            (None, false) => true,
            (Some(w), true) => {
                // Card numbering compared too (Demolish drops it).
                norm(w) == norm(&d.paras) && w.iter().map(|p| p.num_role).eq(d.paras.iter().map(|p| p.num_role))
            }
            _ => false,
        };
        if !same {
            bad += 1;
            println!("condense {} pil={} {from:?}-{to:?}: DIFFERENT ok={ok} want={}", c["mode"], c["pil"], want.is_some());
            if let Some(w) = &want {
                for (k, (x, y)) in norm(w).iter().zip(norm(&d.paras).iter()).enumerate() {
                    if x != y {
                        println!("  para {k}\n  ts   {:?}\n  rust {:?}", (&x.0, &x.1), (&y.0, &y.1));
                        break;
                    }
                }
                if w.len() != d.paras.len() {
                    println!("  lengths ts {} rust {}", w.len(), d.paras.len());
                }
            }
        }
    }
    println!("{} condense cases", ts["cond"].as_array().unwrap().len());
    println!("{bad} different");
}
