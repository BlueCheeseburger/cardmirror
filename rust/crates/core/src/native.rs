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
use serde_json::{json, Map, Value};

use crate::model::*;
use crate::tablegrid::{Cell, Grid};

pub const FORMAT_ID: &str = "cardmirror-doc";
pub const FORMAT_VERSION: u64 = 1;

#[derive(Debug)]
pub enum NativeError {
    /// Zero bytes: usually a cloud "online only" placeholder.
    Empty,
    Gzip(String),
    Json(String),
    /// The `format` identifier is missing or someone else's.
    NotCardMirror(String),
    MissingVersion,
    TooNew(u64),
    MissingDoc,
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NativeError::Empty => write!(
                f,
                "This file is empty or hasn’t finished downloading. If it lives in Dropbox or iCloud Drive, it may be set to “online only” — make it available offline (in Finder, right-click → Make available offline / Download Now), then open it again."
            ),
            NativeError::Gzip(e) => write!(f, "the .cmir file is damaged (gzip: {e})"),
            NativeError::Json(e) => write!(f, "Not a CardMirror file: failed to parse JSON ({e})."),
            NativeError::NotCardMirror(fmt) => write!(f, "Not a CardMirror file: missing or unrecognized format identifier ({fmt})."),
            NativeError::MissingVersion => write!(f, "CardMirror file is missing formatVersion."),
            NativeError::TooNew(v) => write!(
                f,
                "CardMirror file uses formatVersion {v}, which is newer than this build supports (max {FORMAT_VERSION}). Update CardMirror to read this file."
            ),
            NativeError::MissingDoc => write!(f, "CardMirror file is missing its doc field."),
        }
    }
}

impl std::error::Error for NativeError {}

/// What reading couldn't carry over.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NativeReport {
    /// Comment threads in the file.
    pub threads: usize,
    /// Node types skipped.
    pub skipped: Vec<String>,
    /// Every element reading left out, with the start of its text: what
    /// saving this file back would lose (the Repair offer lists them).
    pub dropped: Vec<Dropped>,
    /// Kinds of text formatting this version doesn't know (each once): a
    /// newer CardMirror's, which saving this file back would also lose.
    pub unknown_marks: Vec<Dropped>,
    /// Headings that had no id or a duplicate one and got a fresh id.
    pub ids_repaired: usize,
    /// Linked copies / live views read so far (moved into the Doc).
    #[doc(hidden)]
    pub zones: Vec<Zone>,
}

/// One element left out on reading (`DroppedNode` in `schema/salvage.ts`).
#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    pub ty: String,
    /// First ~80 chars of its text; empty when it held none.
    pub text_preview: String,
}

/// Parsed file: the doc plus envelope fields we carry through untouched.
pub struct NativeFile {
    pub doc: Doc,
    pub report: NativeReport,
}

