//! `.cmir`, CardMirror's native format (`src/native/index.ts`): a JSON
//! envelope `{format, formatVersion, appVersion, doc, threads?, docId?}`
//! holding a ProseMirror doc, gzip-compressed. Legacy files are plain JSON;
//! the first two bytes tell them apart.
//!
//! The ProseMirror doc nests body paragraphs inside `card` /
//! `analytic_unit` nodes. Reading flattens them into [`Doc`]'s paragraph
//! list; writing regroups them the way the TS importer's `assembleDoc` does.

use std::io::{Read, Write};

use serde_json::{json, Map, Value};

use crate::model::*;

pub const FORMAT_ID: &str = "cardmirror-doc";
pub const FORMAT_VERSION: u64 = 1;

#[derive(Debug)]
pub enum NativeError {
    Gzip(String),
    Json(String),
    NotCardMirror,
    TooNew(u64),
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NativeError::Gzip(e) => write!(f, "the .cmir file is damaged (gzip: {e})"),
            NativeError::Json(e) => write!(f, "the .cmir file is damaged (JSON: {e})"),
            NativeError::NotCardMirror => write!(f, "not a CardMirror document"),
            NativeError::TooNew(v) => write!(f, "this .cmir was saved by a newer CardMirror (format {v})"),
        }
    }
}

impl std::error::Error for NativeError {}

/// What reading couldn't carry over.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NativeReport {
    /// Comment threads present in the file (kept out of the editor for now
    /// and written back unchanged).
    pub threads: usize,
    /// Node types skipped (images, footnotes, linked copies, …).
    pub skipped: Vec<String>,
}

/// Parsed file: the doc plus envelope fields we carry through untouched.
pub struct NativeFile {
    pub doc: Doc,
    pub threads: Option<Value>,
    pub report: NativeReport,
}

pub fn parse_native(bytes: &[u8]) -> Result<NativeFile, NativeError> {
    let text = if bytes.starts_with(&[0x1F, 0x8B]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(bytes).read_to_string(&mut s).map_err(|e| NativeError::Gzip(e.to_string()))?;
        s
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| NativeError::Json(e.to_string()))?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT_ID) {
        return Err(NativeError::NotCardMirror);
    }
    let ver = v.get("formatVersion").and_then(Value::as_u64).unwrap_or(1);
    if ver > FORMAT_VERSION {
        return Err(NativeError::TooNew(ver));
    }
    let mut report = NativeReport::default();
    let mut paras = Vec::new();
    if let Some(content) = v.pointer("/doc/content").and_then(Value::as_array) {
        for n in content {
            read_block(n, &mut paras, &mut report);
        }
    }
    let threads = v.get("threads").filter(|t| t.as_array().is_some_and(|a| !a.is_empty())).cloned();
    report.threads = threads.as_ref().and_then(Value::as_array).map_or(0, Vec::len);
    let mut doc = Doc::new(paras);
    doc.doc_id = v.get("docId").and_then(Value::as_str).map(str::to_string);
    Ok(NativeFile { doc, threads, report })
}

fn read_block(n: &Value, out: &mut Vec<Para>, report: &mut NativeReport) {
    let ty = n.get("type").and_then(Value::as_str).unwrap_or("");
    let kind = match ty {
        "pocket" => Some(Kind::Pocket),
        "hat" => Some(Kind::Hat),
        "block" => Some(Kind::Block),
        "tag" => Some(Kind::Tag),
        "analytic" => Some(Kind::Analytic),
        "undertag" => Some(Kind::Undertag),
        "paragraph" | "card_body" | "cite_paragraph" => Some(Kind::Normal),
        _ => None,
    };
    if let Some(kind) = kind {
        out.push(read_para(n, kind, report));
        return;
    }
    match ty {
        "card" | "analytic_unit" => {
            for c in n.get("content").and_then(Value::as_array).into_iter().flatten() {
                read_block(c, out, report);
            }
        }
        "table" => {
            let cells = table_cells_from_json(n);
            out.push(Para::table(None, Some(n.to_string()), cells));
        }
        other => {
            if !report.skipped.iter().any(|s| s == other) {
                report.skipped.push(other.to_string());
            }
        }
    }
}

fn table_cells_from_json(n: &Value) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for row in n.get("content").and_then(Value::as_array).into_iter().flatten() {
        let mut cells = Vec::new();
        for cell in row.get("content").and_then(Value::as_array).into_iter().flatten() {
            let mut t = Vec::new();
            for p in cell.get("content").and_then(Value::as_array).into_iter().flatten() {
                let s: String = p
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.get("text").and_then(Value::as_str))
                    .collect();
                t.push(s);
            }
            cells.push(t.join(" "));
        }
        rows.push(cells);
    }
    rows
}

