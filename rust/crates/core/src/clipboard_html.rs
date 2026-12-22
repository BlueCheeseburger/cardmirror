//! Clipboard HTML for a copy, as the desktop writes it
//! (`src/editor/clipboard-slice.ts` + `clipboard-styles.ts`).
//!
//! The markup is the schema's own DOM (`pmd-*` classes, `data-*`
//! attributes, the `data-pm-slice` header), so a paste into either
//! CardMirror rebuilds the same document. On top of it the copier's display
//! look is frozen in as inline styles (sizes, fonts, underlines, boxes,
//! highlight colours, always the light palette), so Word, Google Docs or an
//! email show the cards the way they looked here. Like the desktop, it
//! never writes a property the schema's parser reads back as formatting
//! (`font-weight`, `font-style`, line-through, `vertical-align`,
//! `padding-left`, or `text-align` on a paragraph that has none).

use serde_json::Value;

use crate::model::{Doc, Kind, Para, Thread};
use crate::Pos;
use crate::native::slice_json;

/// The display settings the frozen styles come from
/// (`FrozenAppearance`: `displaySizes`, `displayColors`,
/// `displayTypography`, `bodyFont`). Defaults are the desktop's.
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub normal: f32,
    pub pocket: f32,
    pub hat: f32,
    pub block: f32,
    pub tag: f32,
    pub analytic: f32,
    pub cite: f32,
    pub underline: f32,
    pub emphasis: f32,
    pub undertag: f32,
    pub analytic_color: String,
    pub undertag_color: String,
    pub cite_underlined: bool,
    pub hat_underline_double: bool,
    pub emphasis_box: bool,
    pub emphasis_box_size: f32,
    pub pocket_box: bool,
    pub pocket_box_size: f32,
    /// Underline thickness in points; 0 = the browser's default.
    pub underline_size: f32,
    pub body_font: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            normal: 11.0,
            pocket: 26.0,
            hat: 22.0,
            block: 16.0,
            tag: 13.0,
            analytic: 13.0,
            cite: 13.0,
            underline: 11.0,
            emphasis: 11.0,
            undertag: 12.0,
            analytic_color: "#1F3864".into(),
            undertag_color: "#385623".into(),
            cite_underlined: false,
            hat_underline_double: true,
            emphasis_box: true,
            emphasis_box_size: 1.0,
            pocket_box: true,
            pocket_box_size: 2.25,
            underline_size: 0.0,
            body_font: "Times New Roman".into(),
        }
    }
}

/// HTML for whole copied nodes, as the desktop's command copies write it
/// (`serializeRangesForClipboard`: Copy Current Heading, Copy Matching
/// Cite, Create Reference, the outline's copy). No slice header.
pub fn clipboard_html(paras: &[Para], threads: &[Thread], app: &Appearance) -> String {
    if paras.is_empty() {
        return String::new();
    }
    let content = slice_json(paras)["content"].as_array().cloned().unwrap_or_default();
    render(content, None, threads, app)
}

/// HTML for a text selection `[from, to)`, as the desktop's own copy
/// writes it: ProseMirror's `doc.slice(from, to)` (cut at the deepest node
/// both ends share, open on both sides) through `serializeForClipboard`.
/// A paste into either CardMirror then merges the ends into the paragraphs
/// they land in.
pub fn selection_html(doc: &Doc, from: Pos, to: Pos, app: &Appearance) -> String {
    match cut(doc, from, to) {
        Some((content, open)) => render(content, Some(open), &doc.threads, app),
        None => String::new(),
    }
}

/// HTML for whole paragraphs that aren't in the document as such (the table
/// a selection of cells makes).
pub fn paras_html(paras: &[Para], threads: &[Thread], app: &Appearance) -> String {
    let content = slice_json(paras)["content"].as_array().cloned().unwrap_or_default();
    render(content, Some((0, 0)), threads, app)
}

/// HTML for several ranges (a shadow selection's matches), concatenated in
/// order with no slice header, as `serializeRangesForClipboard` writes them.
pub fn ranges_html(doc: &Doc, ranges: &[(Pos, Pos)], app: &Appearance) -> String {
    ranges.iter().filter_map(|&(a, b)| cut(doc, a, b)).map(|(content, _)| render(content, None, &doc.threads, app)).collect()
}

