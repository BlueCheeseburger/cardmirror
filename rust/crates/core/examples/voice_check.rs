//! Compares the voice vocabulary and dictation text with the desktop's,
//! from a JSON the TS wrote: `cargo run --example voice_check -- voice.json`.
use cardmirror_core::voice::*;
use serde_json::Value;

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}
fn opt(v: Option<&str>) -> Value {
    v.map_or(Value::Null, |x| Value::String(x.into()))
}

fn main() {
    let path = std::env::args().nth(1).expect("voice.json");
    let d: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut profile = Profile::new();
    profile.insert("glow".into(), vec!["glove".into()]);
    profile.insert("tag".into(), vec!["tad".into()]);
    let (mut ok, mut bad) = (0, 0);
    let mut check = |what: &str, got: Value, want: &Value| {
        if &got == want {
            ok += 1;
        } else {
            bad += 1;
            println!("DIFF {what}: got {got} want {want}");
        }
    };
    for c in d["norm"].as_array().unwrap() {
        check(&format!("norm {}", c[0]), Value::String(normalize(&s(&c[0]))), &c[1]);
    }
    for c in d["cmd"].as_array().unwrap() {
        check(&format!("cmd {}", c[0]), opt(match_command(&s(&c[0]), None)), &c[1]);
        check(&format!("cmd+profile {}", c[0]), opt(match_command(&s(&c[0]), Some(&profile))), &c[2]);
    }
    for c in d["phr"].as_array().unwrap() {
        check(&format!("sleep {}", c[0]), opt(match_phrase(&s(&c[0]), &SLEEP_PHRASES)), &c[1]);
        check(&format!("wake {}", c[0]), opt(match_phrase(&s(&c[0]), &WAKE_PHRASES)), &c[2]);
    }
    for c in d["dict"].as_array().unwrap() {
        check(&format!("dict {} / {}", c[0], c[1]), Value::String(transform_dictation(&s(&c[0]), &s(&c[1]))), &c[2]);
    }
    for c in d["split"].as_array().unwrap() {
        check(&format!("split {}", c[0]), serde_json::json!(split_breaks(&s(&c[0]))), &c[1]);
    }
    for c in d["cap"].as_array().unwrap() {
        check(&format!("cap {} / {}", c[0], c[1]), Value::String(capitalize_for_context(&s(&c[0]), &s(&c[1]))), &c[2]);
    }
    for c in d["learn"].as_array().unwrap() {
        let verb = VOICE_COMMANDS.into_iter().find(|v| *v == c[0].as_str().unwrap()).unwrap();
        let t: Vec<String> = c[1].as_array().unwrap().iter().map(s).collect();
        let (a, col) = learn_aliases(verb, &t, Some(&profile));
        let got = serde_json::json!({"aliases": a, "collisions": col.iter().map(|(t, w)| serde_json::json!({"transcript": t, "with": w})).collect::<Vec<_>>()});
        check(&format!("learn {verb}"), got, &c[2]);
    }
    println!("{ok} match, {bad} differ");
    if bad > 0 {
        std::process::exit(1);
    }
}