fn read_para(n: &Value, kind: Kind, report: &mut NativeReport) -> Para {
    let attrs = n.get("attrs");
    let mut runs = Vec::new();
    for c in n.get("content").and_then(Value::as_array).into_iter().flatten() {
        match c.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = c.get("text").and_then(Value::as_str).unwrap_or("");
                runs.push(Run::new(text, read_marks(c.get("marks"))));
            }
            Some(other) => {
                if !report.skipped.iter().any(|s| s == other) {
                    report.skipped.push(other.to_string());
                }
            }
            None => {}
        }
    }
    let mut p = Para::new(kind, runs);
    if let Some(a) = attrs {
        if kind.is_heading() {
            if let Some(id) = a.get("id").and_then(Value::as_str) {
                p.id = Some(id.to_string());
            }
        }
        p.indent = a.get("indent").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u32;
        if let Some(sp) = a.get("spacing").and_then(Value::as_object) {
            p.spacing = sp.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect();
        }
        p.align = a.get("alignment").and_then(Value::as_str).map(str::to_string);
    }
    p
}

fn read_marks(v: Option<&Value>) -> Marks {
    let mut m = Marks::default();
    for mk in v.and_then(Value::as_array).into_iter().flatten() {
        let a = mk.get("attrs");
        let s = |k: &str| a.and_then(|a| a.get(k)).and_then(Value::as_str).map(str::to_string);
        match mk.get("type").and_then(Value::as_str).unwrap_or("") {
            "cite_mark" => m.evidence = Some(Evidence::Cite),
            "underline_mark" => m.evidence = Some(Evidence::Underline),
            "emphasis_mark" => m.evidence = Some(Evidence::Emphasis),
            "undertag_mark" => m.undertag = true,
            "analytic_mark" => m.analytic = true,
            "underline_direct" => m.underline_direct = true,
            "bold" => m.bold = true,
            "bold_off" => m.bold_off = true,
            "italic" => m.italic = true,
            "strikethrough" => m.strike = true,
            "superscript" => m.superscript = true,
            "subscript" => m.subscript = true,
            "highlight" => m.highlight = Some(s("color").unwrap_or_else(|| "yellow".into())),
            "shading" => m.shading = Some(s("color").unwrap_or_else(|| "D2D2D2".into())),
            "font_color" => m.color = s("color"),
            "font_size" => {
                m.size = a.and_then(|a| a.get("halfPoints")).and_then(Value::as_u64).map(|v| v as u32);
            }
            "font_family" => m.font = s("name").filter(|n| !n.is_empty()),
            "link" => m.link = s("href"),
            _ => {}
        }
    }
    m
}

/// Serialize to gzip-compressed `.cmir` bytes.
pub fn serialize_native(doc: &Doc, threads: Option<&Value>, app_version: &str) -> Vec<u8> {
    let mut env = Map::new();
    env.insert("format".into(), json!(FORMAT_ID));
    env.insert("formatVersion".into(), json!(FORMAT_VERSION));
    env.insert("appVersion".into(), json!(app_version));
    env.insert("doc".into(), doc_json(doc));
    if let Some(t) = threads {
        env.insert("threads".into(), t.clone());
    }
    if let Some(id) = &doc.doc_id {
        env.insert("docId".into(), json!(id));
    }
    let text = serde_json::to_string(&Value::Object(env)).expect("json");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(text.as_bytes()).expect("gzip");
    gz.finish().expect("gzip")
}

/// The ProseMirror doc JSON, with cards regrouped.
pub fn doc_json(doc: &Doc) -> Value {
    let mut content: Vec<Value> = Vec::new();
    let mut i = 0;
    let ps = &doc.paras;
    while i < ps.len() {
        let p = &ps[i];
        match p.kind {
            Kind::Tag | Kind::Analytic => {
                let r = doc.card_range(i);
                let mut kids = vec![para_json(p, if p.kind == Kind::Tag { "tag" } else { "analytic" })];
                for q in &ps[r.start + 1..r.end] {
                    kids.push(body_json(q));
                }
                let wrapper = if p.kind == Kind::Tag { "card" } else { "analytic_unit" };
                // Card attrs (numbering skeleton) take their schema defaults.
                content.push(json!({ "type": wrapper, "content": kids }));
                i = r.end;
            }
            _ => {
                content.push(match p.kind {
                    Kind::Pocket => para_json(p, "pocket"),
                    Kind::Hat => para_json(p, "hat"),
                    Kind::Block => para_json(p, "block"),
                    Kind::Undertag => para_json(p, "undertag"),
                    Kind::Raw => table_json(p),
                    _ => para_json(p, if p.has_cite() { "cite_paragraph" } else { "paragraph" }),
                });
                i += 1;
            }
        }
    }
    if content.is_empty() {
        content.push(json!({ "type": "paragraph" }));
    }
    json!({ "type": "doc", "content": content })
}

