//! Card cutter port (`src/editor/card-cutter-port.ts`).
//!
//! The cutting engine isn't part of CardMirror: it's a separate JavaScript
//! bundle (`cardcutter.global.js`) the user installs, which registers itself
//! through `window.__registerCardCutter(api)`. This module runs that same
//! bundle in an embedded QuickJS runtime on a worker thread, hands it the
//! card as plain text plus an LLM caller (Anthropic Messages API, like the
//! TS `makeLlm`), and turns the mark spans it returns into an edit.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use cardmirror_core::{Doc, Evidence, Kind, Pos};
use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime};
use serde::{Deserialize, Serialize};

/// What the engine sees (`PlainCard`).
#[derive(Clone, Debug, Serialize)]
pub struct PlainCard {
    pub id: String,
    pub doc: String,
    pub section: String,
    pub tag: String,
    pub cite: String,
    pub paras: Vec<String>,
}

/// A mark the engine returns or receives: layer `u` / `em` / `hl` over
/// `[start, end)` of body paragraph `p`, in JavaScript string units (UTF-16).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MarkSpan {
    pub layer: String,
    pub p: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutResult {
    pub spans: Vec<MarkSpan>,
    #[serde(default)]
    pub read_words: u32,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// The card at the cursor, as extracted for the engine.
#[derive(Clone, Debug)]
pub struct Focused {
    pub card: PlainCard,
    /// Document paragraph index of each body paragraph (parallel to `card.paras`).
    pub body: Vec<usize>,
    /// Existing body marks (so an underlined card only gets highlighted).
    pub existing: Vec<MarkSpan>,
    pub has_underline: bool,
    pub has_emphasis: bool,
    pub has_highlight: bool,
}

/// Extract the card around paragraph `at` (`extractCard`): tag, cite
/// paragraphs, and every other text paragraph as body.
pub fn focused_card(doc: &Doc, at: usize) -> Option<Focused> {
    let mut h = at.min(doc.paras.len().checked_sub(1)?);
    loop {
        match doc.paras[h].kind {
            Kind::Tag | Kind::Analytic => break,
            Kind::Normal | Kind::Undertag | Kind::Raw if h > 0 => h -= 1,
            _ => return None,
        }
    }
    let range = doc.card_range(h);
    let tag = doc.paras[h].text().trim().to_string();
    let mut cite = Vec::new();
    let mut paras = Vec::new();
    let mut body = Vec::new();
    let mut existing = Vec::new();
    for i in range.start + 1..range.end {
        let p = &doc.paras[i];
        if p.kind == Kind::Raw {
            continue;
        }
        if p.kind == Kind::Normal && p.has_cite() {
            cite.push(p.text());
            continue;
        }
        let k = paras.len();
        let mut off = 0usize; // UTF-16 units
        for r in &p.runs {
            let n = r.text.encode_utf16().count();
            let m = &r.marks;
            let mut add = |layer: &str| existing.push(MarkSpan { layer: layer.into(), p: k, start: off, end: off + n });
            if m.evidence == Some(Evidence::Underline) || m.underline_direct {
                add("u");
            } else if m.evidence == Some(Evidence::Emphasis) {
                add("em");
            }
            if m.is_highlighted() {
                add("hl");
            }
            off += n;
        }
        paras.push(p.text());
        body.push(i);
    }
    if paras.is_empty() {
        return None;
    }
    let has = |l: &str| existing.iter().any(|s| s.layer == l);
    let (has_underline, has_emphasis, has_highlight) = (has("u"), has("em"), has("hl"));
    Some(Focused {
        card: PlainCard { id: "live".into(), doc: String::new(), section: section_path(doc, h), tag, cite: cite.join("\n").trim().to_string(), paras },
        body,
        existing,
        has_underline,
        has_emphasis,
        has_highlight,
    })
}

/// Most of a designated section that ships as context.
const SECTION_EXCERPT_CHARS: usize = 4000;

/// The tags of the cards just before and just after the one starting at
/// paragraph `card`, within the same block (`docStructureAt`): any heading
/// stops the look.
pub fn near_tags(doc: &Doc, card: usize) -> Vec<String> {
    use cardmirror_core::Kind;
    let tag = |i: usize| doc.paras[i].text().trim().to_string();
    let mut out = Vec::new();
    let mut i = card;
    while i > 0 {
        i -= 1;
        match doc.paras[i].kind {
            Kind::Normal | Kind::Undertag | Kind::Raw => {}
            Kind::Tag | Kind::Analytic => {
                if !tag(i).is_empty() {
                    out.push(format!("previous tag: {}", tag(i)));
                }
                break;
            }
            _ => break,
        }
    }
    let mut j = card + 1;
    while j < doc.paras.len() {
        match doc.paras[j].kind {
            Kind::Normal | Kind::Undertag | Kind::Raw => j += 1,
            Kind::Tag | Kind::Analytic => {
                if !tag(j).is_empty() {
                    out.push(format!("next tag: {}", tag(j)));
                }
                break;
            }
            _ => break,
        }
    }
    out
}

/// What goes ahead of the card in every cut (`buildCutterContext`): the
/// file's guidance, the sections designated as context, where the card sits,
/// and its neighbours' tags.
pub fn build_context(doc: &Doc, card: usize, section: &str, notes: &[cardmirror_core::learn::Note]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(g) = notes.iter().find(|n| n.is_guidance()) {
        // The first user turn is the prose; every later one (and any AI turn) a bullet.
        let lines: Vec<String> = g
            .comments
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.text.trim().is_empty())
            .map(|(i, c)| if i == 0 && c.ai != Some(true) { c.text.trim().to_string() } else { format!("- {}", c.text.trim()) })
            .collect();
        if !lines.is_empty() {
            parts.push(format!("FILE GUIDANCE (how this file works):\n{}", lines.join("\n")));
        }
    }
    let sections: Vec<_> = notes.iter().filter(|n| n.is_section() && n.anchor.is_some()).collect();
    if !sections.is_empty() {
        let flat = cardmirror_core::learn::flatten(doc);
        let excerpts: Vec<String> = sections
            .iter()
            .filter_map(|n| {
                let text = cardmirror_core::learn::anchored_text(&flat, n.anchor.as_ref()?).trim().to_string();
                if text.is_empty() {
                    return None;
                }
                let label = n.comments.first().map(|c| c.text.trim()).filter(|l| !l.is_empty());
                let body: String = text.chars().take(SECTION_EXCERPT_CHARS).collect();
                Some(match label {
                    Some(l) => format!("[{l}]\n{body}"),
                    None => body,
                })
            })
            .collect();
        if !excerpts.is_empty() {
            parts.push(format!("DESIGNATED CONTEXT SECTIONS (from this file):\n{}", excerpts.join("\n---\n")));
        }
    }
    if !section.is_empty() {
        parts.push(format!("SECTION: {}", section.replace(" > ", " \u{203A} ")));
    }
    let near = near_tags(doc, card);
    if !near.is_empty() {
        parts.push(format!("NEARBY TAGS IN THIS BLOCK (the card may continue their story):\n  {}", near.join("\n  ")));
    }
    parts.join("\n\n")
}

