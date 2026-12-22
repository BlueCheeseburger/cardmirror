//! The plugin API's document side (`plugin-extract.ts`,
//! `plugin-source-token.ts`, `plugin-source-range.ts`): extract the
//! selection's headings, tags, cites and undertags with provenance tokens,
//! and find a token's place again for a jump.

use base64::Engine;
use serde_json::{json, Value};

use crate::learn::{build_anchor, flatten, resolve, Anchor, CONTEXT};
use crate::model::{Doc, Evidence, Kind};
use crate::Pos;

pub const SOURCE_TOKEN_PREFIX: &str = "cmsrc1";

/// `SourcePayload`.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub doc_id: String,
    pub doc_title: String,
    pub heading_id: Option<String>,
    pub scope_id: Option<String>,
    pub anchor: Option<Anchor>,
}

fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) }
}

/// `mintSourceToken`: `cmsrc1.` + base64url (no padding) of the JSON.
pub fn mint_token(s: &Source) -> String {
    let anchor = s.anchor.as_ref().map(|a| json!({ "quote": a.quote, "prefix": a.prefix, "suffix": a.suffix, "approxPos": num(a.approx_pos) }));
    let v = json!({ "docId": s.doc_id, "docTitle": s.doc_title, "headingId": s.heading_id, "scopeId": s.scope_id, "anchor": anchor });
    format!("{SOURCE_TOKEN_PREFIX}.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string()))
}

/// `parseSourceToken`.
pub fn parse_token(token: &str) -> Option<Source> {
    let (prefix, body) = token.split_once('.')?;
    if prefix != SOURCE_TOKEN_PREFIX {
        return None;
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body.trim_end_matches('=')).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let doc_id = v.get("docId")?.as_str().filter(|s| !s.is_empty())?.to_string();
    let opt = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let anchor = v.get("anchor").and_then(|a| {
        Some(Anchor {
            quote: a.get("quote")?.as_str()?.into(),
            prefix: a.get("prefix")?.as_str()?.into(),
            suffix: a.get("suffix")?.as_str()?.into(),
            approx_pos: a.get("approxPos")?.as_f64().filter(|n| n.is_finite())?,
        })
    });
    Some(Source { doc_id, doc_title: v.get("docTitle").and_then(Value::as_str).unwrap_or("").into(), heading_id: opt("headingId"), scope_id: opt("scopeId"), anchor })
}

/// The kind name an extracted paragraph reports, if it is extracted at all.
fn kind_of(doc: &Doc, i: usize) -> Option<&'static str> {
    let p = &doc.paras[i];
    Some(match p.kind {
        Kind::Pocket => "pocket",
        Kind::Hat => "hat",
        Kind::Block => "block",
        Kind::Tag => "tag",
        Kind::Analytic => "analytic",
        Kind::Undertag => "undertag",
        Kind::Normal if p.has_cite() => "cite",
        _ => return None,
    })
}

/// A heading's range (`computeHeadingRange`): a tag's or analytic's card,
/// a pocket / hat / block's section.
pub fn heading_range(doc: &Doc, h: usize) -> Option<std::ops::Range<usize>> {
    match doc.paras.get(h)?.kind {
        Kind::Tag | Kind::Analytic => Some(doc.card_range(h)),
        Kind::Pocket | Kind::Hat | Kind::Block => Some(doc.section_range(h)),
        _ => None,
    }
}

/// `enclosingSectionRange`: the innermost heading section holding `para`.
fn enclosing_section(doc: &Doc, para: usize) -> Option<std::ops::Range<usize>> {
    (0..=para).rev().find_map(|h| heading_range(doc, h).filter(|r| r.contains(&para)))
}

/// `scopeHeadingId`: the innermost heading (with an id) before `para` whose
/// section holds it.
fn scope_id(doc: &Doc, para: usize) -> Option<String> {
    (0..para).rev().find_map(|h| {
        let id = doc.paras[h].id.clone().filter(|s| !s.is_empty())?;
        heading_range(doc, h).filter(|r| r.contains(&para)).map(|_| id)
    })
}

fn is_js_space(u: u16) -> bool {
    char::from_u32(u as u32).is_some_and(char::is_whitespace) || u == 0xFEFF
}