/// `doc.slice(from, to)`: the cut content and its (openStart, openEnd).
fn cut(doc: &Doc, from: Pos, to: Pos) -> Option<(Vec<Value>, (usize, usize))> {
    let (from, to) = (from.min(to), from.max(to));
    let paras = doc.slice(from, to);
    if paras.is_empty() || (from == to) {
        return None;
    }
    if from.para == to.para && paras[0].kind != Kind::Raw {
        // One textblock: only its inline content, closed.
        let v = slice_json(&paras);
        let mut tb = &v["content"][0];
        while tb["content"][0]["content"].is_array() {
            tb = &tb["content"][0];
        }
        let inline = tb["content"].as_array().cloned().unwrap_or_default();
        return Some((inline, (0, 0)));
    }
    let (hf, ht) = (container_head(doc, from.para), container_head(doc, to.para));
    let depth = |p: usize, h: Option<usize>| if doc.paras[p].kind == Kind::Raw { 0 } else if h.is_some() { 2 } else { 1 };
    // Copy the container's heading in front when the cut starts inside a
    // card's body, so the slice keeps the card (and its attributes) open.
    let lead = match hf {
        Some(h) if h != from.para => {
            let mut v = vec![doc.paras[h].clone()];
            v.extend(paras.iter().cloned());
            v
        }
        _ => paras.clone(),
    };
    let mut content = slice_json(&lead)["content"].as_array().cloned().unwrap_or_default();
    if matches!(hf, Some(h) if h != from.para) {
        if let Some(kids) = content.first_mut().and_then(|c| c.get_mut("content")).and_then(Value::as_array_mut) {
            kids.remove(0);
        }
    }
    if hf.is_some() && hf == ht {
        // Both ends in one card: the cut is the card's children.
        let kids = content.first().and_then(|c| c["content"].as_array()).cloned().unwrap_or_default();
        return Some((kids, (1, 1)));
    }
    Some((content, (depth(from.para, hf), depth(to.para, ht))))
}

/// The Tag / Analytic heading of the card or analytic unit holding
/// paragraph `i` (itself for the heading), as `doc_json` groups them.
fn container_head(doc: &Doc, i: usize) -> Option<usize> {
    let mut j = i;
    loop {
        match doc.paras[j].kind {
            Kind::Tag | Kind::Analytic => return Some(j),
            Kind::Normal | Kind::Undertag | Kind::Raw if j > 0 => j -= 1,
            _ => return None,
        }
    }
}

/// Serialize `content`; `open` = a selection slice's (openStart, openEnd),
/// written as the `data-pm-slice` header after `serializeForClipboard`
/// peels single-child wrappers into its context.
fn render(mut content: Vec<Value>, open: Option<(usize, usize)>, threads: &[Thread], app: &Appearance) -> String {
    let (mut open_start, mut open_end) = open.unwrap_or((0, 0));
    let mut context: Vec<Value> = Vec::new();
    while open_start > 1 && open_end > 1 && content.len() == 1 && content[0]["content"].as_array().map_or(0, Vec::len) == 1 {
        open_start -= 1;
        open_end -= 1;
        let node = content.remove(0);
        context.push(Value::String(node["type"].as_str().unwrap_or("").to_string()));
        context.push(node.get("attrs").cloned().unwrap_or(Value::Null));
        content = node["content"].as_array().cloned().unwrap_or_default();
    }
    let mut out: Vec<Html> = Vec::new();
    if content.first().is_some_and(|k| matches!(k["type"].as_str(), Some("text" | "image" | "footnote"))) {
        serialize_inline(&content, threads, &mut out);
    } else {
        for n in &content {
            serialize_node(n, threads, &mut out);
        }
    }
    for h in &mut out {
        freeze(h, app, None);
    }
    if let Some(Html::El(first)) = out.first_mut().filter(|_| open.is_some()) {
        let ctx = serde_json::to_string(&context).unwrap_or_else(|_| "[]".into());
        first.header = Some(format!("{open_start} {open_end} {ctx}"));
    }
    let mut s = String::new();
    for h in &out {
        h.write(&mut s);
    }
    s
}

// ---------- a tiny DOM ----------

enum Html {
    El(El),
    Text(String),
}

struct El {
    tag: &'static str,
    attrs: Vec<(String, String)>,
    style: Vec<(String, String)>,
    kids: Vec<Html>,
    /// `data-pm-slice`, set after the styles (so written after them).
    header: Option<String>,
}