/// "Pocket > Hat > Block" above the card.
fn section_path(doc: &Doc, card: usize) -> String {
    let mut parts: Vec<(u8, String)> = Vec::new();
    for p in &doc.paras[..card] {
        if let Some(l) = p.kind.outline_level().filter(|l| *l < 4) {
            parts.retain(|(pl, _)| *pl < l);
            parts.push((l, p.text().trim().to_string()));
        }
    }
    parts.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(" > ")
}

/// Highlight color: the document's convention if it uses exactly one,
/// else the ribbon's (`resolveHighlightColor`).
pub fn highlight_color(doc: &Doc, ribbon: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for p in &doc.paras {
        for r in &p.runs {
            if let Some(h) = r.marks.highlight.as_deref() {
                if !seen.contains(&h) {
                    seen.push(h);
                }
            }
        }
    }
    if seen.len() == 1 { seen[0].to_string() } else { ribbon.to_string() }
}

/// Apply engine spans to the card (`applyCutToCard`). `layers` limits which
/// layers are applied (None = all). Returns false if the card changed.
pub fn apply_spans(doc: &mut Doc, f: &Focused, spans: &[MarkSpan], layers: Option<&[&str]>, color: &str) -> bool {
    // The card must still be where it was, with the same body text.
    for (k, &i) in f.body.iter().enumerate() {
        if doc.paras.get(i).map(|p| p.text()) != Some(f.card.paras[k].clone()) {
            return false;
        }
    }
    for s in spans {
        if layers.is_some_and(|l| !l.contains(&s.layer.as_str())) {
            continue;
        }
        let Some(&i) = f.body.get(s.p) else { continue };
        let text = &f.card.paras[s.p];
        let (a, b) = (utf16_to_char(text, s.start), utf16_to_char(text, s.end));
        if b <= a {
            continue;
        }
        let (from, to) = (Pos::new(i, a), Pos::new(i, b));
        match s.layer.as_str() {
            "u" => doc.apply_marks(from, to, |m| {
                if m.evidence.is_none() {
                    m.evidence = Some(Evidence::Underline);
                }
            }),
            "em" => doc.apply_marks(from, to, |m| m.evidence = Some(Evidence::Emphasis)),
            "hl" => {
                let c = color.to_string();
                doc.apply_marks(from, to, |m| m.highlight = Some(c.clone()))
            }
            _ => {}
        }
    }
    true
}