pub fn parse_native(bytes: &[u8]) -> Result<NativeFile, NativeError> {
    if bytes.is_empty() {
        return Err(NativeError::Empty);
    }
    let text = if bytes.starts_with(&[0x1F, 0x8B]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(bytes).read_to_string(&mut s).map_err(|e| NativeError::Gzip(e.to_string()))?;
        s
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let env: InEnvelope = serde_json::from_str(&text).map_err(|e| NativeError::Json(e.to_string()))?;
    if env.format.as_deref() != Some(FORMAT_ID) {
        return Err(NativeError::NotCardMirror(env.format.as_deref().unwrap_or("undefined").to_string()));
    }
    let Some(ver) = env.format_version else { return Err(NativeError::MissingVersion) };
    if ver > FORMAT_VERSION {
        return Err(NativeError::TooNew(ver));
    }
    if env.doc.is_none() {
        return Err(NativeError::MissingDoc);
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
    // `stampMissingHeadingIds` + `dedupeHeadingIds`: a heading with no id
    // already got one from `Para::new`; an empty id gets one here, and a
    // repeated id is re-minted on its later occurrences (first wins).
    let mut seen = std::collections::HashSet::new();
    for p in paras.iter_mut().filter(|p| p.kind.is_heading()) {
        match &p.id {
            Some(id) if !id.is_empty() && seen.insert(id.clone()) => {}
            _ => {
                let id = new_heading_id();
                seen.insert(id.clone());
                p.id = Some(id);
                report.ids_repaired += 1;
            }
        }
    }
    let mut doc = Doc::new(paras);
    doc.doc_id = env.doc_id;
    doc.threads = threads;
    doc.zones = std::mem::take(&mut report.zones);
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

fn text_of(n: &InNode, out: &mut String) {
    if let Some(t) = &n.text {
        out.push_str(t);
    }
    for c in &n.content {
        text_of(c, out);
    }
}

/// Record a node left out on reading, with its text preview.
fn note_dropped(report: &mut NativeReport, n: &InNode) {
    note_skipped(report, &n.ty);
    let mut t = String::new();
    text_of(n, &mut t);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    report.dropped.push(Dropped { ty: n.ty.to_string(), text_preview: t.chars().take(80).collect() });
}

/// Record a kind of text formatting this version doesn't know, once each,
/// with a preview of the first text that has it.
fn note_unknown_mark(report: &mut NativeReport, ty: &str, n: &InNode) {
    if report.unknown_marks.iter().any(|d| d.ty == ty) {
        return;
    }
    let mut t = String::new();
    text_of(n, &mut t);
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    report.unknown_marks.push(Dropped { ty: ty.to_string(), text_preview: t.chars().take(80).collect() });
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
        "transclusion_ref" | "self_ref" => {
            let start = out.len();
            for c in &n.content {
                read_block(c, out, report);
            }
            let mut z: Zone = n.attrs.clone().and_then(|a| serde_json::from_value(a).ok()).unwrap_or_default();
            z.live_view = n.ty == "self_ref";
            z.id = report.zones.iter().map(|z| z.id).max().unwrap_or(0) + 1;
            // A zone is live only in its own document: nested zones are plain.
            for p in &mut out[start..] {
                p.zone = Some(z.id);
            }
            if out.len() > start {
                report.zones.push(z);
            }
        }
        "table" => {
            let raw = serde_json::to_string(n).ok();
            if let Some(g) = read_table(n, report) {
                out.push(Para::table(None, raw, g));
            }
        }
        _ => note_dropped(report, n),
    }
}

/// A `table` node as a grid. What it can't hold stays in the node's own JSON,
/// which is what saves until the table is edited.
fn read_table(n: &InNode, report: &mut NativeReport) -> Option<Grid> {
    let num = |a: Option<&Value>, k: &str| a.and_then(|a| a.get(k)).and_then(Value::as_u64).unwrap_or(1).clamp(1, 1000) as u16;
    let text = |a: Option<&Value>, k: &str| a.and_then(|a| a.get(k)).and_then(Value::as_str).map(str::to_string);
    let mut widths: Vec<Vec<u32>> = Vec::new();
    let rows = n
        .content
        .iter()
        .map(|row| {
            row.content
                .iter()
                .map(|cell| {
                    let a = cell.attrs.as_ref();
                    let mut lost = NativeReport::default();
                    let paras = cell.content.iter().map(|p| read_para(p, Kind::Normal, &mut lost)).collect();
                    for d in lost.unknown_marks {
                        if !report.unknown_marks.iter().any(|x| x.ty == d.ty) {
                            report.unknown_marks.push(d);
                        }
                    }
                    let (cs, rs) = (num(a, "colspan"), num(a, "rowspan"));
                    widths.push(a.and_then(|a| a.get("colwidth")).and_then(Value::as_array).map(|w| w.iter().map(|w| w.as_f64().unwrap_or(0.0).max(0.0) as u32).collect()).unwrap_or_default());
                    (Cell { header: cell.ty == "table_header", tc_pr: text(a, "rawTcPr"), json: serde_json::to_string(&cell.content).ok(), ..Cell::of(paras) }, cs, rs)
                })
                .collect()
        })
        .collect();
    let mut g = Grid::place(rows)?;
    g.tbl_pr = text(n.attrs.as_ref(), "rawTblPr");
    let mut cols = vec![0u32; g.cols()];
    for ((_, c, _), w) in g.each().zip(widths) {
        for (k, w) in w.into_iter().enumerate() {
            if let Some(x) = cols.get_mut(c + k).filter(|x| **x == 0) {
                *x = w;
            }
        }
    }
    if cols.iter().any(|w| *w > 0) {
        g.widths = cols;
    }
    Some(g)
}

impl NativeReport {
    /// Reading left nothing out that saving over the file would lose.
    pub fn whole(&self) -> bool {
        self.dropped.is_empty() && self.unknown_marks.is_empty()
    }
}

#[cfg(test)]
pub fn table_from_json(json: &str) -> Option<Grid> {
    read_table(&serde_json::from_str::<InNode>(json).ok()?, &mut NativeReport::default())
}

fn read_para(n: &InNode, kind: Kind, report: &mut NativeReport) -> Para {
    let mut runs = Vec::with_capacity(n.content.len());
    for c in &n.content {
        match c.ty.as_ref() {
            // A line break inside a paragraph is `\n` in the file, U+2028 here.
            "text" => runs.push(Run::new(c.text.as_deref().unwrap_or("").replace('\n', "\u{2028}"), read_marks(c, report))),
            "footnote" => {
                let a = c.attrs.as_ref();
                let endnote = a.and_then(|a| a.get("kind")).and_then(Value::as_str) == Some("endnote");
                let content = a.and_then(|a| a.get("content")).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                runs.push(Run::note(Note { endnote, content }, read_marks(c, report)));
            }
            "image" => match read_image(c.attrs.as_ref()) {
                Some(img) => runs.push(Run::image(img, read_marks(c, report))),
                None => note_dropped(report, c),
            },
            // The (dormant) atom form of a reading marker reads as the red
            // `Marked h:mm` run it stands for, as the TS exporter writes it.
            "reading_marker" => {
                let time = c.attrs.as_ref().and_then(|a| a.get("time")).and_then(Value::as_str).unwrap_or("");
                let mut marks = read_marks(c, report);
                marks.color = Some(crate::edit::READING_MARKER_COLOR.into());
                runs.push(Run::new(format!("Marked {time}"), marks));
            }
            _ => note_dropped(report, c),
        }
    }
    let mut p = Para::new(kind, runs);
    if let Some(a) = &n.attrs {
        if kind.is_heading() {
            if let Some(id) = a.get("id").and_then(Value::as_str) {
                p.id = Some(id.to_string());
            }
            p.starred = a.get("starred").and_then(Value::as_bool).unwrap_or(false);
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

fn read_marks(n: &InNode, report: &mut NativeReport) -> Marks {
    let mut m = Marks::default();
    for mk in &n.marks {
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
            "pilcrow_marker" => m.pilcrow = true,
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
            // Formatting from a newer CardMirror: saving would lose it.
            ty => note_unknown_mark(report, ty, n),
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
        text: Cow<'a, str>,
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
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    starred: bool,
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
    let mut content = block_nodes(&doc.paras, &doc.zones, true);
    if content.is_empty() {
        content.push(OutNode::Node { ty: "paragraph", attrs: None, content: vec![] });
    }
    OutNode::Node { ty: "doc", attrs: None, content }
}

/// Paragraphs → block nodes: cards regrouped (`assembleDoc`), and runs of
/// paragraphs in one zone wrapped in their `transclusion_ref` / `self_ref`
/// when `zones_live` (inside a zone, or for hashing, they're plain).
fn block_nodes<'a>(ps: &'a [Para], zones: &'a [Zone], zones_live: bool) -> Vec<OutNode<'a>> {
    let mut content = Vec::with_capacity(ps.len());
    let mut i = 0;
    while i < ps.len() {
        let p = &ps[i];
        if zones_live {
            if let Some(z) = p.zone.and_then(|id| zones.iter().find(|z| z.id == id)) {
                let mut end = i + 1;
                while end < ps.len() && ps[end].zone == p.zone {
                    end += 1;
                }
                let kids = block_nodes(&ps[i..end], zones, false);
                let ty = if z.live_view { "self_ref" } else { "transclusion_ref" };
                let attrs = if z.live_view {
                    serde_json::json!({ "source_heading_id": z.source_heading_id, "source_label": z.source_label })
                } else {
                    serde_json::to_value(z).unwrap_or(Value::Null)
                };
                content.push(OutNode::Owned(serde_json::json!({ "type": ty, "attrs": attrs, "content": serde_json::to_value(&kids).unwrap_or(Value::Null) })));
                i = end;
                continue;
            }
        }
        match p.kind {
            Kind::Tag | Kind::Analytic => {
                let mut end = i + 1;
                while end < ps.len()
                    && matches!(ps[end].kind, Kind::Normal | Kind::Undertag | Kind::Raw)
                    && (!zones_live || ps[end].zone == p.zone)
                {
                    end += 1;
                }
                let mut kids = vec![para_node(p, if p.kind == Kind::Tag { "tag" } else { "analytic" })];
                for q in &ps[i + 1..end] {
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
                i = end;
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
    content
}

// ---------- linked-copy hashes (src/editor/transclusion.ts) ----------

/// `contentHash`: of a zone's children as ProseMirror would serialize them
/// (every attribute, defaults included), so both apps agree on "edited".
pub fn content_hash(paras: &[Para]) -> String {
    hash_fragment(paras, false)
}

/// `idIndependentHash`: the same with heading ids blanked (divergence).
pub fn shape_hash(paras: &[Para]) -> String {
    hash_fragment(paras, true)
}

fn hash_fragment(paras: &[Para], strip_ids: bool) -> String {
    if paras.is_empty() {
        return "empty".into();
    }
    let nodes = block_nodes(paras, &[], false);
    let mut v = serde_json::to_value(&nodes).unwrap_or(Value::Null);
    fill_defaults(&mut v, strip_ids);
    to_base36(cyrb53(&stable_stringify(&v)))
}

/// Fill in every schema default attribute (PM `toJSON` shape) in place.
pub fn fill_defaults_pub(v: &mut Value) {
    fill_defaults(v, false);
}

/// Give every node and mark the schema's full attribute set, as PM's
/// `toJSON` does.
fn fill_defaults(v: &mut Value, strip_ids: bool) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| fill_defaults(x, strip_ids)),
        Value::Object(o) => {
            if let Some(ty) = o.get("type").and_then(Value::as_str).map(str::to_string) {
                // Node and mark names don't overlap in the schema.
                let defs = node_defaults(&ty).or_else(|| mark_defaults(&ty));
                if let Some(defs) = defs {
                    if let Value::Object(d) = defs {
                        if !d.is_empty() {
                            let attrs = o.entry("attrs").or_insert_with(|| Value::Object(Map::new()));
                            if let Value::Object(am) = attrs {
                                for (k, dv) in d {
                                    am.entry(k).or_insert(dv);
                                }
                                if strip_ids && am.contains_key("id") {
                                    am.insert("id".into(), Value::String(String::new()));
                                }
                            }
                        }
                    }
                }
            }
            for (_, x) in o.iter_mut() {
                fill_defaults(x, strip_ids);
            }
        }
        _ => {}
    }
}

fn node_defaults(ty: &str) -> Option<Value> {
    let heading = json!({ "id": null, "starred": false, "indent": 0, "spacing": null });
    Some(match ty {
        "pocket" | "hat" | "tag" | "analytic" => heading,
        "block" => json!({ "id": null, "starred": false, "indent": 0, "spacing": null, "numRestart": true }),
        "card" | "analytic_unit" => json!({ "numRole": "none", "numRestart": false }),
        "undertag" | "cite_paragraph" | "card_body" => json!({ "indent": 0, "spacing": null }),
        "paragraph" => json!({ "alignment": null, "indent": 0, "spacing": null }),
        "table" => json!({ "rawTblPr": null }),
        "table_row" | "text" | "doc" => json!({}),
        "table_cell" | "table_header" => json!({ "colspan": 1, "rowspan": 1, "colwidth": null, "rawTcPr": null }),
        "image" => json!({ "data": "", "contentType": "image/png", "widthEmu": 0, "heightEmu": 0, "alt": "" }),
        "footnote" => json!({ "kind": "footnote", "content": [] }),
        _ => return None,
    })
}

fn mark_defaults(ty: &str) -> Option<Value> {
    Some(match ty {
        "font_size" => json!({ "halfPoints": 22, "origin": null }),
        "link" => json!({ "href": "" }),
        "shading" => json!({ "color": "D2D2D2" }),
        "highlight" => json!({ "color": "yellow" }),
        "font_color" => json!({ "color": "000000", "role": null }),
        "font_family" => json!({ "name": "" }),
        "comment_range" => json!({ "threadId": "" }),
        "cite_mark" | "underline_mark" | "underline_direct" | "emphasis_mark" | "undertag_mark" | "analytic_mark"
        | "pilcrow_marker" | "bold" | "bold_off" | "italic" | "strikethrough" | "superscript" | "subscript" => json!({}),
        _ => return None,
    })
}

/// `stableStringify`: JSON with object keys sorted.
pub fn stable_stringify(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(stable_stringify).collect::<Vec<_>>().join(",")),
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys.iter().map(|k| format!("{}:{}", serde_json::to_string(k).unwrap(), stable_stringify(&o[*k]))).collect();
            format!("{{{}}}", parts.join(","))
        }
        other => serde_json::to_string(other).unwrap(),
    }
}

/// `cyrb53` over UTF-16 code units, as JavaScript computes it.
pub fn cyrb53(s: &str) -> u64 {
    let mut h1: u32 = 0xdeadbeef;
    let mut h2: u32 = 0x41c6ce57;
    for ch in s.encode_utf16() {
        let c = ch as u32;
        h1 = (h1 ^ c).wrapping_mul(2654435761);
        h2 = (h2 ^ c).wrapping_mul(1597334677);
    }
    h1 = (h1 ^ (h1 >> 16)).wrapping_mul(2246822507);
    h1 ^= (h2 ^ (h2 >> 13)).wrapping_mul(3266489909);
    h2 = (h2 ^ (h2 >> 16)).wrapping_mul(2246822507);
    h2 ^= (h1 ^ (h1 >> 13)).wrapping_mul(3266489909);
    ((h2 & 2097151) as u64) * 4294967296 + h1 as u64
}

fn to_base36(mut n: u64) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut s = Vec::new();
    while n > 0 {
        let d = (n % 36) as u8;
        s.push(if d < 10 { b'0' + d } else { b'a' + d - 10 });
        n /= 36;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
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
    let Some(g) = p.grid.as_deref() else { return OutNode::Owned(json!({ "type": "table", "content": [] })) };
    let mut rows: Vec<Vec<Value>> = vec![Vec::new(); g.rows()];
    // Covered cells are simply absent, as ProseMirror leaves them out.
    for (r, c, cell) in g.each() {
        let (cs, rs) = g.spans[r][c];
        let w: Vec<u32> = g.widths.iter().skip(c).take(cs as usize).copied().collect();
        let width = (w.len() == cs as usize && w.iter().all(|w| *w > 0)).then_some(w);
        let kept = cell.json.as_deref().and_then(|j| serde_json::from_str::<Value>(j).ok());
        let content = kept.unwrap_or_else(|| cell.paras.iter().map(|p| serde_json::to_value(para_node(p, "paragraph")).unwrap_or_default()).collect());
        rows[r].push(json!({
            "type": if cell.header { "table_header" } else { "table_cell" },
            "attrs": { "colspan": cs, "rowspan": rs, "colwidth": width, "rawTcPr": cell.tc_pr },
            "content": content,
        }));
    }
    let rows: Vec<Value> = rows.into_iter().map(|r| json!({ "type": "table_row", "content": r })).collect();
    OutNode::Owned(json!({ "type": "table", "attrs": { "rawTblPr": g.tbl_pr }, "content": rows }))
}

fn para_node<'a>(p: &'a Para, ty: &'static str) -> OutNode<'a> {
    let mut a = OutAttrs::default();
    if p.kind.is_heading() {
        a.id = Some(match &p.id {
            Some(id) => std::borrow::Cow::Borrowed(id.as_str()),
            None => std::borrow::Cow::Owned(new_heading_id()),
        });
    }
    a.starred = p.kind.is_heading() && p.starred;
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
    let has_attrs = a.id.is_some() || a.starred || a.indent > 0 || a.spacing.is_some() || a.alignment.is_some() || a.num_restart.is_some();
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
            (None, None) => OutNode::Text { ty: "text", marks: out_marks(&r.marks), text: if r.text.contains('\u{2028}') { Cow::Owned(r.text.replace('\u{2028}', "\n")) } else { Cow::Borrowed(&r.text) } },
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
    if m.pilcrow {
        push("pilcrow_marker", None);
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
    let mut ps = paras.to_vec();
    ps.iter_mut().for_each(|p| p.zone = None);
    let doc = Doc { paras: ps, doc_id: None, raw_namespaces: Vec::new(), threads: Vec::new(), zones: Vec::new() };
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

#[cfg(test)]
mod table_span_tests {
    use super::*;

    #[test]
    fn a_line_break_in_a_paragraph_is_saved_as_the_other_edition_writes_it() {
        let p = Para::text_para(Kind::Normal, "one\u{2028}two");
        let out = serde_json::to_value(para_node(&p, "paragraph")).unwrap();
        assert_eq!(out["content"][0]["text"], "one\ntwo");
        let back = read_para(&serde_json::from_str(&out.to_string()).unwrap(), Kind::Normal, &mut NativeReport::default());
        assert_eq!(back.text(), "one\u{2028}two");
    }

    #[test]
    fn merged_cells_survive_a_cmir_round_trip() {
        let mut g = Grid::plain((0..3).map(|r| (0..3).map(|c| format!("{r}{c}")).collect()).collect());
        g.merge(0, 0, false).unwrap();
        g.merge(1, 2, true).unwrap();
        let p = Para::table(None, None, g.clone());
        let json = match table_node(&p) {
            OutNode::Owned(v) => v.to_string(),
            _ => panic!("rebuilt"),
        };
        assert_eq!(table_from_json(&json).unwrap(), g);
    }
}
