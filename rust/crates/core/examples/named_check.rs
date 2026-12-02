//! Differential check of the named-style commands (`named.rs`) against the
//! desktop app: `named_check <scenarios.json>` prints each scenario's runs in
//! the same simplified form a tsx script prints from `ribbon-commands.ts`.
use cardmirror_core::named::AcronymMark;
use cardmirror_core::*;
use serde_json::{json, Value};

fn marks(m: &Value) -> Marks {
    Marks {
        bold: m["bold"].as_bool().unwrap_or(false),
        italic: m["italic"].as_bool().unwrap_or(false),
        highlight: m["hl"].as_str().map(str::to_string),
        shading: m["sh"].as_str().map(str::to_string),
        evidence: match m["ev"].as_str() {
            Some("emphasis") => Some(Evidence::Emphasis),
            Some("underline") => Some(Evidence::Underline),
            _ => None,
        },
        ..Default::default()
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("scenarios.json");
    let sc: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut out = Vec::new();
    for s in &sc {
        let paras = s["paras"].as_array().unwrap().iter().map(|p| {
            let kind = if p["kind"] == "tag" { Kind::Tag } else { Kind::Normal };
            Para::new(kind, p["runs"].as_array().unwrap().iter().map(|r| Run::new(r[0].as_str().unwrap(), marks(&r[1]))).collect())
        });
        let mut d = Doc::new(paras.collect());
        let pos = |v: &Value, i: usize| Pos::new(v[i].as_u64().unwrap() as usize, v[i + 1].as_u64().unwrap() as usize);
        // The editor's operating range: a trimmed selection, else the word.
        let (raw_a, raw_b) = match &s["sel"] {
            Value::Array(_) => (pos(&s["sel"], 0), pos(&s["sel"], 2)),
            _ => (pos(&s["caret"], 0), pos(&s["caret"], 0)),
        };
        let uo = s["uo"].as_bool().unwrap_or(false);
        for c in s["cmds"].as_array().unwrap() {
            let full = c.as_str().unwrap();
            let (c, arg) = full.split_once(':').unwrap_or((full, ""));
            let range = if raw_a == raw_b { d.word_range(raw_a) } else { Some(d.formatting_range(raw_a, raw_b)) };
            match (c, range) {
                ("applyEmphasis", Some((a, b))) => {
                    d.apply_body_mark(a, b, Evidence::Emphasis, None);
                }
                ("applyCite", Some((a, b))) => {
                    d.apply_body_mark(a, b, Evidence::Cite, None);
                }
                ("applyEmphasisAndShading", Some((a, b))) => {
                    d.apply_body_mark(a, b, Evidence::Emphasis, Some(Some("FFFF00")));
                }
                ("applyUnderline", Some((a, b))) => {
                    d.apply_underline(a, b, true);
                }
                ("removeEmphasis", _) if raw_a != raw_b => {
                    let (a, b) = d.formatting_range(raw_a, raw_b);
                    d.remove_emphasis(a, b);
                }
                ("applyHighlight", _) | ("applyShading", _) if raw_a != raw_b => {
                    let (a, b) = d.formatting_range(raw_a, raw_b);
                    d.apply_paint(a, b, c == "applyShading", Some(arg), uo);
                }
                ("emphasizeAcronym", _) => {
                    d.mark_acronym(raw_a, raw_b, &AcronymMark::Emphasis, &[]);
                }
                ("underlineAcronym", _) => {
                    d.mark_acronym(raw_a, raw_b, &AcronymMark::Underline, &[]);
                }
                ("highlightAcronym", _) => {
                    d.mark_acronym(raw_a, raw_b, &AcronymMark::Highlight(Some("cyan".into())), &[]);
                }
                _ => {}
            }
        }
        let ps: Vec<Value> = d
            .paras
            .iter()
            .map(|p| {
                let mut runs: Vec<(String, String)> = Vec::new();
                for r in &p.runs {
                    let m = &r.marks;
                    let mut f = Vec::new();
                    match m.evidence {
                        Some(Evidence::Cite) => f.push("cite".to_string()),
                        Some(Evidence::Underline) => f.push("underline".into()),
                        Some(Evidence::Emphasis) => f.push("emphasis".into()),
                        None => {}
                    }
                    if m.underline_direct {
                        f.push("udirect".into());
                    }
                    if m.bold {
                        f.push("bold".into());
                    }
                    if m.italic {
                        f.push("italic".into());
                    }
                    if let Some(h) = &m.highlight {
                        f.push(format!("hl={h}"));
                    }
                    if let Some(h) = &m.shading {
                        f.push(format!("sh={h}"));
                    }
                    let key = f.join(",");
                    match runs.last_mut() {
                        Some(last) if last.1 == key => last.0.push_str(&r.text),
                        _ => runs.push((r.text.clone(), key)),
                    }
                }
                json!(runs)
            })
            .collect();
        out.push(json!({ "name": s["name"], "paras": ps }));
    }
    println!("{}", serde_json::to_string(&out).unwrap());
}
