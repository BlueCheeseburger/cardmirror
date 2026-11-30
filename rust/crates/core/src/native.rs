//! `.cmir`, CardMirror's native format (`src/native/index.ts`): a JSON
//! envelope `{format, formatVersion, appVersion, doc, threads?, docId?}`
//! holding a ProseMirror doc, gzip-compressed. Legacy files are plain JSON;
//! the first two bytes tell them apart.
//!
//! The ProseMirror doc nests body paragraphs inside `card` /
//! `analytic_unit` nodes. Reading flattens them into [`Doc`]'s paragraph
//! list; writing regroups them the way the TS importer's `assembleDoc` does.

use std::io::{Read, Write};

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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
    /// Comment threads in the file.
    pub threads: usize,
    /// Node types skipped (images, footnotes, linked copies, …).
    pub skipped: Vec<String>,
}

/// Parsed file: the doc plus envelope fields we carry through untouched.
pub struct NativeFile {
    pub doc: Doc,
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
    let env: InEnvelope = serde_json::from_str(&text).map_err(|e| NativeError::Json(e.to_string()))?;
    if env.format.as_deref() != Some(FORMAT_ID) {
        return Err(NativeError::NotCardMirror);
    }
    let ver = env.format_version.unwrap_or(1);
    if ver > FORMAT_VERSION {
        return Err(NativeError::TooNew(ver));
    }
    let mut report = NativeReport::default();
    let mut paras = Vec::new();
    if let Some(doc) = &env.doc {
        for n in &doc.content {
            read_block(n, &mut paras, &mut report);
        }
    }
    let threads: Vec<Thread> = env
        .threads
        .and_then(|t| match t {
            Value::Array(items) => Some(items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()),
            _ => None,
        })
        .unwrap_or_default();
    report.threads = threads.len();
    let mut doc = Doc::new(paras);
    doc.doc_id = env.doc_id;
    doc.threads = threads;
    Ok(NativeFile { doc, report })
}

#[derive(Deserialize)]
struct InEnvelope<'a> {
    #[serde(borrow, default)]
    format: Option<Cow<'a, str>>,
    #[serde(rename = "formatVersion", default)]
    format_version: Option<u64>,
    #[serde(borrow, default)]
    doc: Option<InNode<'a>>,
    #[serde(default)]
    threads: Option<Value>,
    #[serde(rename = "docId", default)]
    doc_id: Option<String>,
}

/// A ProseMirror node as stored. Covers every field a PM node's JSON has,
/// so re-serializing one (for tables kept as-is) is lossless.
#[derive(Deserialize, Serialize)]
struct InNode<'a> {
    #[serde(rename = "type", borrow)]
    ty: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attrs: Option<Value>,
    #[serde(borrow, default, skip_serializing_if = "Vec::is_empty")]
    content: Vec<InNode<'a>>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    text: Option<Cow<'a, str>>,
    #[serde(borrow, default, skip_serializing_if = "Vec::is_empty")]
    marks: Vec<InMark<'a>>,
}

#[derive(Deserialize, Serialize)]
struct InMark<'a> {
    #[serde(rename = "type", borrow)]
    ty: Cow<'a, str>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    attrs: Option<InMarkAttrs<'a>>,
}

/// The mark attributes CardMirror reads. Others (font_size `origin`,
/// font_color `role`) are dropped: they are UI provenance, not formatting.
#[derive(Deserialize, Serialize, Default)]
struct InMarkAttrs<'a> {
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    color: Option<Cow<'a, str>>,
    #[serde(rename = "halfPoints", default, skip_serializing_if = "Option::is_none")]
    half_points: Option<f64>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    name: Option<Cow<'a, str>>,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    href: Option<Cow<'a, str>>,
    #[serde(rename = "threadId", borrow, default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<Cow<'a, str>>,
}

fn note_skipped(report: &mut NativeReport, ty: &str) {
    if !report.skipped.iter().any(|s| s == ty) {
        report.skipped.push(ty.to_string());
    }
}