impl El {
    fn new(tag: &'static str) -> El {
        El { tag, attrs: Vec::new(), style: Vec::new(), kids: Vec::new(), header: None }
    }
    fn attr(mut self, k: &str, v: impl Into<String>) -> El {
        self.attrs.push((k.into(), v.into()));
        self
    }
    /// An inline `style` from a toDOM spec.
    fn css(mut self, s: &str) -> El {
        for decl in s.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                let (k, v) = (k.trim(), v.trim());
                if !k.is_empty() {
                    self.style.push((k.into(), v.into()));
                }
            }
        }
        self
    }
    fn class(&self) -> &str {
        self.attrs.iter().find(|(k, _)| k == "class").map_or("", |(_, v)| v.as_str())
    }
    fn has_class(&self, c: &str) -> bool {
        self.class().split_whitespace().any(|x| x == c)
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    /// `freezeStylesInto`'s `set`: never overwrite a property toDOM wrote.
    fn set(&mut self, prop: &str, value: impl Into<String>) {
        if !self.style.iter().any(|(k, _)| k == prop) {
            self.style.push((prop.into(), value.into()));
        }
    }
}

const VOID: &[&str] = &["img", "br"];

impl Html {
    fn write(&self, out: &mut String) {
        match self {
            Html::Text(t) => escape(t, false, out),
            Html::El(e) => {
                out.push('<');
                out.push_str(e.tag);
                let mut attrs: Vec<(String, String)> = e.attrs.clone();
                if !e.style.is_empty() {
                    let css: Vec<String> = e.style.iter().map(|(k, v)| format!("{k}: {v};")).collect();
                    let css = css.join(" ");
                    match attrs.iter_mut().find(|(k, _)| k == "style") {
                        Some(a) => a.1 = css,
                        None => attrs.push(("style".into(), css)),
                    }
                }
                if let Some(h) = &e.header {
                    attrs.push(("data-pm-slice".into(), h.clone()));
                }
                for (k, v) in &attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape(v, true, out);
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&e.tag) {
                    return;
                }
                for k in &e.kids {
                    k.write(out);
                }
                out.push_str("</");
                out.push_str(e.tag);
                out.push('>');
            }
        }
    }
}

fn escape(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '"' if attr => out.push_str("&quot;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

// ---------- the schema's toDOM ----------

/// Mark rank (schema order): marks nest outermost-first in this order.
const MARK_ORDER: &[&str] = &[
    "font_size", "cite_mark", "underline_mark", "underline_direct", "emphasis_mark", "undertag_mark", "analytic_mark",
    "pilcrow_marker", "bold", "bold_off", "italic", "strikethrough", "superscript", "subscript", "link", "shading",
    "highlight", "font_color", "font_family", "comment_range",
];

/// `HIGHLIGHT_BAND`.
fn highlight_band(c: &str) -> &'static str {
    match c {
        "yellow" | "green" | "cyan" | "magenta" | "red" | "lightGray" | "white" => "light",
        "blue" | "darkBlue" | "darkCyan" | "darkGreen" | "darkMagenta" | "darkRed" | "darkYellow" | "darkGray" | "black" => "dark",
        _ => "none",
    }
}

/// `colorBand`: perceived luminance below 0.4 is dark.
fn color_band(hex: &str) -> &'static str {
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return "dark";
    }
    let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64;
    let lum = (0.299 * ch(0) + 0.587 * ch(2) + 0.114 * ch(4)) / 255.0;
    if lum < 0.4 { "dark" } else { "light" }
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get("attrs").and_then(|a| a.get(k)).and_then(Value::as_str)
}

fn num(v: &Value, k: &str) -> f64 {
    v.get("attrs").and_then(|a| a.get(k)).and_then(Value::as_f64).unwrap_or(0.0)
}

/// JS `String(number)` for the values we print (integers, or short decimals).
fn js_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}

fn indent_style(n: &Value) -> Option<String> {
    let i = num(n, "indent");
    (i > 0.0).then(|| format!("padding-left: {}px", js_num(i / 15.0)))
}

fn heading(tag: &'static str, class: &str, n: &Value) -> El {
    let mut e = El::new(tag).attr("class", class).attr("data-id", s(n, "id").unwrap_or(""));
    if let Some(st) = indent_style(n) {
        e = e.attr("style", "").css(&st);
    }
    e
}

/// `intrinsicHeightStyle` (cards and analytic units).
fn intrinsic_height(n: &Value) -> String {
    fn text_len(n: &Value) -> usize {
        if let Some(t) = n["text"].as_str() {
            return t.encode_utf16().count();
        }
        if n["type"] == "image" || n["type"] == "footnote" {
            return 0;
        }
        n["content"].as_array().map_or(0, |k| k.iter().map(text_len).sum())
    }
    let chars = text_len(n) as f64;
    let paras = n["content"].as_array().map_or(0, Vec::len) as f64;
    let est = ((chars / 95.0) * 21.0 + paras * 8.0 + 24.0).round().max(40.0);
    format!("contain-intrinsic-height: auto {}px", js_num(est))
}