pub fn utf16_to_char(s: &str, units: usize) -> usize {
    let mut u = 0;
    for (i, ch) in s.chars().enumerate() {
        if u >= units {
            return i;
        }
        u += ch.len_utf16();
    }
    s.chars().count()
}

pub type Llm = Arc<dyn Fn(&str, &str, &str) -> Result<String, String> + Send + Sync>;

/// Options passed through to the engine (`CutOptions`).
#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CutOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_words: Option<u32>,
    pub emphasis_style: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    pub model: String,
}

const PRELUDE: &str = r#"
globalThis.window = globalThis;
globalThis.self = globalThis;
globalThis.__cmEngine = null;
globalThis.__registerCardCutter = function (api) { globalThis.__cmEngine = api; };
(function () {
  var log = function () { __cmLog(Array.prototype.map.call(arguments, String).join(' ')); };
  globalThis.console = { log: log, info: log, warn: log, error: log, debug: log };
})();
// Timers run as microtasks: the engine is pure and only uses them to yield.
globalThis.setTimeout = function (fn) { var a = Array.prototype.slice.call(arguments, 2); Promise.resolve().then(function () { fn.apply(null, a); }); return 0; };
globalThis.clearTimeout = function () {};
globalThis.structuredClone = function (v) { return JSON.parse(JSON.stringify(v)); };
globalThis.crypto = globalThis.crypto || { randomUUID: function () { return __cmUuid(); } };
globalThis.__cmRun = function (method, cardJson, existingJson, optsJson) {
  var api = globalThis.__cmEngine;
  var card = JSON.parse(cardJson), opts = JSON.parse(optsJson);
  opts.onStage = function (s) { __cmStage(String(s)); };
  if (api.detectTerminalImpact) { try { opts.terminalImpact = !!api.detectTerminalImpact(card.tag); } catch (e) {} }
  var llm = function (system, user, model) {
    var r = __cmLlm(String(system), String(user), String(model || opts.model));
    if (r.slice(0, 4) === 'ERR:') return Promise.reject(new Error(r.slice(4)));
    return Promise.resolve(r.slice(3));
  };
  var p = method === 'highlightCard'
    ? api.highlightCard(card, JSON.parse(existingJson), opts, llm)
    : api.cutCard(card, opts, llm);
  return Promise.resolve(p).then(function (r) {
    return JSON.stringify({ spans: r.spans || [], readWords: r.readWords || 0, warnings: r.warnings || [] });
  });
};
"#;