fn read_block(n: &InNode, out: &mut Vec<Para>, report: &mut NativeReport) {
    let kind = match n.ty.as_ref() {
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
    match n.ty.as_ref() {
        "card" | "analytic_unit" => {
            let start = out.len();
            for c in &n.content {
                read_block(c, out, report);
            }
            // The card's numbering lives on its heading paragraph here.
            if let (Some(a), Some(h)) = (&n.attrs, out.get_mut(start)) {
                h.num_role = match a.get("numRole").and_then(Value::as_str) {
                    Some("number") => NumRole::Number,
                    Some("sub") => NumRole::Sub,
                    _ => NumRole::None,
                };
                h.num_restart = a.get("numRestart").and_then(Value::as_bool).unwrap_or(false);
            }
        }
        "table" => {
            let cells = n
                .content
                .iter()
                .map(|row| {
                    row.content
                        .iter()
                        .map(|cell| {
                            cell.content
                                .iter()
                                .map(|p| p.content.iter().filter_map(|t| t.text.as_deref()).collect::<String>())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .collect()
                })
                .collect();
            let raw = serde_json::to_string(n).ok();
            out.push(Para::table(None, raw, cells));
        }
        other => note_skipped(report, other),
    }
}

fn read_para(n: &InNode, kind: Kind, report: &mut NativeReport) -> Para {
    let mut runs = Vec::with_capacity(n.content.len());
    for c in &n.content {
        match c.ty.as_ref() {
            "text" => runs.push(Run::new(c.text.as_deref().unwrap_or(""), read_marks(&c.marks))),
            "footnote" => {
                let a = c.attrs.as_ref();
                let endnote = a.and_then(|a| a.get("kind")).and_then(Value::as_str) == Some("endnote");
                let content = a.and_then(|a| a.get("content")).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                runs.push(Run::note(Note { endnote, content }, read_marks(&c.marks)));
            }
            "image" => match read_image(c.attrs.as_ref()) {
                Some(img) => runs.push(Run::image(img, read_marks(&c.marks))),
                None => note_skipped(report, "image"),
            },
            other => note_skipped(report, other),
        }
    }
    let mut p = Para::new(kind, runs);
    if let Some(a) = &n.attrs {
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
        if kind == Kind::Block {
            p.num_restart = a.get("numRestart").and_then(Value::as_bool).unwrap_or(true);
        }
    }
    p
}

fn read_image(a: Option<&Value>) -> Option<Image> {
    use base64::Engine;
    let a = a?;
    let data = base64::engine::general_purpose::STANDARD.decode(a.get("data")?.as_str()?.trim()).ok()?;
    if data.is_empty() {
        return None;
    }
    let num = |k: &str| a.get(k).and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
    Some(Image {
        data,
        content_type: a.get("contentType").and_then(Value::as_str).unwrap_or("image/png").to_string(),
        width_emu: num("widthEmu"),
        height_emu: num("heightEmu"),
        alt: a.get("alt").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

fn read_marks(v: &[InMark]) -> Marks {
    let mut m = Marks::default();
    for mk in v {
        let a = mk.attrs.as_ref();
        let color = || a.and_then(|a| a.color.as_deref()).map(str::to_string);
        match mk.ty.as_ref() {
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
            "highlight" => m.highlight = Some(color().unwrap_or_else(|| "yellow".into())),
            "shading" => m.shading = Some(color().unwrap_or_else(|| "D2D2D2".into())),
            "font_color" => m.color = color(),
            "font_size" => m.size = a.and_then(|a| a.half_points).filter(|v| *v > 0.0).map(|v| v as u32),
            "font_family" => m.font = a.and_then(|a| a.name.as_deref()).filter(|n| !n.is_empty()).map(str::to_string),
            "link" => m.link = a.and_then(|a| a.href.as_deref()).map(str::to_string),
            "comment_range" => {
                if let Some(id) = a.and_then(|a| a.thread_id.as_deref()) {
                    if !m.comments.iter().any(|c| c == id) {
                        m.comments.push(id.to_string());
                        m.comments.sort();
                    }
                }
            }
            _ => {}
        }
    }
    m
}

/// Serialize to gzip-compressed `.cmir` bytes.
pub fn serialize_native(doc: &Doc, app_version: &str) -> Vec<u8> {
    #[derive(Serialize)]
    struct Envelope<'a> {
        format: &'static str,
        #[serde(rename = "formatVersion")]
        format_version: u64,
        #[serde(rename = "appVersion")]
        app_version: &'a str,
        doc: OutNode<'a>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        threads: Vec<&'a Thread>,
        #[serde(rename = "docId", skip_serializing_if = "Option::is_none")]
        doc_id: Option<&'a str>,
    }
    let env = Envelope {
        format: FORMAT_ID,
        format_version: FORMAT_VERSION,
        app_version,
        doc: doc_nodes(doc),
        // Threads whose text was deleted are dropped, like the TS GC.
        threads: doc.live_threads(),
        doc_id: doc.doc_id.as_deref(),
    };
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut w = std::io::BufWriter::with_capacity(1 << 16, gz);
    serde_json::to_writer(&mut w, &env).expect("json");
    w.flush().expect("gzip");
    w.into_inner().ok().expect("gzip").finish().expect("gzip")
}

/// The ProseMirror doc JSON, with cards regrouped (as a [`Value`], for
/// tests and tools; saving streams [`OutNode`]s directly).
pub fn doc_json(doc: &Doc) -> Value {
    serde_json::to_value(doc_nodes(doc)).expect("json")
}

/// A ProseMirror node, borrowed from the [`Doc`] for serialization.
#[derive(Serialize)]
#[serde(untagged)]
pub enum OutNode<'a> {
    Node {
        #[serde(rename = "type")]
        ty: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        attrs: Option<OutAttrs<'a>>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        content: Vec<OutNode<'a>>,
    },
    Text {
        #[serde(rename = "type")]
        ty: &'static str,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        marks: Vec<OutMark<'a>>,
        text: &'a str,
    },
    Image {
        #[serde(rename = "type")]
        ty: &'static str,
        attrs: ImageAttrs<'a>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        marks: Vec<OutMark<'a>>,
    },
    Card {
        #[serde(rename = "type")]
        ty: &'static str,
        attrs: CardAttrs,
        content: Vec<OutNode<'a>>,
    },
    Note {
        #[serde(rename = "type")]
        ty: &'static str,
        attrs: NoteAttrs<'a>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        marks: Vec<OutMark<'a>>,
    },
    /// A table carried as its original JSON.
    Raw(&'a serde_json::value::RawValue),
    Owned(Value),
}

#[derive(Serialize)]
pub struct CardAttrs {
    #[serde(rename = "numRole")]
    num_role: &'static str,
    #[serde(rename = "numRestart")]
    num_restart: bool,
}

#[derive(Serialize)]
pub struct NoteAttrs<'a> {
    kind: &'static str,
    content: &'a [Vec<NoteRun>],
}

#[derive(Serialize)]
pub struct ImageAttrs<'a> {
    data: String,
    #[serde(rename = "contentType")]
    content_type: &'a str,
    #[serde(rename = "widthEmu")]
    width_emu: u64,
    #[serde(rename = "heightEmu")]
    height_emu: u64,
    alt: &'a str,
}

#[derive(Serialize, Default)]
pub struct OutAttrs<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<std::borrow::Cow<'a, str>>,
    #[serde(skip_serializing_if = "is_zero")]
    indent: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    spacing: Option<std::collections::BTreeMap<&'a str, &'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alignment: Option<&'a str>,
    /// Block only: false = continue the card count through this block.
    #[serde(rename = "numRestart", skip_serializing_if = "Option::is_none")]
    num_restart: Option<bool>,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

#[derive(Serialize)]
pub struct OutMark<'a> {
    #[serde(rename = "type")]
    ty: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    attrs: Option<MarkAttrs<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum MarkAttrs<'a> {
    Color { color: &'a str },
    Size {
        #[serde(rename = "halfPoints")]
        half_points: u32,
        origin: Option<()>,
    },
    Name { name: &'a str },
    Href { href: &'a str },
    Thread {
        #[serde(rename = "threadId")]
        thread_id: &'a str,
    },
}

fn doc_nodes(doc: &Doc) -> OutNode<'_> {
    let mut content = Vec::with_capacity(doc.paras.len());
    let mut i = 0;
    let ps = &doc.paras;
    while i < ps.len() {
        let p = &ps[i];
        match p.kind {
            Kind::Tag | Kind::Analytic => {
                let r = doc.card_range(i);
                let mut kids = vec![para_node(p, if p.kind == Kind::Tag { "tag" } else { "analytic" })];
                for q in &ps[r.start + 1..r.end] {
                    kids.push(body_node(q));
                }
                let ty = if p.kind == Kind::Tag { "card" } else { "analytic_unit" };
                if p.num_role == NumRole::None && !p.num_restart {
                    content.push(OutNode::Node { ty, attrs: None, content: kids });
                } else {
                    let role = match p.num_role {
                        NumRole::Number => "number",
                        NumRole::Sub => "sub",
                        NumRole::None => "none",
                    };
                    content.push(OutNode::Card { ty, attrs: CardAttrs { num_role: role, num_restart: p.num_restart }, content: kids });
                }
                i = r.end;
            }
            _ => {
                content.push(match p.kind {
                    Kind::Pocket => para_node(p, "pocket"),
                    Kind::Hat => para_node(p, "hat"),
                    Kind::Block => para_node(p, "block"),
                    Kind::Undertag => para_node(p, "undertag"),
                    Kind::Raw => table_node(p),
                    _ => para_node(p, if p.has_cite() { "cite_paragraph" } else { "paragraph" }),
                });
                i += 1;
            }
        }
    }
    if content.is_empty() {
        content.push(OutNode::Node { ty: "paragraph", attrs: None, content: vec![] });
    }
    OutNode::Node { ty: "doc", attrs: None, content }
}

fn body_node(p: &Para) -> OutNode<'_> {
    match p.kind {
        Kind::Undertag => para_node(p, "undertag"),
        Kind::Raw => table_node(p),
        _ => para_node(p, if p.has_cite() { "cite_paragraph" } else { "card_body" }),
    }
}

fn table_node(p: &Para) -> OutNode<'_> {
    if let Some(raw) = p.raw_json.as_deref().and_then(|s| serde_json::from_str::<&serde_json::value::RawValue>(s).ok()) {
        return OutNode::Raw(raw);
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
    OutNode::Owned(json!({ "type": "table", "content": rows }))
}

fn para_node<'a>(p: &'a Para, ty: &'static str) -> OutNode<'a> {
    let mut a = OutAttrs::default();
    if p.kind.is_heading() {
        a.id = Some(match &p.id {
            Some(id) => std::borrow::Cow::Borrowed(id.as_str()),
            None => std::borrow::Cow::Owned(new_heading_id()),
        });
    }
    a.indent = p.indent;
    if !p.spacing.is_empty() {
        a.spacing = Some(p.spacing.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect());
    }
    if ty == "paragraph" {
        a.alignment = p.align.as_deref();
    }
    if p.kind == Kind::Block && !p.num_restart {
        a.num_restart = Some(false);
    }
    let has_attrs = a.id.is_some() || a.indent > 0 || a.spacing.is_some() || a.alignment.is_some() || a.num_restart.is_some();
    let content = p
        .runs
        .iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| match (&r.image, &r.note) {
            (_, Some(n)) => OutNode::Note {
                ty: "footnote",
                attrs: NoteAttrs { kind: if n.endnote { "endnote" } else { "footnote" }, content: &n.content },
                marks: out_marks(&r.marks),
            },
            (Some(img), _) => {
                use base64::Engine;
                OutNode::Image {
                    ty: "image",
                    attrs: ImageAttrs {
                        data: base64::engine::general_purpose::STANDARD.encode(&img.data),
                        content_type: &img.content_type,
                        width_emu: img.width_emu,
                        height_emu: img.height_emu,
                        alt: &img.alt,
                    },
                    marks: out_marks(&r.marks),
                }
            }
            (None, None) => OutNode::Text { ty: "text", marks: out_marks(&r.marks), text: &r.text },
        })
        .collect();
    OutNode::Node { ty, attrs: has_attrs.then_some(a), content }
}

fn out_marks<'a>(m: &'a Marks) -> Vec<OutMark<'a>> {
    let mut v: Vec<OutMark<'a>> = Vec::new();
    let mut push = |ty: &'static str, attrs: Option<MarkAttrs<'a>>| v.push(OutMark { ty, attrs });
    if let Some(hp) = m.size {
        push("font_size", Some(MarkAttrs::Size { half_points: hp, origin: None }));
    }
    match m.evidence {
        Some(Evidence::Cite) => push("cite_mark", None),
        Some(Evidence::Underline) => push("underline_mark", None),
        _ => {}
    }
    if m.underline_direct {
        push("underline_direct", None);
    }
    if m.evidence == Some(Evidence::Emphasis) {
        push("emphasis_mark", None);
    }
    if m.undertag {
        push("undertag_mark", None);
    }
    if m.analytic {
        push("analytic_mark", None);
    }
    if m.bold {
        push("bold", None);
    }
    if m.bold_off {
        push("bold_off", None);
    }
    if m.italic {
        push("italic", None);
    }
    if m.strike {
        push("strikethrough", None);
    }
    if m.superscript {
        push("superscript", None);
    }
    if m.subscript {
        push("subscript", None);
    }
    if let Some(h) = &m.link {
        push("link", Some(MarkAttrs::Href { href: h }));
    }
    if let Some(c) = &m.shading {
        push("shading", Some(MarkAttrs::Color { color: c }));
    }
    if let Some(c) = &m.highlight {
        push("highlight", Some(MarkAttrs::Color { color: c }));
    }
    if let Some(c) = &m.color {
        push("font_color", Some(MarkAttrs::Color { color: c }));
    }
    if let Some(f) = &m.font {
        push("font_family", Some(MarkAttrs::Name { name: f }));
    }
    for id in &m.comments {
        push("comment_range", Some(MarkAttrs::Thread { thread_id: id }));
    }
    v
}