fn block_el(n: &Value) -> Option<El> {
    let ty = n["type"].as_str()?;
    Some(match ty {
        "pocket" => heading("h1", "pmd-pocket", n),
        "hat" => heading("h2", "pmd-hat", n),
        "block" => {
            let e = heading("h3", "pmd-block", n);
            if n.get("attrs").and_then(|a| a.get("numRestart")) == Some(&Value::Bool(false)) { e.attr("data-num-restart", "false") } else { e }
        }
        "tag" => heading("h4", "pmd-tag", n),
        "analytic" => heading("p", "pmd-analytic", n),
        "card" | "analytic_unit" => {
            let class = if ty == "card" { "pmd-card" } else { "pmd-analytic-unit" };
            let mut e = El::new("div").attr("class", class).attr("style", "").css(&intrinsic_height(n));
            if let Some(r) = s(n, "numRole").filter(|r| *r != "none") {
                e = e.attr("data-num-role", r);
            }
            if n.get("attrs").and_then(|a| a.get("numRestart")) == Some(&Value::Bool(true)) {
                e = e.attr("data-num-restart", "true");
            }
            e
        }
        "cite_paragraph" | "card_body" | "undertag" => {
            let class = match ty {
                "cite_paragraph" => "pmd-cite-para",
                "card_body" => "pmd-card-body",
                _ => "pmd-undertag",
            };
            let mut e = El::new("p").attr("class", class);
            if let Some(st) = indent_style(n) {
                e = e.attr("style", "").css(&st);
            }
            e
        }
        "paragraph" => {
            let mut styles = Vec::new();
            if let Some(a) = s(n, "alignment") {
                styles.push(format!("text-align: {a}"));
            }
            if let Some(st) = indent_style(n) {
                styles.push(st);
            }
            let mut e = El::new("p");
            if !styles.is_empty() {
                e = e.attr("style", "").css(&styles.join("; "));
            }
            e
        }
        "table" => El::new("table").attr("class", "pmd-table"),
        "table_row" => El::new("tr"),
        "table_cell" | "table_header" => {
            let mut e = El::new(if ty == "table_cell" { "td" } else { "th" });
            let (c, r) = (num(n, "colspan"), num(n, "rowspan"));
            if c > 1.0 {
                e = e.attr("colspan", js_num(c));
            }
            if r > 1.0 {
                e = e.attr("rowspan", js_num(r));
            }
            let widths: Vec<String> = n["attrs"]["colwidth"].as_array().into_iter().flatten().filter_map(Value::as_f64).map(js_num).collect();
            if !widths.is_empty() {
                e = e.attr("data-colwidth", widths.join(","));
            }
            e
        }
        _ => El::new("p"),
    })
}

fn mark_el(m: &Value, threads: &[Thread]) -> Option<El> {
    let ty = m["type"].as_str()?;
    Some(match ty {
        "font_size" => {
            let hp = m.get("attrs").and_then(|a| a.get("halfPoints")).and_then(Value::as_f64).unwrap_or(22.0);
            let pt = js_num(hp / 2.0);
            El::new("span").attr("style", "").css(&format!("font-size: {pt}pt; --pmd-run-font-size: {pt}pt")).attr("data-half-points", js_num(hp))
        }
        "cite_mark" => El::new("span").attr("class", "pmd-cite"),
        "underline_mark" => El::new("span").attr("class", "pmd-underline"),
        "underline_direct" => El::new("u"),
        "emphasis_mark" => El::new("span").attr("class", "pmd-emphasis"),
        "undertag_mark" => El::new("span").attr("class", "pmd-undertag-mark"),
        "analytic_mark" => El::new("span").attr("class", "pmd-analytic-mark"),
        "pilcrow_marker" => El::new("span").attr("class", "pmd-pilcrow"),
        "bold" => El::new("strong"),
        "bold_off" => El::new("span").attr("data-bold-off", "true").attr("style", "").css("font-weight: normal"),
        "italic" => El::new("em"),
        "strikethrough" => El::new("s"),
        "superscript" => El::new("sup"),
        "subscript" => El::new("sub"),
        "link" => El::new("a").attr("href", s(m, "href").unwrap_or("")),
        "shading" => {
            let c = s(m, "color").unwrap_or("D2D2D2");
            El::new("span").attr("style", "").css(&format!("background-color: #{c}; --sh: #{c}")).attr("data-shading", c).attr("data-shading-band", color_band(c))
        }
        "highlight" => {
            let c = s(m, "color").unwrap_or("yellow");
            El::new("span").attr("class", "pmd-highlight").attr("data-highlight", c).attr("data-highlight-band", highlight_band(c))
        }
        "font_color" => {
            let c = s(m, "color").unwrap_or("000000");
            let mut e = El::new("span").attr("data-color", c).attr("data-color-band", color_band(c));
            if s(m, "role") == Some("marker") {
                e = e.attr("data-role", "marker");
            }
            if c != "000000" {
                e = e.attr("style", "").css(&format!("color: #{c}"));
            }
            e
        }
        "font_family" => El::new("span").attr("data-font-family", s(m, "name").unwrap_or("")),
        "comment_range" => {
            // The thread rides along as JSON (`comment-clipboard.ts`'s
            // `data-pmd-thread`), so a paste elsewhere keeps the comment.
            let id = s(m, "threadId").unwrap_or("");
            let mut e = El::new("span").attr("class", "pmd-comment-range").attr("data-comment-id", id);
            if let Some(t) = threads.iter().find(|t| t.id == id) {
                e = e.attr("data-pmd-thread", serde_json::to_string(t).unwrap_or_default());
            }
            e
        }
        _ => return None,
    })
}