/// Run the engine bundle on one card. Blocking: call from a worker thread.
pub fn run_engine(
    engine_src: &str,
    focused: &Focused,
    opts: &CutOptions,
    llm: Llm,
    stage: impl Fn(String) + Send + Sync + 'static,
) -> Result<CutResult, String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(1 << 30);
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    let stage = Arc::new(stage);
    ctx.with(|ctx| -> Result<CutResult, String> {
        let g = ctx.globals();
        let err = |e: rquickjs::Error| e.to_string();
        g.set("__cmLog", Function::new(ctx.clone(), |s: String| eprintln!("[cardcutter] {s}")).map_err(err)?).map_err(err)?;
        let st = stage.clone();
        g.set("__cmStage", Function::new(ctx.clone(), move |s: String| st(s)).map_err(err)?).map_err(err)?;
        g.set("__cmUuid", Function::new(ctx.clone(), cardmirror_core::new_heading_id).map_err(err)?).map_err(err)?;
        let l = llm.clone();
        g.set(
            "__cmLlm",
            Function::new(ctx.clone(), move |system: String, user: String, model: String| match l(&system, &user, &model) {
                Ok(t) => format!("OK:{t}"),
                Err(e) => format!("ERR:{e}"),
            })
            .map_err(err)?,
        )
        .map_err(err)?;
        ctx.eval::<(), _>(PRELUDE).catch(&ctx).map_err(|e| format!("engine prelude: {e}"))?;
        ctx.eval::<(), _>(engine_src.as_bytes().to_vec()).catch(&ctx).map_err(|e| format!("the engine file failed to load: {e}"))?;
        let has_engine: bool = ctx.eval("globalThis.__cmEngine !== null").map_err(err)?;
        if !has_engine {
            return Err("that file didn't register a card-cutter engine".into());
        }
        let run: Function = g.get("__cmRun").map_err(err)?;
        let method = if focused.has_underline { "highlightCard" } else { "cutCard" };
        let card = serde_json::to_string(&focused.card).map_err(|e| e.to_string())?;
        let existing = serde_json::to_string(&focused.existing).map_err(|e| e.to_string())?;
        let o = serde_json::to_string(opts).map_err(|e| e.to_string())?;
        let promise: Promise = run.call((method, card, existing, o)).catch(&ctx).map_err(|e| e.to_string())?;
        let out: String = promise.finish().catch(&ctx).map_err(|e| e.to_string())?;
        serde_json::from_str(&out).map_err(|e| format!("engine returned bad data: {e}"))
    })
}

/// LLM caller for the Anthropic Messages API (`makeLlm` + `callLlm`).
pub fn anthropic(api_key: String) -> Llm {
    let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).timeout(std::time::Duration::from_secs(300)).build();
    Arc::new(move |system: &str, user: &str, model: &str| {
        // No temperature (rejected by newer models); 16k tokens of headroom.
        let body = serde_json::json!({
            "model": model,
            "max_tokens": 16000,
            "system": system,
            "messages": [{ "role": "user", "content": user }],
        });
        let resp = agent
            .post("https://api.anthropic.com/v1/messages")
            .set("x-api-key", &api_key)
            .set("anthropic-version", "2023-06-01")
            .set("content-type", "application/json")
            .send_json(body);
        let v: serde_json::Value = match resp {
            Ok(r) => r.into_json().map_err(|e| e.to_string())?,
            Err(ureq::Error::Status(code, r)) => {
                let msg = r.into_json::<serde_json::Value>().ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_default();
                return Err(match code {
                    401 | 403 => format!("the API key was rejected ({code}) {msg}"),
                    429 => format!("rate limited (429) {msg}"),
                    _ => format!("the AI service returned {code} {msg}"),
                });
            }
            Err(e) => return Err(format!("couldn't reach the AI service: {e}")),
        };
        if v["stop_reason"] == "max_tokens" {
            return Err("truncated at max_tokens".into());
        }
        Ok(v["content"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<String>())
    })
}