/// Paragraphs as a ProseMirror `Slice.toJSON()` (quick cards store their
/// content this way): `{content: [...], openStart, openEnd}`.
pub fn slice_json(paras: &[Para]) -> Value {
    let doc = Doc { paras: paras.to_vec(), doc_id: None, raw_namespaces: Vec::new(), threads: Vec::new() };
    let mut v = doc_json(&doc);
    let content = v.get_mut("content").map(Value::take).unwrap_or(Value::Array(vec![]));
    json!({ "content": content, "openStart": 0, "openEnd": 0 })
}

/// A ProseMirror slice (or doc) JSON back to paragraphs. Open slices are
/// read the same way: their nodes are complete in the JSON.
pub fn paras_from_slice_json(v: &Value) -> Vec<Para> {
    let mut out = Vec::new();
    let mut report = NativeReport::default();
    for n in v.get("content").and_then(Value::as_array).into_iter().flatten() {
        // InNode borrows from its source text, so parse from a local string.
        let text = n.to_string();
        let Ok(node) = serde_json::from_str::<InNode>(&text) else { continue };
        match node.ty.as_ref() {
            // A slice cut from inside a paragraph holds bare inline nodes.
            "text" | "image" | "footnote" => {
                let wrapper = InNode { ty: "paragraph".into(), attrs: None, content: vec![node], text: None, marks: vec![] };
                read_block(&wrapper, &mut out, &mut report);
            }
            _ => read_block(&node, &mut out, &mut report),
        }
    }
    out
}