/// A leaf inline node's own DOM (text, image, footnote).
fn leaf(n: &Value) -> Html {
    match n["type"].as_str() {
        Some("image") => {
            let data = s(n, "data").unwrap_or("");
            let ct = s(n, "contentType").unwrap_or("image/png");
            let (w, h) = (num(n, "widthEmu"), num(n, "heightEmu"));
            let (wp, hp) = ((w / 9525.0).round(), (h / 9525.0).round());
            let renderable = matches!(ct, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/svg+xml");
            if !data.is_empty() && renderable {
                let mut e = El::new("img")
                    .attr("data-pmd-image", "")
                    .attr("src", format!("data:{ct};base64,{data}"))
                    .attr("alt", s(n, "alt").unwrap_or(""))
                    .attr("data-width-emu", js_num(w))
                    .attr("data-height-emu", js_num(h))
                    .attr("style", "")
                    .css("max-width: 100%; height: auto;");
                if wp > 0.0 {
                    e = e.attr("width", js_num(wp));
                }
                if hp > 0.0 {
                    e = e.attr("height", js_num(hp));
                }
                Html::El(e)
            } else {
                Html::Text(String::new())
            }
        }
        Some("footnote") => {
            let kind = s(n, "kind").unwrap_or("footnote");
            let content = n.get("attrs").and_then(|a| a.get("content")).cloned().unwrap_or(Value::Array(vec![]));
            Html::El(
                El::new("sup")
                    .attr("class", format!("pmd-footnote-ref pmd-footnote-kind-{kind}"))
                    .attr("data-kind", kind)
                    .attr("data-content", serde_json::to_string(&content).unwrap_or_default()),
            )
        }
        _ => Html::Text(n["text"].as_str().unwrap_or("").to_string()),
    }
}

fn sorted_marks(n: &Value) -> Vec<&Value> {
    let mut ms: Vec<&Value> = n["marks"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    ms.sort_by_key(|m| MARK_ORDER.iter().position(|t| Some(*t) == m["type"].as_str()).unwrap_or(usize::MAX));
    ms
}

/// `DOMSerializer.serializeFragment`: marks shared with the previous inline
/// node stay open (outermost first), the rest close and reopen.
fn serialize_inline(kids: &[Value], threads: &[Thread], out: &mut Vec<Html>) {
    // The open mark stack: (mark JSON, element being filled).
    let mut stack: Vec<(Value, El)> = Vec::new();
    fn close_to(stack: &mut Vec<(Value, El)>, keep: usize, out: &mut Vec<Html>) {
        while stack.len() > keep {
            let (_, el) = stack.pop().unwrap();
            match stack.last_mut() {
                Some((_, parent)) => parent.kids.push(Html::El(el)),
                None => out.push(Html::El(el)),
            }
        }
    }
    for n in kids {
        let marks = sorted_marks(n);
        let mut keep = 0;
        while keep < stack.len() && keep < marks.len() && stack[keep].0 == *marks[keep] {
            keep += 1;
        }
        close_to(&mut stack, keep, out);
        for m in &marks[keep..] {
            if let Some(el) = mark_el(m, threads) {
                stack.push(((*m).clone(), el));
            }
        }
        let node = leaf(n);
        match stack.last_mut() {
            Some((_, el)) => el.kids.push(node),
            None => out.push(node),
        }
    }
    close_to(&mut stack, 0, out);
}

fn serialize_node(n: &Value, threads: &[Thread], out: &mut Vec<Html>) {
    let Some(mut el) = block_el(n) else { return };
    let kids: Vec<Value> = n["content"].as_array().cloned().unwrap_or_default();
    let inline = kids.first().is_some_and(|k| matches!(k["type"].as_str(), Some("text" | "image" | "footnote")));
    if inline {
        serialize_inline(&kids, threads, &mut el.kids);
    } else {
        for k in &kids {
            serialize_node(k, threads, &mut el.kids);
        }
    }
    if el.tag == "table" {
        // `['table', attrs, ['tbody', 0]]`
        let mut tbody = El::new("tbody");
        tbody.kids = std::mem::take(&mut el.kids);
        el.kids.push(Html::El(tbody));
    }
    out.push(Html::El(el));
}

// ---------- freezeStylesInto ----------

fn pt(n: f32) -> String {
    format!("{}pt", js_num(n as f64))
}

fn font_family(name: &str) -> String {
    if name.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-')) { format!("\"{}\"", name.replace('"', "")) } else { name.to_string() }
}

/// The run size an enclosing `font_size` span sets (`runFontSize`).
fn run_size(e: &El) -> Option<String> {
    e.style.iter().find(|(k, _)| k == "--pmd-run-font-size").map(|(_, v)| v.clone())
}

fn freeze(h: &mut Html, app: &Appearance, run: Option<String>) {
    let Html::El(e) = h else { return };
    let run = run_size(e).or(run);
    let font = font_family(&app.body_font);
    let thick = (app.underline_size > 0.0).then(|| pt(app.underline_size));
    let underline = |e: &mut El, style: &str| {
        e.set("text-decoration", style);
        if let Some(t) = &thick {
            e.set("text-decoration-thickness", t.clone());
        }
    };
    let band = |e: &mut El, b: Option<String>| match b.as_deref() {
        Some("light") => e.set("color", "#000"),
        Some("dark") => e.set("color", "#fff"),
        _ => {}
    };
    const BOX: &str = "#333";
    let is_plain_p = e.tag == "p" && !e.class().contains("pmd-");
    if e.has_class("pmd-pocket") {
        e.set("font-size", pt(app.pocket));
        e.set("font-family", font.clone());
        e.set("text-align", "center");
        if app.pocket_box {
            e.set("border", format!("{} solid {BOX}", pt(app.pocket_box_size)));
            e.set("padding-top", "6pt");
            e.set("padding-bottom", "6pt");
            e.set("padding-right", "12pt");
        }
    } else if e.has_class("pmd-hat") {
        e.set("font-size", pt(app.hat));
        e.set("font-family", font.clone());
        e.set("text-align", "center");
        underline(e, if app.hat_underline_double { "underline double" } else { "underline" });
    } else if e.has_class("pmd-block") {
        e.set("font-size", pt(app.block));
        e.set("font-family", font.clone());
        e.set("text-align", "center");
        underline(e, "underline");
    } else if e.has_class("pmd-tag") {
        e.set("font-size", pt(app.tag));
        e.set("font-family", font.clone());
    } else if e.has_class("pmd-analytic") {
        e.set("font-size", pt(app.analytic));
        e.set("font-family", font.clone());
        e.set("color", app.analytic_color.clone());
    } else if e.has_class("pmd-undertag") {
        e.set("font-size", pt(app.undertag));
        e.set("font-family", "\"Times New Roman\", serif");
        e.set("color", app.undertag_color.clone());
    } else if e.has_class("pmd-card-body") || e.has_class("pmd-cite-para") || is_plain_p {
        e.set("font-size", pt(app.normal));
        e.set("font-family", font.clone());
    } else if e.tag == "div" && ["pmd-card", "pmd-analytic-unit", "pmd-transclusion-ref", "pmd-self-ref"].iter().any(|c| e.has_class(c)) {
        e.set("font-size", pt(app.normal));
        e.set("font-family", font.clone());
    } else if e.has_class("pmd-cite") {
        e.set("font-size", run.clone().unwrap_or_else(|| pt(app.cite)));
        if app.cite_underlined {
            underline(e, "underline");
        }
    } else if e.has_class("pmd-underline") {
        e.set("font-size", run.clone().unwrap_or_else(|| pt(app.underline)));
        underline(e, "underline");
    } else if e.has_class("pmd-emphasis") {
        e.set("font-size", run.clone().unwrap_or_else(|| pt(app.emphasis)));
        underline(e, "underline");
        if app.emphasis_box {
            e.set("border", format!("{} solid {BOX}", pt(app.emphasis_box_size)));
        }
    } else if e.has_class("pmd-highlight") {
        let name = e.get("data-highlight").unwrap_or("yellow").to_string();
        if let Some(hex) = highlight_hex(&name) {
            e.set("background-color", hex);
            band(e, e.get("data-highlight-band").map(str::to_string));
        }
    } else if e.get("data-shading").is_some() {
        band(e, e.get("data-shading-band").map(str::to_string));
    } else if e.has_class("pmd-undertag-mark") {
        e.set("color", app.undertag_color.clone());
    } else if e.has_class("pmd-analytic-mark") {
        e.set("color", app.analytic_color.clone());
    } else if e.has_class("pmd-pilcrow") {
        e.set("font-size", "6pt");
    }
    for k in &mut e.kids {
        freeze(k, app, run.clone());
    }
}

/// `HIGHLIGHT_HEX`: the 16 Word highlight names, as the editor paints them.
fn highlight_hex(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "#ffff00",
        "green" => "#00ff00",
        "cyan" => "#00ffff",
        "magenta" => "#ff00ff",
        "blue" => "#0000ff",
        "red" => "#ff0000",
        "darkBlue" => "#000080",
        "darkCyan" => "#008080",
        "darkGreen" => "#008000",
        "darkMagenta" => "#800080",
        "darkRed" => "#800000",
        "darkYellow" => "#808000",
        "darkGray" => "#808080",
        "lightGray" => "#c0c0c0",
        "white" => "#ffffff",
        "black" => "#000000",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Evidence, Marks, Run};

    fn run(t: &str, m: Marks) -> Run {
        Run::new(t, m)
    }

    #[test]
    fn a_card_carries_classes_and_frozen_styles() {
        let tag = Para::text_para(Kind::Tag, "Warming bad");
        let cite = Para::new(Kind::Normal, vec![run("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]);
        let body = Para::new(
            Kind::Normal,
            vec![
                run("plain ", Marks::default()),
                run("read", Marks { evidence: Some(Evidence::Underline), highlight: Some("cyan".into()), ..Default::default() }),
                run(" this", Marks { evidence: Some(Evidence::Underline), ..Default::default() }),
            ],
        );
        let h = clipboard_html(&[tag, cite, body], &[], &Appearance::default());
        assert!(h.starts_with("<div class=\"pmd-card\" style=\"contain-intrinsic-height: auto"), "{h}");
        assert!(!h.contains("data-pm-slice"), "{h}");
        assert!(h.contains("<h4 class=\"pmd-tag\""), "{h}");
        assert!(h.contains("font-size: 13pt; font-family: &quot;Times New Roman&quot;;"), "{h}");
        assert!(h.contains("<p class=\"pmd-cite-para\""), "{h}");
        // The underline stays open across the highlighted and plain runs.
        assert!(h.contains("<span class=\"pmd-underline\" style=\"font-size: 11pt; text-decoration: underline;\"><span class=\"pmd-highlight\" data-highlight=\"cyan\" data-highlight-band=\"light\" style=\"background-color: #00ffff; color: #000;\">read</span> this</span>"), "{h}");
        assert!(!h.contains("font-weight"), "{h}");
    }

    #[test]
    fn a_text_selection_is_an_open_slice() {
        let doc = Doc::new(vec![Para::text_para(Kind::Tag, "a tag"), Para::text_para(Kind::Normal, "body text")]);
        // Inside one paragraph: bare text, no wrapper.
        assert_eq!(selection_html(&doc, Pos::new(1, 0), Pos::new(1, 4), &Appearance::default()), "body");
        // Tag into body: the card's children, open on both sides.
        let h = selection_html(&doc, Pos::new(0, 2), Pos::new(1, 4), &Appearance::default());
        assert!(h.starts_with("<h4 class=\"pmd-tag\""), "{h}");
        assert!(h.contains("data-pm-slice=\"1 1 []\""), "{h}");
        assert!(h.contains("<p class=\"pmd-card-body\""), "{h}");
    }

    /// Rust HTML back through the Rust paste: the same paragraphs, marks
    /// and card structure (heading ids are fresh on paste, as on the desktop).
    #[test]
    fn pastes_back_into_the_same_paragraphs() {
        let m = |f: &dyn Fn(&mut Marks)| {
            let mut k = Marks::default();
            f(&mut k);
            k
        };
        let mut tag = Para::text_para(Kind::Tag, "A & B <tag>");
        tag.num_role = crate::model::NumRole::Number;
        let doc = Doc::new(vec![
            Para::text_para(Kind::Block, "Block"),
            tag,
            Para::new(Kind::Normal, vec![run("Smith", m(&|k| k.evidence = Some(Evidence::Cite))), run(" 24", m(&|k| { k.evidence = Some(Evidence::Cite); k.size = Some(26) }))]),
            Para::new(
                Kind::Normal,
                vec![
                    run("lead ", Marks::default()),
                    run("read", m(&|k| { k.evidence = Some(Evidence::Underline); k.highlight = Some("cyan".into()) })),
                    run(" emph", m(&|k| k.evidence = Some(Evidence::Emphasis))),
                    run(" shade", m(&|k| k.shading = Some("D2D2D2".into()))),
                    run(" red", m(&|k| k.color = Some("C00000".into()))),
                    run(" link", m(&|k| k.link = Some("https://x.org/?a=1&b=2".into()))),
                    run(" b", m(&|k| { k.bold = true; k.italic = true; k.superscript = true })),
                    run(" off", m(&|k| k.bold_off = true)),
                    run(" font", m(&|k| k.font = Some("Arial".into()))),
                ],
            ),
            Para::text_para(Kind::Undertag, "under"),
        ]);
        let strip = |ps: Vec<Para>| -> Vec<(Kind, Vec<(String, Marks)>, crate::model::NumRole)> {
            ps.into_iter().map(|p| (p.kind, p.runs.into_iter().map(|r| (r.text, r.marks)).collect(), p.num_role)).collect()
        };
        let all = (Pos::new(0, 0), Pos::new(4, 5));
        let back = crate::html_paste::convert(&clipboard_html(&doc.slice(all.0, all.1), &[], &Appearance::default()));
        assert_eq!(strip(back), strip(doc.slice(all.0, all.1)));
        let (a, b) = (Pos::new(2, 2), Pos::new(3, 9));
        let back = crate::html_paste::convert(&selection_html(&doc, a, b, &Appearance::default()));
        assert_eq!(strip(back), strip(doc.slice(a, b)));
        let back = crate::html_paste::convert(&selection_html(&doc, Pos::new(3, 2), Pos::new(3, 12), &Appearance::default()));
        assert_eq!(strip(back), strip(doc.slice(Pos::new(3, 2), Pos::new(3, 12))));
    }

    /// A comment's thread rides along and is adopted on paste: new to the
    /// target it keeps its id; already there it is duplicated fresh.
    #[test]
    fn comments_travel_with_a_copy() {
        use crate::model::{Comment, Thread};
        let thread = Thread {
            id: "7".into(),
            comments: vec![
                serde_json::from_value::<Comment>(serde_json::json!({ "id": "7", "author": "A", "text": "root" })).unwrap(),
                serde_json::from_value::<Comment>(serde_json::json!({ "id": "8", "author": "B", "text": "reply", "parentId": "7" })).unwrap(),
            ],
        };
        let mut doc = Doc::new(vec![Para::new(Kind::Normal, vec![run("plain ", Marks::default()), run("commented", Marks { comments: vec!["7".into()], ..Default::default() })])]);
        doc.threads.push(thread.clone());
        let h = selection_html(&doc, Pos::new(0, 0), Pos::new(0, 15), &Appearance::default());
        assert!(h.contains("data-pmd-thread="), "{h}");
        let (mut paras, threads) = crate::html_paste::convert_with_threads(&h, true);
        assert_eq!(threads, vec![thread.clone()]);
        // Into another document: same id.
        let mut other = Doc::new(vec![Para::text_para(Kind::Normal, "x")]);
        let mut p2 = paras.clone();
        other.adopt_pasted_threads(&mut p2, &threads);
        assert_eq!(other.threads, vec![thread.clone()]);
        assert!(p2[0].runs.iter().any(|r| r.marks.comments == vec!["7".to_string()]));
        // Back into the same document: a duplicate under fresh ids.
        doc.adopt_pasted_threads(&mut paras, &threads);
        assert_eq!(doc.threads.len(), 2);
        let dup = &doc.threads[1];
        assert_ne!(dup.id, "7");
        assert_eq!(dup.comments[1].parent_id.as_deref(), Some(dup.id.as_str()));
        assert!(paras[0].runs.iter().any(|r| r.marks.comments == vec![dup.id.clone()]));
        // An anchor with no thread anywhere is dropped.
        let mut lone = vec![Para::new(Kind::Normal, vec![run("x", Marks { comments: vec!["99".into()], ..Default::default() })])];
        Doc::new(vec![Para::text_para(Kind::Normal, "")]).adopt_pasted_threads(&mut lone, &[]);
        assert!(lone[0].runs[0].marks.comments.is_empty());
    }
}