/// The engine's LLM caller on whichever provider Settings → AI picks
/// (`makeLlm` goes through `callLlm`, so Anthropic, OpenRouter or Gemini).
pub fn via(cfg: cardmirror_core::llm::AiConfig) -> Llm {
    Arc::new(move |system: &str, user: &str, model: &str| {
        let req = cardmirror_core::llm::Request {
            model: Some(model.to_string()),
            system: Some(system.to_string()),
            messages: vec![cardmirror_core::llm::Message::user(user)],
            // 16k tokens of headroom; a cut reply must not be cut off.
            max_tokens: Some(16000),
            ..Default::default()
        };
        let r = crate::ai::call_blocking(&cfg, &req, None, None).map_err(|e| e.to_string())?;
        if r.stop_reason.as_deref() == Some("max_tokens") {
            return Err("truncated at max_tokens".into());
        }
        Ok(r.text)
    })
}

/// Stage names → status text (`STAGE_LABEL`).
pub fn stage_label(s: &str) -> &'static str {
    match s {
        "initial" => "making the first pass",
        "highlight" => "highlighting",
        "prune" => "pruning for redundancy",
        "skeletonize" => "skeletonizing",
        "budget" => "highlighting down",
        "add" => "adding highlighting",
        "tighten" => "tightening",
        "fluency" => "restoring connective words",
        _ => "working",
    }
}

/// Messages from a running cut to the UI.
pub enum CutEvent {
    Stage(u64, String),
    Done(u64, Result<CutResult, String>),
}