fn body_json(p: &Para) -> Value {
    match p.kind {
        Kind::Undertag => para_json(p, "undertag"),
        Kind::Raw => table_json(p),
        _ => para_json(p, if p.has_cite() { "cite_paragraph" } else { "card_body" }),
    }
}

fn table_json(p: &Para) -> Value {
    if let Some(j) = p.raw_json.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()) {
        return j;
    }
    let rows: Vec<Value> = p
        .table
        .iter()
        .map(|row| {
            let cells: Vec<Value> = row
                .iter()
                .map(|t| {
                    let para = if t.is_empty() {
                        json!({ "type": "paragraph" })
                    } else {
                        json!({ "type": "paragraph", "content": [{ "type": "text", "text": t }] })
                    };
                    json!({ "type": "table_cell", "content": [para] })
                })
                .collect();
            json!({ "type": "table_row", "content": cells })
        })
        .collect();
    json!({ "type": "table", "content": rows })
}

fn para_json(p: &Para, ty: &str) -> Value {
    let mut attrs = Map::new();
    if p.kind.is_heading() {
        attrs.insert("id".into(), json!(p.id.clone().unwrap_or_else(new_heading_id)));
    }
    if p.indent > 0 {
        attrs.insert("indent".into(), json!(p.indent));
    }
    if !p.spacing.is_empty() {
        let sp: Map<String, Value> = p.spacing.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        attrs.insert("spacing".into(), Value::Object(sp));
    }
    if ty == "paragraph" {
        if let Some(a) = &p.align {
            attrs.insert("alignment".into(), json!(a));
        }
    }
    let mut node = Map::new();
    node.insert("type".into(), json!(ty));
    if !attrs.is_empty() {
        node.insert("attrs".into(), Value::Object(attrs));
    }
    let content: Vec<Value> = p
        .runs
        .iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| {
            let mut t = Map::new();
            t.insert("type".into(), json!("text"));
            let marks = marks_json(&r.marks, p.kind);
            if !marks.is_empty() {
                t.insert("marks".into(), Value::Array(marks));
            }
            t.insert("text".into(), json!(r.text));
            Value::Object(t)
        })
        .collect();
    if !content.is_empty() {
        node.insert("content".into(), Value::Array(content));
    }
    Value::Object(node)
}

/// Marks in schema rank order (the order ProseMirror sorts them in).
fn marks_json(m: &Marks, _kind: Kind) -> Vec<Value> {
    let mut v = Vec::new();
    if let Some(hp) = m.size {
        v.push(json!({ "type": "font_size", "attrs": { "halfPoints": hp, "origin": null } }));
    }
    match m.evidence {
        Some(Evidence::Cite) => v.push(json!({ "type": "cite_mark" })),
        Some(Evidence::Underline) => v.push(json!({ "type": "underline_mark" })),
        _ => {}
    }
    if m.underline_direct {
        v.push(json!({ "type": "underline_direct" }));
    }
    if m.evidence == Some(Evidence::Emphasis) {
        v.push(json!({ "type": "emphasis_mark" }));
    }
    if m.undertag {
        v.push(json!({ "type": "undertag_mark" }));
    }
    if m.analytic {
        v.push(json!({ "type": "analytic_mark" }));
    }
    if m.bold {
        v.push(json!({ "type": "bold" }));
    }
    if m.bold_off {
        v.push(json!({ "type": "bold_off" }));
    }
    if m.italic {
        v.push(json!({ "type": "italic" }));
    }
    if m.strike {
        v.push(json!({ "type": "strikethrough" }));
    }
    if m.superscript {
        v.push(json!({ "type": "superscript" }));
    }
    if m.subscript {
        v.push(json!({ "type": "subscript" }));
    }
    if let Some(h) = &m.link {
        v.push(json!({ "type": "link", "attrs": { "href": h } }));
    }
    if let Some(c) = &m.shading {
        v.push(json!({ "type": "shading", "attrs": { "color": c } }));
    }
    if let Some(c) = &m.highlight {
        v.push(json!({ "type": "highlight", "attrs": { "color": c } }));
    }
    if let Some(c) = &m.color {
        v.push(json!({ "type": "font_color", "attrs": { "color": c } }));
    }
    if let Some(f) = &m.font {
        v.push(json!({ "type": "font_family", "attrs": { "name": f } }));
    }
    v
}
