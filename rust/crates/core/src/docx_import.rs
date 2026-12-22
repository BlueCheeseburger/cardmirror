//! `.docx` → [`Doc`]. Port of the core of `src/import/importer.ts`.
//!
//! Ported: paragraph classification (canonical style ids, style names and
//! aliases, analytic/undertag fallbacks, outline levels), run formatting,
//! hyperlinks, heading-id bookmarks, accepted track changes, content
//! controls, tables (kept verbatim when self-contained).
//!
//! Not ported yet: legacy-template heading remap, comments, footnotes,
//! images, numbering reconstruction, encrypted files.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use roxmltree::{Document, Node};

use crate::model::*;
use crate::tablegrid::{Cell, Grid};

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

#[derive(Debug)]
pub enum ImportError {
    Zip(String),
    MissingPart(&'static str),
    Xml(String),
    Encrypted,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Zip(e) => write!(f, "not a readable .docx (zip error: {e})"),
            ImportError::MissingPart(p) => write!(f, "the .docx has no {p}"),
            ImportError::Xml(e) => write!(f, "the .docx XML is malformed: {e}"),
            ImportError::Encrypted => {
                write!(f, "this .docx is password-protected; opening encrypted files isn't supported yet")
            }
        }
    }
}

impl std::error::Error for ImportError {}

/// What the import couldn't carry over, for a status-bar notice.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub images_dropped: usize,
    pub comments_dropped: usize,
    /// `(index in the imported paragraphs, index of its `<w:p>` among the body's own
    /// paragraphs)`: where each paragraph came from, for anchoring a heading in a Word file.
    pub src_paras: Vec<(usize, u32)>,
}

#[derive(Debug, Default, Clone)]
struct StyleInfo {
    name: Option<String>,
    kind: Option<String>,
    based_on: Option<String>,
    outline: Option<u8>,
    /// The style's own `<w:rPr><w:b>` (None = not set).
    bold: Option<bool>,
}

struct Ctx<'a> {
    styles: HashMap<String, StyleInfo>,
    rels: HashMap<String, String>,
    /// Zip path (`word/media/image1.png`) → bytes.
    media: &'a HashMap<String, Vec<u8>>,
    report: &'a mut ImportReport,
    src_n: u32,
    /// Comment id → thread (root comment) id.
    comment_thread: HashMap<String, String>,
    /// Thread ids whose range is open at the current point.
    open_comments: Vec<String>,
    /// Set when the document uses legacy debate styles.
    legacy: Option<LegacyPlan>,
    footnotes: HashMap<String, Vec<Vec<NoteRun>>>,
    endnotes: HashMap<String, Vec<Vec<NoteRun>>>,
    /// Paragraph revision → (numId, ilvl) for numbered card headings.
    card_num: HashMap<u64, (String, u32)>,
}

/// How a legacy document's organizational headings map to kinds
/// (`planLegacy` / `buildLegacyHeadingMap`).
struct LegacyPlan {
    mixed: bool,
    /// Outline levels used by legacy headings, deepest first.
    levels: Vec<i32>,
}