pub fn spawn_cut(
    job: u64,
    engine_src: String,
    focused: Focused,
    opts: CutOptions,
    llm: Llm,
    tx: Sender<CutEvent>,
    ctx: eframe::egui::Context,
) {
    std::thread::spawn(move || {
        let tx2 = tx.clone();
        let c2 = ctx.clone();
        let res = run_engine(&engine_src, &focused, &opts, llm, move |s| {
            let _ = tx2.send(CutEvent::Stage(job, s));
            c2.request_repaint();
        });
        let _ = tx.send(CutEvent::Done(job, res));
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cardmirror_core::{Marks, Para, Run};

    /// A stand-in engine with the real contract: registers itself, reports
    /// stages, calls the llm once, and underlines + highlights the word the
    /// llm names (offsets in JS string units).
    const FAKE_ENGINE: &str = r#"
      (function () {
        window.__registerCardCutter({
          version: 'test',
          detectTerminalImpact: function (tag) { return /extinction/i.test(tag); },
          cutCard: async function (card, opts, llm) {
            opts.onStage('initial');
            var word = await llm('sys', card.paras[0], opts.model);
            var i = card.paras[0].indexOf(word);
            opts.onStage('highlight');
            return { spans: [
              { layer: 'u', p: 0, start: i, end: i + word.length },
              { layer: 'hl', p: 0, start: i, end: i + word.length }
            ], readWords: 1, warnings: [opts.terminalImpact ? 'terminal' : 'not terminal'], raw: null, stats: null };
          },
          highlightCard: async function (card, seed, opts, llm) {
            return { spans: seed.filter(function (s) { return s.layer === 'u'; }).map(function (s) { return { layer: 'hl', p: s.p, start: s.start, end: s.end }; }), warnings: [] };
          }
        });
      })();
    "#;

    fn doc() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Block, "Block"),
            Para::text_para(Kind::Tag, "Warming causes extinction"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
            Para::text_para(Kind::Normal, "Emoji 🔥 then the key claim here"),
        ])
    }

    #[test]
    fn context_carries_guidance_designated_text_and_neighbours() {
        use cardmirror_core::learn::{build_anchor, flatten, LocalComment, Note};
        let mut d = doc();
        d.paras.push(Para::text_para(Kind::Tag, "Second tag"));
        let flat = flatten(&d);
        // Designate "key claim" as context.
        let from = cardmirror_core::Pos::new(3, 17);
        let to = cardmirror_core::Pos::new(3, 26);
        let anchor = build_anchor(&flat, from, to);
        let c = |t: &str, ai: bool| LocalComment { author: "a".into(), text: t.into(), at: "t".into(), ai: ai.then_some(true) };
        let notes = vec![
            Note { note_id: "g".into(), doc_id: "d".into(), comments: vec![c("Cards here are about heat.", false), c("Keep the impact.", true)], anchor: None, created_at: "t".into(), kind: Some("cutter-guidance".into()) },
            Note { note_id: "s".into(), doc_id: "d".into(), comments: vec![c("Why it matters", false)], anchor: Some(anchor), created_at: "t".into(), kind: Some("cutter-section".into()) },
        ];
        let out = build_context(&d, 1, "Block", &notes);
        assert!(out.starts_with("FILE GUIDANCE (how this file works):\nCards here are about heat.\n- Keep the impact."), "{out}");
        assert!(out.contains("DESIGNATED CONTEXT SECTIONS (from this file):\n[Why it matters]\nkey claim"), "{out}");
        assert!(out.contains("SECTION: Block"));
        assert!(out.ends_with("NEARBY TAGS IN THIS BLOCK (the card may continue their story):\n  next tag: Second tag"), "{out}");
        // No notes, no neighbours: just where it sits.
        assert_eq!(build_context(&doc(), 1, "Block", &[]), "SECTION: Block");
    }

    #[test]
    fn engine_bridge_cuts_a_card_with_utf16_offsets() {
        let d = doc();
        let f = focused_card(&d, 3).unwrap();
        assert_eq!(f.card.tag, "Warming causes extinction");
        assert_eq!(f.card.cite, "Smith 24");
        assert_eq!(f.card.section, "Block");
        let llm: Llm = Arc::new(|_s: &str, _u: &str, model: &str| {
            assert_eq!(model, "m1");
            Ok("key claim".to_string())
        });
        let stages = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s2 = stages.clone();
        let opts = CutOptions { emphasis_style: "voice".into(), role: "block".into(), model: "m1".into(), ..Default::default() };
        let r = run_engine(FAKE_ENGINE, &f, &opts, llm, move |s| s2.lock().unwrap().push(s)).unwrap();
        assert_eq!(*stages.lock().unwrap(), vec!["initial", "highlight"]);
        assert_eq!(r.warnings, vec!["terminal"]);
        let mut d2 = d.clone();
        assert!(apply_spans(&mut d2, &f, &r.spans, None, "cyan"));
        let marked: String = d2.paras[3].runs.iter().filter(|r| r.marks.highlight.is_some()).map(|r| r.text.clone()).collect();
        assert_eq!(marked, "key claim");
    }

    #[test]
    fn underlined_card_goes_to_highlight_card_and_errors_surface() {
        let mut d = doc();
        d.apply_marks(Pos::new(3, 0), Pos::new(3, 5), |m| m.evidence = Some(Evidence::Underline));
        let f = focused_card(&d, 3).unwrap();
        assert!(f.has_underline && !f.has_highlight);
        let llm: Llm = Arc::new(|_: &str, _: &str, _: &str| Err("no key".into()));
        let opts = CutOptions { model: "m".into(), ..Default::default() };
        let r = run_engine(FAKE_ENGINE, &f, &opts, llm.clone(), |_| {}).unwrap();
        assert_eq!(r.spans, vec![MarkSpan { layer: "hl".into(), p: 0, start: 0, end: 5 }]);
        // The llm error propagates out of cutCard as a rejection.
        let mut d2 = doc();
        let f2 = focused_card(&d2, 3).unwrap();
        let e = run_engine(FAKE_ENGINE, &f2, &opts, llm, |_| {}).unwrap_err();
        assert!(e.contains("no key"), "{e}");
        assert!(run_engine("1 + 1", &f2, &opts, Arc::new(|_: &str, _: &str, _: &str| Ok(String::new())), |_| {}).unwrap_err().contains("didn't register"));
        // A changed card is not touched.
        d2.paras[3] = Para::text_para(Kind::Normal, "edited meanwhile");
        assert!(!apply_spans(&mut d2, &f2, &[], None, "cyan"));
    }
}