/// `text.replace(/\s+/g, ' ').trim()`, over UTF-16 units.
fn collapse(text: &[u16]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if is_js_space(text[i]) {
            while i < text.len() && is_js_space(text[i]) {
                i += 1;
            }
            out.push(32);
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    let a = out.iter().position(|&u| u != 32).unwrap_or(out.len());
    let b = out.iter().rposition(|&u| u != 32).map_or(a, |b| b + 1);
    out[a..b.max(a)].to_vec()
}

/// `underlineRanges`: the underlined stretches of the cleaned text, as
/// UTF-16 `[start, end)` offsets (a whitespace run counts as underlined
/// only when all of it was).
fn underline_ranges(doc: &Doc, i: usize, clean: &[u16]) -> Option<Vec<[usize; 2]>> {
    let mut text: Vec<u16> = Vec::new();
    let mut flags: Vec<bool> = Vec::new();
    for r in &doc.paras[i].runs {
        if r.image.is_some() || r.note.is_some() {
            continue;
        }
        let u = r.marks.evidence == Some(Evidence::Underline);
        for c in r.text.encode_utf16() {
            text.push(c);
            flags.push(u);
        }
    }
    if !flags.iter().any(|&f| f) {
        return None;
    }
    let (mut out, mut kept) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < text.len() {
        if is_js_space(text[k]) {
            let mut all = true;
            while k < text.len() && is_js_space(text[k]) {
                all &= flags[k];
                k += 1;
            }
            out.push(32u16);
            kept.push(all);
        } else {
            out.push(text[k]);
            kept.push(flags[k]);
            k += 1;
        }
    }
    let lead = out.iter().position(|&u| u != 32).unwrap_or(out.len());
    let end = out.iter().rposition(|&u| u != 32).map_or(lead, |b| b + 1);
    if out[lead..end.max(lead)] != *clean {
        return None;
    }
    let mut ranges = Vec::new();
    let mut start: Option<usize> = None;
    for k in lead..end {
        match (kept[k], start) {
            (true, None) => start = Some(k - lead),
            (false, Some(s)) => {
                ranges.push([s, k - lead]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        ranges.push([s, end - lead]);
    }
    (!ranges.is_empty()).then_some(ranges)
}

/// `extractSelection`: the items of the selection, or of the section
/// around a caret. Linked copies and live views are skipped. Err carries
/// the desktop's error code.
pub fn extract(doc: &Doc, from: Pos, to: Pos, doc_id: &str, doc_title: &str) -> Result<Vec<Value>, &'static str> {
    let (from, to) = (from.min(to), from.max(to));
    let range = if from == to {
        enclosing_section(doc, from.para).ok_or("no-heading-at-cursor")?
    } else {
        from.para..to.para + 1
    };
    let flat = flatten(doc);
    let mut items = Vec::new();
    for i in range {
        if doc.paras[i].zone.is_some() {
            continue;
        }
        let Some(kind) = kind_of(doc, i) else { continue };
        let p = &doc.paras[i];
        let raw = if kind == "cite" { crate::cites::collect_cite_text(std::slice::from_ref(p)) } else { p.text().replace(crate::model::IMAGE_CHAR, "") };
        let clean = collapse(&raw.encode_utf16().collect::<Vec<_>>());
        if clean.is_empty() {
            continue;
        }
        let own = matches!(kind, "pocket" | "hat" | "block" | "tag" | "analytic").then(|| p.id.clone().filter(|s| !s.is_empty())).flatten();
        let anchor = (p.len() > 0).then(|| build_anchor(&flat, Pos::new(i, 0), Pos::new(i, p.len())));
        let source = Source { doc_id: doc_id.into(), doc_title: doc_title.into(), heading_id: own.clone(), scope_id: own.clone().or_else(|| scope_id(doc, i)), anchor };
        let mut item = json!({ "kind": kind, "text": String::from_utf16_lossy(&clean) });
        if matches!(kind, "tag" | "analytic" | "undertag") {
            if let Some(u) = underline_ranges(doc, i, &clean) {
                item["underline"] = json!(u);
            }
        }
        item["source"] = json!(mint_token(&source));
        items.push(item);
    }
    if items.is_empty() {
        return Err("empty-selection");
    }
    Ok(items)
}

/// Where a jump to a token goes: the paragraph it names, else the heading it
/// was under (`resolveSourceFallbackHeading`). None = not found.
pub fn resolve_source(doc: &Doc, s: &Source) -> Option<usize> {
    resolve_exact(doc, s).or_else(|| s.scope_id.as_deref().or(s.heading_id.as_deref()).and_then(|id| heading_by_id(doc, id)))
}

fn heading_by_id(doc: &Doc, id: &str) -> Option<usize> {
    (0..doc.paras.len()).find(|&i| doc.paras[i].id.as_deref() == Some(id) && heading_range(doc, i).is_some())
}

/// The paragraph a token names (`resolveSourceRange`), with no near miss:
/// the one answer a write may use.
pub fn resolve_exact(doc: &Doc, s: &Source) -> Option<usize> {
    let heading = |id: &str| heading_by_id(doc, id);
    let flat = flatten(doc);
    let anchor_para = |a: &Anchor, limit: Option<std::ops::Range<usize>>| -> Option<usize> {
        let (p, _, _) = resolve(&flat, a)?;
        if doc.paras[p.para].zone.is_some() {
            return None;
        }
        if limit.is_some_and(|l| !l.contains(&p.para)) {
            return None;
        }
        Some(p.para)
    };
    (|| {
        if let Some(h) = s.heading_id.as_deref().and_then(heading) {
            if s.scope_id.is_some() || s.anchor.is_none() {
                return Some(h);
            }
            let a = s.anchor.as_ref().unwrap();
            // `prefixSitsBefore`: the stored context still precedes the heading.
            let start = flat.pos.iter().position(|p| *p >= Pos::new(h, 0)).unwrap_or(flat.text.len());
            let before = &flat.text[start.saturating_sub(CONTEXT)..start];
            let prefix: Vec<u16> = a.prefix.encode_utf16().collect();
            let sits = if prefix.is_empty() {
                before.is_empty()
            } else {
                let need = ((prefix.len().min(CONTEXT)) as f64 / 3.0).ceil() as usize;
                before.iter().rev().zip(prefix.iter().rev()).take_while(|(x, y)| x == y).count() >= need
            };
            if sits {
                return Some(h);
            }
            return anchor_para(a, heading_range(doc, h));
        }
        let a = s.anchor.as_ref()?;
        if let Some(scope) = s.scope_id.as_deref() {
            if let Some(h) = heading(scope) {
                return anchor_para(a, heading_range(doc, h));
            }
        }
        anchor_para(a, None)
    })()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    #[test]
    fn extract_tokens_and_jump_back() {
        let mut doc = Doc::new(vec![
            Para::text_para(Kind::Block, "The block"),
            Para::new(Kind::Tag, vec![Run::plain("Warming  "), Run::new("causes war", Marks { evidence: Some(Evidence::Underline), ..Default::default() })]),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() }), Run::plain(" quals")]),
            Para::text_para(Kind::Normal, "body is never extracted"),
        ]);
        for (i, id) in [(0, "b-1"), (1, "t-1")] {
            doc.paras[i].id = Some(id.into());
        }
        let items = extract(&doc, Pos::new(3, 2), Pos::new(3, 2), "doc-9", "File").unwrap();
        let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["tag", "cite"], "the card around the caret");
        assert_eq!(items[0]["text"], "Warming causes war");
        // A tag's underline is direct underline (the structural invariant),
        // which `underlineRanges` doesn't count, on the desktop too.
        assert!(items[0].get("underline").is_none());
        assert_eq!(items[1]["text"], "Smith 24");
        let tok = parse_token(items[1]["source"].as_str().unwrap()).unwrap();
        assert_eq!((tok.doc_id.as_str(), tok.heading_id.as_deref(), tok.scope_id.as_deref()), ("doc-9", None, Some("t-1")));
        // Back to the cite line, even after the document grew above it.
        doc.paras.insert(0, Para::text_para(Kind::Pocket, "New pocket"));
        assert_eq!(resolve_source(&doc, &tok), Some(3));
        let tag = parse_token(items[0]["source"].as_str().unwrap()).unwrap();
        assert_eq!(resolve_source(&doc, &tag), Some(2));
        let loose = Doc::new(vec![Para::text_para(Kind::Normal, "no headings")]);
        assert_eq!(extract(&loose, Pos::new(0, 0), Pos::new(0, 0), "d", "t").unwrap_err(), "no-heading-at-cursor");
    }
}