impl LegacyPlan {
    fn heading_kind(&self, outline: i32) -> Kind {
        let level = if self.mixed {
            (outline + 1).clamp(1, 5)
        } else {
            let ranked = [3, 2, 1];
            self.levels.iter().position(|l| *l == outline).map(|i| ranked[i.min(2)]).unwrap_or(1)
        };
        match level {
            1 => Kind::Pocket,
            2 => Kind::Hat,
            4 => Kind::Tag,
            _ => Kind::Block,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LegacyRole {
    Tag,
    Heading,
    Cite,
    Body,
    CharCite,
    CharUnderline,
}

/// `legacyRole` in `src/ooxml/legacy-styles.ts`: by UI name, then styleId.
pub(crate) fn legacy_role(name: Option<&str>, id: Option<&str>) -> Option<LegacyRole> {
    use LegacyRole::*;
    if let Some(n) = name {
        let r = match n.to_lowercase().as_str() {
            "tags" | "tag" | "debate tag" | "heading 4" => Some(Tag),
            "block headings" | "block heading" | "block title" | "hidden block header" | "heading 1" | "heading 2"
            | "heading 3" => Some(Heading),
            "cites" | "cite" | "debate cite main" | "debate secondary cite" | "normalcite" => Some(Cite),
            "cards" | "card" | "card text" | "card (indented)" | "nothing" | "normal text" | "evidence text" => Some(Body),
            "author-date" | "style style bold + 12 pt" => Some(CharCite),
            "debate underline" | "debate highlighted" | "underline" | "dotted underline" | "style bold underline" => {
                Some(CharUnderline)
            }
            _ => None,
        };
        if r.is_some() {
            return r;
        }
    }
    match id? {
        "Tags" => Some(Tag),
        "BlockHeadings" | "BlockTitle" => Some(Heading),
        "Cites" => Some(Cite),
        "Cards" | "Nothing" => Some(Body),
        "Author-Date" | "StyleStyleBold12pt" => Some(CharCite),
        "DebateUnderline" | "DebateHighlighted" | "DottedUnderline" | "StyleBoldUnderline" => Some(CharUnderline),
        _ => None,
    }
}

pub(crate) fn is_unambiguous_legacy(name: Option<&str>, id: Option<&str>) -> bool {
    legacy_role(name, id).is_some()
        && !name.is_some_and(|n| matches!(n.to_lowercase().as_str(), "heading 1" | "heading 2" | "heading 3" | "heading 4"))
}

pub fn import_docx(bytes: &[u8]) -> Result<(Doc, ImportReport), ImportError> {
    // Encrypted Office files are OLE compound documents, not zips.
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(ImportError::Encrypted);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| ImportError::Zip(e.to_string()))?;
    let mut read = |name: &str| -> Option<String> {
        let mut f = zip.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let document = read("word/document.xml").ok_or(ImportError::MissingPart("word/document.xml"))?;
    let styles = read("word/styles.xml");
    let rels = read("word/_rels/document.xml.rels");
    let comments = read("word/comments.xml");
    let footnotes = read("word/footnotes.xml").map(|x| parse_notes(&x, read("word/_rels/footnotes.xml.rels").as_deref())).unwrap_or_default();
    let endnotes = read("word/endnotes.xml").map(|x| parse_notes(&x, read("word/_rels/endnotes.xml.rels").as_deref())).unwrap_or_default();
    let comments_ex = read("word/commentsExtended.xml");
    let custom_props = read("docProps/custom.xml");
    let mut media = HashMap::new();
    let names: Vec<String> = zip.file_names().filter(|n| n.starts_with("word/media/")).map(str::to_string).collect();
    for n in names {
        if let Ok(mut f) = zip.by_name(&n) {
            let mut b = Vec::new();
            if f.read_to_end(&mut b).is_ok() {
                media.insert(n, b);
            }
        }
    }
    let mut report = ImportReport::default();
    let threads = comments.as_deref().map(|c| parse_comments(c, comments_ex.as_deref())).unwrap_or_default();
    let notes = (footnotes, endnotes);
    let mut doc = import_with(&document, styles.as_deref(), rels.as_deref(), &media, threads, notes, &mut report)?;
    // Stars from the custom properties (`parseStarredChunks` / `applyStarredIds`).
    if let Some(custom) = custom_props {
        doc.doc_id = custom_property(&custom, "cmirDocId").filter(|v| !v.is_empty());
        let ids = starred_ids_from_custom(&custom);
        for p in &mut doc.paras {
            if p.kind.is_heading() && p.id.as_deref().is_some_and(|id| ids.iter().any(|x| x == id)) {
                p.starred = true;
            }
        }
    }
    // Threads with no text left anchoring them are dropped.
    let live: Vec<String> = doc.thread_order();
    doc.threads.retain(|t| live.contains(&t.id));
    Ok((doc, report))
}

/// Import from the raw parts (also used by tests).
pub fn import_xml(
    document_xml: &str,
    styles_xml: Option<&str>,
    rels_xml: Option<&str>,
    report: &mut ImportReport,
) -> Result<Doc, ImportError> {
    import_parts(document_xml, styles_xml, rels_xml, &HashMap::new(), report)
}

pub fn import_parts(
    document_xml: &str,
    styles_xml: Option<&str>,
    rels_xml: Option<&str>,
    media: &HashMap<String, Vec<u8>>,
    report: &mut ImportReport,
) -> Result<Doc, ImportError> {
    import_with(document_xml, styles_xml, rels_xml, media, Vec::new(), Default::default(), report)
}

type Notes = HashMap<String, Vec<Vec<NoteRun>>>;

fn import_with(
    document_xml: &str,
    styles_xml: Option<&str>,
    rels_xml: Option<&str>,
    media: &HashMap<String, Vec<u8>>,
    threads: Vec<Thread>,
    (footnotes, endnotes): (Notes, Notes),
    report: &mut ImportReport,
) -> Result<Doc, ImportError> {
    let mut comment_thread = HashMap::new();
    for t in &threads {
        for c in &t.comments {
            comment_thread.insert(c.id.clone(), t.id.clone());
        }
    }
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let xml = Document::parse_with_options(document_xml, opts).map_err(|e| ImportError::Xml(e.to_string()))?;
    let styles = styles_xml.map(parse_styles).unwrap_or_default();
    let rels = rels_xml.map(parse_rels).unwrap_or_default();
    let mut ctx = Ctx { styles, rels, media, report, src_n: 0, comment_thread, open_comments: Vec::new(), legacy: None, footnotes, endnotes, card_num: HashMap::new() };

    let root = xml.root_element();
    let mut raw_ns: Vec<(String, String)> = Vec::new();
    for ns in root.namespaces() {
        if let Some(p) = ns.name() {
            raw_ns.push((p.to_string(), ns.uri().to_string()));
        }
    }

    let body = root.children().find(|n| is_w(n, "body")).ok_or(ImportError::MissingPart("w:body"))?;
    ctx.legacy = plan_legacy(body, &ctx);
    let mut paras = Vec::new();
    walk_body(body, document_xml, &mut ctx, &mut paras);

    reconstruct_numbering(&mut paras, &ctx.card_num);
    let mut doc = Doc::new(paras);
    doc.raw_namespaces = raw_ns;
    doc.threads = threads;
    dedupe_ids(&mut doc);
    Ok(doc)
}

fn walk_body(parent: Node, src: &str, ctx: &mut Ctx, out: &mut Vec<Para>) {
    for n in parent.children().filter(|n| n.is_element()) {
        match local(&n) {
            "p" => {
                ctx.report.src_paras.push((out.len(), ctx.src_n));
                ctx.src_n += 1;
                out.push(parse_paragraph(n, ctx));
            }
            "tbl" => parse_table(n, src, ctx, out),
            "sdt" => {
                if let Some(c) = n.children().find(|c| is_w(c, "sdtContent")) {
                    walk_body(c, src, ctx, out);
                }
            }
            "customXml" => walk_body(n, src, ctx, out),
            _ => {}
        }
    }
}

fn parse_table(n: Node, src: &str, ctx: &mut Ctx, out: &mut Vec<Para>) {
    let Some(g) = table_grid(n, src, ctx) else { return };
    // Hyperlinks and pictures are kept inside the table's own XML
    // (`carry_rels`); one with something that can't be is rebuilt on save.
    out.push(Para::table(carry_rels(&src[n.range()], ctx), None, g));
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is_w(c, name))
}

/// `parseTable`: a `<w:tbl>`'s cells, reading `gridSpan` and `vMerge`.
fn table_grid(tbl: Node, src: &str, ctx: &mut Ctx) -> Option<Grid> {
    let inner = |n: Node, skip: &[&str]| -> Option<String> {
        let s: String = n.children().filter(|c| c.is_element() && !skip.contains(&local(c))).map(|c| &src[c.range()]).collect();
        (!s.is_empty()).then_some(s)
    };
    let mut rows: Vec<Vec<(Cell, u16, u16)>> = Vec::new();
    // The cell each grid column's vertical merge continues: (row, index in it).
    let mut open: HashMap<usize, (usize, usize)> = HashMap::new();
    for tr in tbl.children().filter(|c| is_w(c, "tr")) {
        let mut row: Vec<(Cell, u16, u16)> = Vec::new();
        let mut col = 0usize;
        for tc in tr.children().filter(|c| is_w(c, "tc")) {
            let pr = child(tc, "tcPr");
            let span = pr.and_then(|p| child(p, "gridSpan")).and_then(|g| wattr(&g, "val")).and_then(|v| v.parse::<u16>().ok()).unwrap_or(1).clamp(1, 1000);
            let merge = pr.and_then(|p| child(p, "vMerge")).map(|v| wattr(&v, "val") == Some("restart"));
            let at = col;
            col += span as usize;
            if merge == Some(false) {
                if let Some(&(r, i)) = open.get(&at) {
                    if let Some(c) = rows.get_mut(r).and_then(|r| r.get_mut(i)) {
                        c.2 += 1;
                        continue;
                    }
                }
            }
            let mut paras = Vec::new();
            cell_paras(tc, ctx, &mut paras);
            let xml = inner(tc, &["tcPr"]).and_then(|x| carry_rels(&x, ctx));
            let tc_pr = pr.and_then(|p| inner(p, &["gridSpan", "vMerge", "tcW", "tcPrChange", "cellIns", "cellDel", "cellMerge"]));
            if merge == Some(true) {
                open.insert(at, (rows.len(), row.len()));
            } else {
                open.remove(&at);
            }
            row.push((Cell { xml, tc_pr, ..Cell::of(paras) }, span, 1));
        }
        rows.push(row);
    }
    let mut g = Grid::place(rows)?;
    g.tbl_pr = child(tbl, "tblPr").and_then(|p| inner(p, &["tblPrChange"]));
    // Twentieths of a point to CSS px.
    g.widths = child(tbl, "tblGrid").into_iter().flat_map(|t| t.children().filter(|c| is_w(c, "gridCol"))).map(|c| wattr(&c, "w").and_then(|w| w.parse::<f64>().ok()).map_or(0, |w| (w.max(0.0) / 15.0).round() as u32)).take(g.cols()).collect();
    Some(g)
}

/// A cell's paragraphs, those of a table inside it included.
fn cell_paras(n: Node, ctx: &mut Ctx, out: &mut Vec<Para>) {
    for c in n.children().filter(|c| c.is_element()) {
        match local(&c) {
            "p" => {
                let numbers = ctx.card_num.clone();
                out.push(parse_paragraph(c, ctx));
                ctx.card_num = numbers;
            }
            "tbl" | "tr" | "tc" | "sdt" | "sdtContent" | "customXml" => cell_paras(c, ctx, out),
            _ => {}
        }
    }
}

/// Prefix of a carried hyperlink target in kept table XML (`r:id`).
pub const CARRIED_LINK: &str = "cmlink-";
/// Prefix of a carried picture (`r:embed`): `cmimg-<ext>-<bytes>`.
pub const CARRIED_IMAGE: &str = "cmimg-";

/// The table's XML with each relationship id replaced by what it points at
/// (base64url): hyperlink targets and picture bytes. None when one can't be
/// carried (a linked picture, a chart, a missing part).
fn carry_rels(raw: &str, ctx: &Ctx) -> Option<String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    if raw.contains("r:link=") {
        return None;
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    loop {
        let next = [("r:id=\"", false), ("r:embed=\"", true)].into_iter().filter_map(|(k, img)| rest.find(k).map(|i| (i, k, img))).min_by_key(|x| x.0);
        let Some((i, key, img)) = next else { break };
        out.push_str(&rest[..i + key.len()]);
        rest = &rest[i + key.len()..];
        let end = rest.find('"')?;
        let id = &rest[..end];
        let target = ctx.rels.get(id)?;
        if img {
            let t = target.trim_start_matches('/');
            let path = if t.starts_with("word/") { t.to_string() } else { format!("word/{}", t.trim_start_matches("./")) };
            let data = ctx.media.get(&path)?;
            let ext = t.rsplit('.').next().unwrap_or("bin").to_ascii_lowercase();
            out.push_str(&format!("{CARRIED_IMAGE}{ext}-{}", b64.encode(data)));
        } else {
            // Only hyperlinks (a URL, a file, or a mailto) are carried.
            if ctx.media.contains_key(&format!("word/{target}")) || target.ends_with(".xml") {
                return None;
            }
            out.push_str(&format!("{CARRIED_LINK}{}", b64.encode(target.as_bytes())));
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    Some(out)
}

fn parse_paragraph(p: Node, ctx: &mut Ctx) -> Para {
    let ppr = p.children().find(|c| is_w(c, "pPr"));
    let mut pstyle: Option<String> = None;
    let mut indent = 0u32;
    let mut spacing = Vec::new();
    let mut align = None;
    let mut outline: Option<u8> = None;
    let mut num: Option<(String, u32)> = None;
    if let Some(ppr) = ppr {
        for c in ppr.children().filter(|c| c.is_element()) {
            match local(&c) {
                "pStyle" => pstyle = wattr(&c, "val").map(str::to_string),
                "ind" => {
                    if let Some(v) = wattr(&c, "left").or_else(|| wattr(&c, "start")) {
                        indent = v.parse::<i64>().unwrap_or(0).max(0) as u32;
                    }
                }
                "spacing" => {
                    for a in c.attributes() {
                        let key = match a.namespace() {
                            Some(W_NS) => format!("w:{}", a.name()),
                            _ => continue,
                        };
                        spacing.push((key, a.value().to_string()));
                    }
                }
                "jc" => align = wattr(&c, "val").map(str::to_string),
                "outlineLvl" => outline = wattr(&c, "val").and_then(|v| v.parse().ok()),
                "numPr" => {
                    let id = c.children().find(|x| is_w(x, "numId")).and_then(|x| wattr(&x, "val")).map(str::to_string);
                    let lvl = c.children().find(|x| is_w(x, "ilvl")).and_then(|x| wattr(&x, "val")).and_then(|v| v.parse().ok()).unwrap_or(0);
                    // numId 0 means "no numbering".
                    num = id.filter(|i| i != "0").map(|i| (i, lvl));
                }
                _ => {}
            }
        }
    }

    let mut runs = Vec::new();
    let mut heading_id = None;
    collect_inlines(p, ctx, &Marks::default(), &mut runs, &mut heading_id);

    let kind = classify(p, pstyle.as_deref(), outline, ctx);
    let mut para = Para::new(kind, runs);
    para.indent = indent;
    para.spacing = spacing;
    para.align = align;
    if kind.is_heading() {
        if let Some(id) = heading_id {
            para.id = Some(id);
        }
    }
    para.normalize();
    if matches!(kind, Kind::Tag | Kind::Analytic) {
        if let Some(n) = num {
            // Keyed by the paragraph's (unique) revision: indices shift
            // with tables and flattened cells.
            ctx.card_num.insert(para.rev, n);
        }
    }
    para
}

/// Resolve a paragraph's kind (`resolveNodeType`, `fallbackNodeType` and
/// `outlineHeadingNode` in the TS importer, in that order).
fn classify(p: Node, pstyle: Option<&str>, outline: Option<u8>, ctx: &Ctx) -> Kind {
    let info = pstyle.and_then(|id| ctx.styles.get(id));
    let eff_outline = || -> i32 {
        outline.map(i32::from).or_else(|| pstyle.and_then(|id| style_outline(id, ctx)).map(i32::from)).unwrap_or(-1)
    };
    if let (Some(plan), Some(id)) = (&ctx.legacy, pstyle) {
        match legacy_role(info.and_then(|i| i.name.as_deref()), Some(id)) {
            Some(LegacyRole::Tag) => return Kind::Tag,
            Some(LegacyRole::Heading) => return plan.heading_kind(eff_outline()),
            // Still a plain paragraph, so outline promotion below applies
            // (as `resolveNodeType` → 'paragraph' → `outlineHeadingNode`).
            Some(LegacyRole::Cite) | Some(LegacyRole::Body) => {
                return outline_heading(p, eff_outline(), pstyle, ctx).unwrap_or(Kind::Normal)
            }
            _ => {}
        }
    }
    if let Some(id) = pstyle {
        match id {
            "Heading1" => return Kind::Pocket,
            "Heading2" => return Kind::Hat,
            "Heading3" => return Kind::Block,
            "Heading4" => return Kind::Tag,
            "Analytic" => return Kind::Analytic,
            "Undertag" => return Kind::Undertag,
            _ => {}
        }
        let name = info.and_then(|i| i.name.as_deref()).map(tighten).unwrap_or_default();
        let tid = tighten(id);
        if name == "analyticreal" || tid == "analyticreal" {
            return Kind::Analytic;
        }
        if info.and_then(|i| i.kind.as_deref()) == Some("paragraph") && (name.contains("analytic") || tid.contains("analytic")) {
            return Kind::Analytic;
        }
    }
    outline_heading(p, eff_outline(), pstyle, ctx).unwrap_or(Kind::Normal)
}

/// A plain paragraph with an outline level is promoted only when its
/// formatting matches Verbatim's heading look, so ordinary Word files that
/// use outline levels aren't mis-structured.
fn outline_heading(p: Node, outline: i32, pstyle: Option<&str>, ctx: &Ctx) -> Option<Kind> {
    if !(0..=3).contains(&outline) {
        return None;
    }
    let rprs: Vec<Option<Node>> = p.children().filter(|c| is_w(c, "r")).map(|r| r.children().find(|c| is_w(c, "rPr"))).collect();
    fn child<'a, 'i>(rpr: &Option<Node<'a, 'i>>, name: &str) -> Option<Node<'a, 'i>> {
        rpr.and_then(|r| r.children().find(|c| is_w(c, name)))
    }
    let bold = |rpr: &Option<Node>| child(rpr, "b").map(|b| !matches!(wattr(&b, "val"), Some("0") | Some("false")));
    let size = |rpr: &Option<Node>| child(rpr, "sz").and_then(|s| wattr(&s, "val")).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 2.0);
    let underlined = |rpr: &Option<Node>| child(rpr, "u").is_some_and(|u| wattr(&u, "val").unwrap_or("single") != "none");
    let any = |f: &dyn Fn(&Option<Node>) -> bool| rprs.iter().any(f);
    match outline {
        0 => any(&|r| bold(r) == Some(true) && size(r) == Some(26.0)).then_some(Kind::Pocket),
        1 => any(&|r| bold(r) == Some(true) && size(r) == Some(22.0)).then_some(Kind::Hat),
        2 => any(&|r| bold(r) == Some(true) && underlined(r) && size(r) == Some(16.0)).then_some(Kind::Block),
        _ => {
            let pbold = pstyle.map(|id| style_bold(id, ctx)).unwrap_or(false);
            let eff = rprs.iter().any(|r| match bold(r) {
                Some(true) => true,
                Some(false) => false,
                None => {
                    let rs = child(r, "rStyle").and_then(|s| wattr(&s, "val"));
                    rs.map(|id| style_bold(id, ctx)).unwrap_or(false) || pbold
                }
            });
            eff.then_some(Kind::Tag)
        }
    }
}

/// numId / ilvl back to the skeleton (`reconstructNumbering`): ilvl 0 is a
/// number, 1 a sub; a new numId with no heading between marks a card
/// restart; blocks crossed by a continuing numId are "continue" blocks.
fn reconstruct_numbering(paras: &mut [Para], nums: &HashMap<u64, (String, u32)>) {
    if nums.is_empty() {
        return;
    }
    let mut last: Option<&str> = None;
    let mut pending: Vec<usize> = Vec::new();
    for i in 0..paras.len() {
        match paras[i].kind {
            Kind::Pocket | Kind::Hat => {
                pending.clear();
                last = None;
            }
            Kind::Block => pending.push(i),
            Kind::Tag | Kind::Analytic => {
                let Some((id, lvl)) = nums.get(&paras[i].rev) else { continue };
                paras[i].num_role = if *lvl == 0 { NumRole::Number } else { NumRole::Sub };
                if let Some(l) = last {
                    if l == id {
                        for &b in &pending {
                            paras[b].num_restart = false;
                        }
                    } else if pending.is_empty() {
                        paras[i].num_restart = true;
                    }
                }
                last = Some(id.as_str());
                pending.clear();
            }
            _ => {}
        }
    }
}

fn style_bold(id: &str, ctx: &Ctx) -> bool {
    let mut cur = Some(id.to_string());
    for _ in 0..16 {
        let Some(info) = cur.as_deref().and_then(|c| ctx.styles.get(c)) else { return false };
        if let Some(b) = info.bold {
            return b;
        }
        cur = info.based_on.clone();
    }
    false
}

/// Whether (and how) this document uses legacy debate styles.
fn plan_legacy(body: Node, ctx: &Ctx) -> Option<LegacyPlan> {
    let mut tripped = false;
    let mut levels: Vec<i32> = Vec::new();
    for p in body.children().filter(|c| is_w(c, "p")) {
        let ppr = p.children().find(|c| is_w(c, "pPr"));
        let Some(id) = ppr.and_then(|x| x.children().find(|c| is_w(c, "pStyle"))).and_then(|s| wattr(&s, "val")) else { continue };
        let name = ctx.styles.get(id).and_then(|i| i.name.as_deref());
        let Some(role) = legacy_role(name, Some(id)) else { continue };
        if is_unambiguous_legacy(name, Some(id)) {
            tripped = true;
        }
        if role == LegacyRole::Heading {
            let direct = ppr.and_then(|x| x.children().find(|c| is_w(c, "outlineLvl"))).and_then(|o| wattr(&o, "val")).and_then(|v| v.parse::<i32>().ok());
            let lvl = direct.or_else(|| style_outline(id, ctx).map(i32::from)).unwrap_or(-1);
            if !levels.contains(&lvl) {
                levels.push(lvl);
            }
        }
    }
    if !tripped {
        return None;
    }
    levels.sort_by(|a, b| b.cmp(a));
    let has = |vs: &[&str]| vs.iter().any(|v| ctx.styles.contains_key(*v) || ctx.styles.values().any(|i| i.name.as_deref() == Some(*v)));
    let mixed = has(&["Style13ptBold", "Style 13 pt Bold"]) && has(&["StyleUnderline", "Style Underline"]) && has(&["Emphasis"]);
    Some(LegacyPlan { mixed, levels })
}

fn style_outline(id: &str, ctx: &Ctx) -> Option<u8> {
    let mut cur = Some(id.to_string());
    for _ in 0..16 {
        let info = ctx.styles.get(cur.as_deref()?)?;
        if let Some(o) = info.outline {
            return Some(o);
        }
        cur = info.based_on.clone();
    }
    None
}

/// Lowercase, drop spaces/punctuation (`tightenStyleToken`).
fn tighten(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn collect_inlines(n: Node, ctx: &mut Ctx, inherited: &Marks, out: &mut Vec<Run>, heading_id: &mut Option<String>) {
    for c in n.children().filter(|c| c.is_element()) {
        match local(&c) {
            "r" => parse_run(c, ctx, inherited, out),
            "hyperlink" => {
                let mut m = inherited.clone();
                let target = c
                    .attribute((R_NS, "id"))
                    .and_then(|id| ctx.rels.get(id).cloned())
                    .or_else(|| wattr(&c, "anchor").map(|a| format!("#{a}")));
                if let Some(t) = target.filter(|t| is_safe_link(t)) {
                    m.link = Some(t);
                }
                collect_inlines(c, ctx, &m, out, heading_id);
            }
            "ins" | "moveTo" | "smartTag" | "fldSimple" | "customXml" | "dir" | "bdo" => {
                collect_inlines(c, ctx, inherited, out, heading_id)
            }
            "sdt" => {
                if let Some(sc) = c.children().find(|x| is_w(x, "sdtContent")) {
                    collect_inlines(sc, ctx, inherited, out, heading_id);
                }
            }
            "bookmarkStart" => {
                if let Some(name) = wattr(&c, "name") {
                    if let Some(id) = name.strip_prefix(HEADING_BOOKMARK_PREFIX) {
                        if heading_id.is_none() && !id.is_empty() {
                            *heading_id = Some(id.to_string());
                        }
                    }
                }
            }
            "commentRangeStart" => {
                if let Some(t) = wattr(&c, "id").and_then(|id| ctx.comment_thread.get(id)).cloned() {
                    if !ctx.open_comments.contains(&t) {
                        ctx.open_comments.push(t);
                        ctx.open_comments.sort();
                    }
                }
            }
            "commentRangeEnd" => {
                if let Some(t) = wattr(&c, "id").and_then(|id| ctx.comment_thread.get(id)).cloned() {
                    // Word brackets the same text once per comment in a
                    // thread; the first end closes the thread's range.
                    ctx.open_comments.retain(|x| *x != t);
                }
            }
            // del / moveFrom: rejected text. pPr, proofErr, etc.: nothing.
            _ => {}
        }
    }
}

fn parse_run(r: Node, ctx: &mut Ctx, inherited: &Marks, out: &mut Vec<Run>) {
    let mut marks = inherited.clone();
    if let Some(rpr) = r.children().find(|c| is_w(c, "rPr")) {
        parse_rpr(rpr, &mut marks, &ctx.styles);
    }
    marks.comments = ctx.open_comments.clone();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Run>, marks: &Marks| {
        if !text.is_empty() {
            out.push(Run::new(std::mem::take(text), marks.clone()));
        }
    };
    for c in r.children().filter(|c| c.is_element()) {
        match local(&c) {
            "t" => text.push_str(c.text().unwrap_or("")),
            "tab" | "ptab" => text.push('\t'),
            "br" => {
                // Page and column breaks don't exist in the editor.
                if !matches!(wattr(&c, "type"), Some("page") | Some("column")) {
                    text.push('\u{2028}');
                }
            }
            "cr" => text.push('\u{2028}'),
            "noBreakHyphen" => text.push('\u{2011}'),
            "softHyphen" => text.push('\u{00AD}'),
            "footnoteReference" | "endnoteReference" => {
                let endnote = local(&c) == "endnoteReference";
                let map = if endnote { &ctx.endnotes } else { &ctx.footnotes };
                let content = wattr(&c, "id").and_then(|id| map.get(id)).cloned().unwrap_or_default();
                flush(&mut text, out, &marks);
                let m = Marks { comments: marks.comments.clone(), ..Marks::default() };
                out.push(Run::note(Note { endnote, content }, m));
            }
            "sym" => {
                if let Some(ch) = wattr(&c, "char").and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
                    text.push(ch);
                }
            }
            "drawing" | "pict" | "object" | "AlternateContent" => {
                // AlternateContent: prefer the Choice (drawing), else Fallback (VML).
                match parse_picture(c, ctx) {
                    Some(img) => {
                        flush(&mut text, out, &marks);
                        let mut m = marks.clone();
                        m.link = None;
                        out.push(Run::image(img, m));
                    }
                    None => ctx.report.images_dropped += 1,
                }
            }
            _ => {}
        }
    }
    flush(&mut text, out, &marks);
    // A 6 pt run of only pilcrows is Condense's break marker.
    if let Some(last) = out.last_mut() {
        if last.marks.size == Some(12) && !last.text.is_empty() && last.text.chars().all(|c| c == '\u{b6}') && last.image.is_none() && last.note.is_none() {
            last.marks.size = None;
            last.marks.pilcrow = true;
        }
    }
}

/// An inline picture from `<w:drawing>` (DrawingML) or `<w:pict>` (VML).
fn parse_picture(n: Node, ctx: &Ctx) -> Option<Image> {
    let find = |local_name: &str| n.descendants().find(|d| d.is_element() && d.tag_name().name() == local_name);
    let (rel, cx, cy, alt) = if let Some(blip) = find("blip") {
        let rel = blip.attribute((R_NS, "embed")).or_else(|| blip.attribute((R_NS, "link")))?;
        let ext = find("extent");
        let num = |e: Option<Node>, a: &str| e.and_then(|e| e.attribute(a)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let alt = find("docPr")
            .and_then(|d| d.attribute("descr"))
            .or_else(|| find("cNvPr").and_then(|d| d.attribute("descr")))
            .unwrap_or("");
        (rel, num(ext, "cx"), num(ext, "cy"), alt)
    } else if let Some(img) = find("imagedata") {
        let rel = img.attribute((R_NS, "id")).or_else(|| img.attribute((R_NS, "href")))?;
        // VML size lives in the shape's style: "width:300pt;height:200pt".
        let style = find("shape").and_then(|s| s.attribute("style")).unwrap_or("");
        let dim = |key: &str| -> u64 {
            style
                .split(';')
                .filter_map(|kv| kv.split_once(':'))
                .find(|(k, _)| k.trim() == key)
                .and_then(|(_, v)| {
                    let v = v.trim();
                    let (num, unit) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len()));
                    let x: f64 = num.parse().ok()?;
                    Some(match unit {
                        "pt" => x * 12700.0,
                        "in" => x * 914400.0,
                        "cm" => x * 360000.0,
                        "mm" => x * 36000.0,
                        _ => x * 9525.0,
                    } as u64)
                })
                .unwrap_or(0)
        };
        (rel, dim("width"), dim("height"), img.attribute(("urn:schemas-microsoft-com:office:office", "title")).unwrap_or(""))
    } else {
        return None;
    };
    let target = ctx.rels.get(rel)?;
    let path = resolve_part(target);
    let data = ctx.media.get(&path)?.clone();
    let content_type = Image::content_type_for(&path).unwrap_or("image/png").to_string();
    Some(Image { data, content_type, width_emu: cx, height_emu: cy, alt: alt.to_string() })
}

/// `media/image1.png` or `/word/media/image1.png` → `word/media/image1.png`.
fn resolve_part(target: &str) -> String {
    let t = target.trim_start_matches('/');
    if t.starts_with("word/") {
        t.to_string()
    } else {
        let mut parts: Vec<&str> = vec!["word"];
        for seg in t.split('/') {
            match seg {
                ".." => {
                    parts.pop();
                }
                "." | "" => {}
                s => parts.push(s),
            }
        }
        parts.join("/")
    }
}

fn parse_rpr(rpr: Node, m: &mut Marks, styles: &HashMap<String, StyleInfo>) {
    let mut saw_u = false;
    let mut saw_i = false;
    let off = |c: &Node| matches!(wattr(c, "val"), Some("0") | Some("false") | Some("off"));
    for c in rpr.children().filter(|c| c.is_element()) {
        match local(&c) {
            "rStyle" => {
                if let Some(id) = wattr(&c, "val") {
                    match id {
                        "StyleUnderline" | "Underline" | "StyleBoldUnderline" => m.evidence = Some(Evidence::Underline),
                        "Style13ptBold" | "StyleStyleBold12pt" | "Cite" => m.evidence = Some(Evidence::Cite),
                        "Emphasis" => m.evidence = Some(Evidence::Emphasis),
                        "UndertagChar" => m.undertag = true,
                        "AnalyticChar" => m.analytic = true,
                        other => match legacy_role(styles.get(other).and_then(|i| i.name.as_deref()), Some(other)) {
                            Some(LegacyRole::CharCite) => m.evidence = Some(Evidence::Cite),
                            Some(LegacyRole::CharUnderline) => m.evidence = Some(Evidence::Underline),
                            _ => {}
                        },
                    }
                }
            }
            "b" => {
                if off(&c) {
                    m.bold_off = true;
                    m.bold = false;
                } else {
                    m.bold = true;
                    m.bold_off = false;
                }
            }
            "i" => saw_i = !off(&c),
            "strike" | "dstrike" => {
                if !off(&c) {
                    m.strike = true
                }
            }
            "u" => {
                if let Some(v) = wattr(&c, "val") {
                    saw_u = v != "none" && v != "0";
                }
            }
            "color" => {
                if let Some(v) = wattr(&c, "val").filter(|v| is_hex6(v)) {
                    m.color = Some(v.to_string());
                }
            }
            "sz" => {
                if let Some(hp) = wattr(&c, "val").and_then(|v| v.parse::<u32>().ok()).filter(|v| *v > 0) {
                    m.size = Some(hp);
                }
            }
            "highlight" => {
                if let Some(v) = wattr(&c, "val").filter(|v| *v != "none") {
                    m.highlight = Some(v.to_string());
                }
            }
            "shd" => {
                if let Some(v) = wattr(&c, "fill").filter(|v| is_hex6(v)) {
                    m.shading = Some(v.to_string());
                }
            }
            "rFonts" => {
                let name = wattr(&c, "ascii").or_else(|| wattr(&c, "hAnsi")).or_else(|| wattr(&c, "cs"));
                if let Some(n) = name.filter(|n| !n.is_empty()) {
                    m.font = Some(n.to_string());
                }
            }
            "vertAlign" => match wattr(&c, "val") {
                Some("superscript") => m.superscript = true,
                Some("subscript") => m.subscript = true,
                _ => {}
            },
            _ => {}
        }
    }
    if saw_u && m.evidence != Some(Evidence::Underline) {
        m.underline_direct = true;
    }
    // Italic on an undertag run is the exporter's parity encoding.
    if saw_i && !m.undertag {
        m.italic = true;
    }
    // A shading fill that repeats the highlight color is just a highlight.
    if let (Some(h), Some(s)) = (&m.highlight, &m.shading) {
        if highlight_hex(h).is_some_and(|hex| hex.eq_ignore_ascii_case(s)) {
            m.shading = None;
        }
    }
}

/// `word/footnotes.xml` or `endnotes.xml` → id → flattened body
/// (`importNotes` in `src/import/footnotes.ts`).
pub fn parse_notes(xml: &str, rels_xml: Option<&str>) -> HashMap<String, Vec<Vec<NoteRun>>> {
    let mut out = HashMap::new();
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = Document::parse_with_options(xml, opts) else { return out };
    let rels = rels_xml.map(parse_rels).unwrap_or_default();
    for n in doc.root_element().children().filter(|c| is_w(c, "footnote") || is_w(c, "endnote")) {
        if matches!(wattr(&n, "type"), Some("separator") | Some("continuationSeparator") | Some("continuationNotice")) {
            continue;
        }
        let Some(id) = wattr(&n, "id") else { continue };
        let mut paras = Vec::new();
        for p in n.children().filter(|c| is_w(c, "p")) {
            let mut runs: Vec<NoteRun> = Vec::new();
            let mut saw_marker = false;
            fn walk(node: Node, link: Option<&str>, rels: &HashMap<String, String>, runs: &mut Vec<NoteRun>, saw: &mut bool) {
                for c in node.children().filter(|c| c.is_element()) {
                    if is_w(&c, "r") {
                        let mut r = NoteRun { link: link.map(str::to_string), ..Default::default() };
                        for rc in c.children().filter(|x| x.is_element()) {
                            match local(&rc) {
                                "t" => r.text.push_str(rc.text().unwrap_or("")),
                                "tab" => r.text.push('\t'),
                                "br" => r.text.push('\n'),
                                "footnoteRef" | "endnoteRef" => *saw = true,
                                "rPr" => {
                                    for pr in rc.children().filter(|x| x.is_element()) {
                                        let on = !matches!(wattr(&pr, "val"), Some("0") | Some("false"));
                                        match local(&pr) {
                                            "b" if on => r.bold = true,
                                            "i" if on => r.italic = true,
                                            "u" if wattr(&pr, "val") != Some("none") => r.underline = true,
                                            _ => {}
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !r.text.is_empty() {
                            runs.push(r);
                        }
                    } else if is_w(&c, "hyperlink") {
                        let target = c.attribute((R_NS, "id")).and_then(|id| rels.get(id)).map(String::as_str);
                        walk(c, target.or(link), rels, runs, saw);
                    }
                }
            }
            walk(p, None, &rels, &mut runs, &mut saw_marker);
            if saw_marker {
                while runs.first().is_some_and(|r| r.text.trim().is_empty()) {
                    runs.remove(0);
                }
                if let Some(f) = runs.first_mut() {
                    f.text = f.text.trim_start().to_string();
                }
            }
            if !runs.is_empty() {
                paras.push(runs);
            }
        }
        out.insert(id.to_string(), paras);
    }
    out
}

/// `word/comments.xml` + `commentsExtended.xml` → threads
/// (`src/import/comments.ts`). Replies link to parents through the
/// first paragraph's `w14:paraId`.
pub fn parse_comments(xml: &str, extended: Option<&str>) -> Vec<Thread> {
    const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = Document::parse_with_options(xml, opts) else { return Vec::new() };
    struct Raw {
        c: Comment,
        para_id: Option<String>,
    }
    let mut raws: Vec<Raw> = Vec::new();
    for n in doc.root_element().children().filter(|c| is_w(c, "comment")) {
        let Some(id) = wattr(&n, "id") else { continue };
        let paras: Vec<Node> = n.children().filter(|c| is_w(c, "p")).collect();
        let text = paras
            .iter()
            .map(|p| p.descendants().filter(|d| is_w(d, "t")).filter_map(|t| t.text()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let para_id = paras.first().and_then(|p| p.attribute((W14, "paraId"))).map(str::to_string);
        let author = wattr(&n, "author").unwrap_or("").to_string();
        raws.push(Raw {
            c: Comment {
                id: id.to_string(),
                kind: if author.ends_with("AI") { "ai".into() } else { "human".into() },
                author,
                initials: wattr(&n, "initials").unwrap_or("").to_string(),
                date: wattr(&n, "date").unwrap_or("").to_string(),
                text,
                parent_id: None,
                resolved: false,
            },
            para_id,
        });
    }
    let mut parent_by_para: HashMap<String, String> = HashMap::new();
    let mut done_by_para: HashMap<String, bool> = HashMap::new();
    if let Some(ext) = extended.and_then(|x| Document::parse_with_options(x, opts).ok()) {
        for e in ext.descendants().filter(|d| d.is_element() && d.tag_name().name() == "commentEx") {
            let get = |name: &str| e.attributes().find(|a| a.name() == name).map(|a| a.value().to_string());
            if let Some(pid) = get("paraId") {
                if let Some(parent) = get("paraIdParent") {
                    parent_by_para.insert(pid.clone(), parent);
                }
                if let Some(done) = get("done") {
                    done_by_para.insert(pid, done != "0" && done != "false");
                }
            }
        }
    }
    let id_by_para: HashMap<String, String> =
        raws.iter().filter_map(|r| r.para_id.clone().map(|p| (p, r.c.id.clone()))).collect();
    let parent_of = |r: &Raw| -> Option<String> {
        let pp = parent_by_para.get(r.para_id.as_ref()?)?;
        id_by_para.get(pp).cloned()
    };
    let parents: Vec<Option<String>> = raws.iter().map(|r| parent_of(r)).collect();
    let root_of = |mut i: usize| -> usize {
        let mut seen = std::collections::HashSet::new();
        while let Some(p) = &parents[i] {
            if !seen.insert(i) {
                break;
            }
            match raws.iter().position(|r| &r.c.id == p) {
                Some(j) => i = j,
                None => break,
            }
        }
        i
    };
    let mut threads: Vec<Thread> = Vec::new();
    for i in 0..raws.len() {
        let root = root_of(i);
        let mut c = raws[i].c.clone();
        c.parent_id = parents[i].clone();
        if i == root {
            c.resolved = raws[i].para_id.as_ref().and_then(|p| done_by_para.get(p)).copied().unwrap_or(false);
        }
        let tid = raws[root].c.id.clone();
        match threads.iter_mut().find(|t| t.id == tid) {
            Some(t) => {
                if i == root {
                    t.comments.insert(0, c);
                } else {
                    t.comments.push(c);
                }
            }
            None => threads.push(Thread { id: tid, comments: vec![c] }),
        }
    }
    threads
}

fn parse_styles(xml: &str) -> HashMap<String, StyleInfo> {
    let mut map = HashMap::new();
    let Ok(doc) = Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }) else {
        return map;
    };
    for s in doc.root_element().children().filter(|c| is_w(c, "style")) {
        let Some(id) = wattr(&s, "styleId") else { continue };
        let mut info = StyleInfo { kind: wattr(&s, "type").map(str::to_string), ..Default::default() };
        for c in s.children().filter(|c| c.is_element()) {
            match local(&c) {
                "name" => info.name = wattr(&c, "val").map(str::to_string),
                "basedOn" => info.based_on = wattr(&c, "val").map(str::to_string),
                "pPr" => {
                    if let Some(o) = c.children().find(|x| is_w(x, "outlineLvl")) {
                        info.outline = wattr(&o, "val").and_then(|v| v.parse().ok());
                    }
                }
                "rPr" => {
                    if let Some(b) = c.children().find(|x| is_w(x, "b")) {
                        info.bold = Some(!matches!(wattr(&b, "val"), Some("0") | Some("false")));
                    }
                }
                _ => {}
            }
        }
        map.insert(id.to_string(), info);
    }
    map
}

fn parse_rels(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(doc) = Document::parse(xml) else { return map };
    for r in doc.root_element().children().filter(|c| c.is_element()) {
        if let (Some(id), Some(t)) = (r.attribute("Id"), r.attribute("Target")) {
            map.insert(id.to_string(), t.to_string());
        }
    }
    map
}

/// Two headings can arrive with one id (a copy-pasted Word section keeps
/// its bookmark name). Later duplicates get fresh ids.
fn dedupe_ids(doc: &mut Doc) {
    let mut seen = std::collections::HashSet::new();
    for p in &mut doc.paras {
        if let Some(id) = &p.id {
            if !seen.insert(id.clone()) {
                p.id = Some(new_heading_id());
            }
        }
    }
}

fn local<'a>(n: &Node<'a, '_>) -> &'a str {
    n.tag_name().name()
}

fn is_w(n: &Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(W_NS)
}

fn wattr<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attribute((W_NS, name))
}

fn is_hex6(s: &str) -> bool {
    s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// http(s), mailto, relative and fragment links only (`isSafeLinkHref`).
pub fn is_safe_link(href: &str) -> bool {
    let h = href.trim_start();
    match h.find(':') {
        None => true,
        Some(i) => {
            let scheme = &h[..i];
            let looks_like_scheme = scheme
                .chars()
                .enumerate()
                .all(|(k, c)| if k == 0 { c.is_ascii_alphabetic() } else { c.is_ascii_alphanumeric() || "+.-".contains(c) });
            if !looks_like_scheme || scheme.is_empty() {
                return true;
            }
            matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "mailto")
        }
    }
}

/// RGB a highlight name paints (`src/ooxml/highlight-colors.ts`).
pub fn highlight_hex(name: &str) -> Option<&'static str> {
    const T: &[(&str, &str)] = &[
        ("yellow", "FFFF00"),
        ("green", "00FF00"),
        ("cyan", "00FFFF"),
        ("magenta", "FF00FF"),
        ("blue", "0000FF"),
        ("red", "FF0000"),
        ("darkBlue", "000080"),
        ("darkCyan", "008080"),
        ("darkGreen", "008000"),
        ("darkMagenta", "800080"),
        ("darkRed", "800000"),
        ("darkYellow", "808000"),
        ("darkGray", "808080"),
        ("lightGray", "C0C0C0"),
        ("black", "000000"),
        ("white", "FFFFFF"),
    ];
    T.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, h)| *h)
}

/// One string custom property (`readCustomProperty`).
pub fn custom_property(xml: &str, name: &str) -> Option<String> {
    let x = roxmltree::Document::parse(xml).ok()?;
    let p = x.descendants().find(|n| n.has_tag_name("property") && n.attribute("name") == Some(name))?;
    Some(p.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect())
}

/// The starred heading ids in `docProps/custom.xml`, in property order.
pub fn starred_ids_from_custom(xml: &str) -> Vec<String> {
    let Ok(x) = roxmltree::Document::parse(xml) else { return Vec::new() };
    let mut chunks: Vec<(usize, String)> = Vec::new();
    for p in x.descendants().filter(|n| n.has_tag_name("property")) {
        let name = p.attribute("name").unwrap_or("");
        let Some(rest) = name.strip_prefix("cmirStarred") else { continue };
        let idx = if rest.is_empty() { 1 } else if let Ok(n) = rest.parse::<usize>() { n } else { continue };
        let text: String = p.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
        chunks.push((idx, text));
    }
    chunks.sort_by_key(|c| c.0);
    chunks.iter().flat_map(|(_, c)| c.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()).collect()
}
