//! [`Doc`] → `.docx`. Port of the core of `src/export/exporter.ts` and the
//! package boilerplate in `src/ooxml/docx.ts`: canonical Verbatim styles,
//! the `Debate.dotm` attached-template hook, compatibility mode 15,
//! heading-id bookmarks, hyperlinks, raw tables.

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use crate::docx_import::{R_NS, W_NS};
use crate::model::*;
use crate::tablegrid::Grid;

const PROLOG: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const STYLES_TEMPLATE: &str = include_str!("../assets/styles.xml");

#[derive(Clone, Debug)]
pub struct ExportOptions {
    /// Literal docDefaults font in styles.xml.
    pub default_font: String,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { default_font: "Calibri".into() }
    }
}

pub fn canonical_styles_xml(font: &str) -> String {
    STYLES_TEMPLATE.replace("@@FONT@@", &esc_attr(font))
}

pub fn export_docx(doc: &Doc, opts: &ExportOptions) -> Vec<u8> {
    let DocumentParts { xml: document_xml, links, images, footnotes, endnotes, num_ids } = document_parts(doc);
    let mut rels = String::from(PROLOG);
    rels.push_str("\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    rels.push_str("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
    rels.push_str("<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>");
    for (id, target) in &links {
        let external = !target.starts_with('#');
        rels.push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\"{}/>",
            esc_attr(target),
            if external { " TargetMode=\"External\"" } else { "" }
        ));
    }
    if !num_ids.is_empty() {
        rels.push_str("<Relationship Id=\"rIdNumbering\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>");
    }
    if !footnotes.is_empty() {
        rels.push_str("<Relationship Id=\"rIdFootnotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>");
    }
    if !endnotes.is_empty() {
        rels.push_str("<Relationship Id=\"rIdEndnotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes\" Target=\"endnotes.xml\"/>");
    }
    let live = doc.live_threads();
    if !live.is_empty() {
        rels.push_str("<Relationship Id=\"rIdComments\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>");
        rels.push_str("<Relationship Id=\"rIdCommentsEx\" Type=\"http://schemas.microsoft.com/office/2011/relationships/commentsExtended\" Target=\"commentsExtended.xml\"/>");
    }
    for (id, target, _) in &images {
        rels.push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>"
        ));
    }
    rels.push_str("</Relationships>");

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut put = |name: &str, body: &str| {
            zip.start_file(name, o).expect("zip entry");
            zip.write_all(body.as_bytes()).expect("zip write");
        };
        let mut overrides = String::new();
        if !live.is_empty() {
            overrides.push_str("  <Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>\n  <Override PartName=\"/word/commentsExtended.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml\"/>\n");
            let (c, x) = comments_parts(&live);
            put("word/comments.xml", &c);
            put("word/commentsExtended.xml", &x);
        }
        if !num_ids.is_empty() {
            overrides.push_str("  <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\n");
            put("word/numbering.xml", &numbering_xml(&num_ids));
        }
        for (endnote, list) in [(false, &footnotes), (true, &endnotes)] {
            if list.is_empty() {
                continue;
            }
            let name = if endnote { "endnotes" } else { "footnotes" };
            overrides.push_str(&format!("  <Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{name}+xml\"/>\n"));
            let (x, r) = notes_part(endnote, list);
            put(&format!("word/{name}.xml"), &x);
            if let Some(r) = r {
                put(&format!("word/_rels/{name}.xml.rels"), &r);
            }
        }
        // The document's id (`writeDocId`: version history, Learn) and its
        // starred headings (`starred.ts`) ride in custom document properties.
        let mut props: Vec<(String, String)> = Vec::new();
        if let Some(id) = doc.doc_id.as_deref().filter(|i| !i.is_empty()) {
            props.push(("cmirDocId".into(), id.to_string()));
        }
        for (i, c) in starred_chunks(doc).into_iter().enumerate() {
            props.push((starred_prop_name(i), c));
        }
        let mut top_rels = TOP_LEVEL_RELS_XML.to_string();
        if !props.is_empty() {
            overrides.push_str("  <Override PartName=\"/docProps/custom.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/>\n");
            top_rels = top_rels.replace("</Relationships>", "  <Relationship Id=\"rIdCustom\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties\" Target=\"docProps/custom.xml\"/>\n</Relationships>");
            let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">");
            for (i, (name, value)) in props.iter().enumerate() {
                x.push_str(&format!("<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{}\" name=\"{}\"><vt:lpwstr>{}</vt:lpwstr></property>", i + 2, name, esc_text(value)));
            }
            x.push_str("</Properties>");
            put("docProps/custom.xml", &x);
        }
        put("[Content_Types].xml", &CONTENT_TYPES_XML.replace("</Types>", &format!("{overrides}</Types>")));
        put("_rels/.rels", &top_rels);
        put("word/document.xml", &document_xml);
        put("word/styles.xml", &canonical_styles_xml(&opts.default_font));
        put("word/settings.xml", SETTINGS_XML);
        put("word/_rels/settings.xml.rels", SETTINGS_RELS_XML);
        put("word/_rels/document.xml.rels", &rels);
        // Already-compressed formats are stored, not deflated again.
        let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (_, target, img) in &images {
            let compressed = matches!(img.content_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp");
            zip.start_file(format!("word/{target}"), if compressed { stored } else { o }).expect("zip entry");
            zip.write_all(&img.data).expect("zip write");
        }
        zip.finish().expect("zip finish");
    }
    buf.into_inner()
}

pub type ImagePart = (String, String, std::sync::Arc<Image>);

/// `word/document.xml` plus the hyperlink relationships it references.
pub fn document_xml(doc: &Doc) -> (String, Vec<(String, String)>) {
    let p = document_parts(doc);
    (p.xml, p.links)
}

/// Everything the document body references.
pub struct DocumentParts {
    pub xml: String,
    /// Hyperlink relationships: (id, target).
    pub links: Vec<(String, String)>,
    pub images: Vec<ImagePart>,
    pub footnotes: Vec<std::sync::Arc<Note>>,
    pub endnotes: Vec<std::sync::Arc<Note>>,
    /// numIds used by numbered cards (empty = no numbering part).
    pub num_ids: Vec<u32>,
}

/// `word/document.xml`, hyperlink rels (id, target) and image parts
/// (id, target under word/, image).
pub fn document_parts(doc: &Doc) -> DocumentParts {
    let mut out = String::with_capacity(doc.paras.len() * 200);
    out.push_str(PROLOG);
    out.push_str("\n<w:document");
    let mut declared: Vec<(String, String)> = vec![
        ("w".into(), W_NS.into()),
        ("r".into(), R_NS.into()),
        ("w14".into(), "http://schemas.microsoft.com/office/word/2010/wordml".into()),
        ("mc".into(), "http://schemas.openxmlformats.org/markup-compatibility/2006".into()),
    ];
    let uses_raw = doc.paras.iter().any(|p| p.kind == Kind::Raw);
    if uses_raw {
        for (p, u) in &doc.raw_namespaces {
            if !declared.iter().any(|(dp, _)| dp == p) {
                declared.push((p.clone(), u.clone()));
            }
        }
    }
    for (p, u) in &declared {
        out.push_str(&format!(" xmlns:{p}=\"{}\"", esc_attr(u)));
    }
    // Only w14 is guaranteed declared; listing undeclared prefixes in
    // mc:Ignorable makes Word reject the file.
    out.push_str(" mc:Ignorable=\"w14\"><w:body>");

    // Card numbering (`assignDocxNumbering`): a fresh numId at the first
    // numbered card after every restart boundary.
    let mut num_ids: Vec<u32> = Vec::new();
    let mut num_of: Vec<Option<(u32, u32)>> = vec![None; doc.paras.len()];
    {
        let (mut next, mut cur, mut need_new) = (1u32, 0u32, true);
        for (i, p) in doc.paras.iter().enumerate() {
            match p.kind {
                Kind::Pocket | Kind::Hat => need_new = true,
                Kind::Block => {
                    if p.num_restart {
                        need_new = true;
                    }
                }
                Kind::Tag | Kind::Analytic => {
                    if p.num_restart {
                        need_new = true;
                    }
                    if p.num_role == NumRole::None {
                        continue;
                    }
                    if need_new {
                        cur = next;
                        next += 1;
                        num_ids.push(cur);
                        need_new = false;
                    }
                    num_of[i] = Some((cur, if p.num_role == NumRole::Number { 0 } else { 1 }));
                }
                _ => {}
            }
        }
    }
    let live = doc.live_threads();
    let mut e = Emit {
        out,
        live_ids: live.iter().map(|t| t.id.as_str()).collect(),
        // Every comment of a thread brackets the thread's text, as Word does.
        comment_ids: live.iter().map(|t| (t.id.as_str(), t.comments.iter().map(|c| c.id.as_str()).collect())).collect(),
        doc_pr: 1,
        ..Default::default()
    };
    for (pi, p) in doc.paras.iter().enumerate() {
        if p.kind != Kind::Raw {
            e.para(p, num_of[pi]);
            continue;
        }
        match (&p.raw, &p.grid) {
            // A commented table is rebuilt: its comments may have changed.
            (Some(raw), Some(_)) if !raw.contains("comment") => e.kept(raw),
            (_, Some(g)) => e.table(g),
            (Some(raw), None) => e.kept(raw),
            (None, None) => {}
        }
    }
    let Emit { mut out, links, images, footnotes, endnotes, .. } = e;
    out.push_str(
        "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>",
    );
    out.push_str("</w:body></w:document>");
    DocumentParts { xml: out, links, images, footnotes, endnotes, num_ids }
}

/// What writing the body gathers on the way.
#[derive(Default)]
struct Emit<'d> {
    out: String,
    links: Vec<(String, String)>,
    images: Vec<ImagePart>,
    footnotes: Vec<std::sync::Arc<Note>>,
    endnotes: Vec<std::sync::Arc<Note>>,
    live_ids: Vec<&'d str>,
    comment_ids: std::collections::HashMap<&'d str, Vec<&'d str>>,
    doc_pr: u32,
    bookmark: u32,
}

impl Emit<'_> {
    /// XML kept from the original file, its links and pictures as this file's.
    fn kept(&mut self, raw: &str) {
        let xml = restore_rels(raw, &mut self.links, &mut self.images);
        self.out.push_str(&xml);
    }

    fn para(&mut self, p: &Para, num: Option<(u32, u32)>) {
        let Emit { out, links, images, footnotes, endnotes, live_ids, comment_ids, doc_pr, bookmark } = self;
        out.push_str("<w:p>");
        let mut ppr = String::new();
        if let Some(s) = p.kind.pstyle() {
            ppr.push_str(&format!("<w:pStyle w:val=\"{s}\"/>"));
        }
        if !p.spacing.is_empty() {
            ppr.push_str("<w:spacing");
            for (k, v) in &p.spacing {
                ppr.push_str(&format!(" {k}=\"{}\"", esc_attr(v)));
            }
            ppr.push_str("/>");
        }
        if p.indent > 0 {
            ppr.push_str(&format!("<w:ind w:left=\"{}\"/>", p.indent));
        }
        if let Some(a) = &p.align {
            ppr.push_str(&format!("<w:jc w:val=\"{}\"/>", esc_attr(a)));
        }
        if let Some((id, lvl)) = num {
            ppr.push_str(&format!("<w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"{id}\"/></w:numPr>"));
        }
        if !ppr.is_empty() {
            out.push_str("<w:pPr>");
            out.push_str(&ppr);
            out.push_str("</w:pPr>");
        }
        let id = if p.kind.is_heading() { p.id.as_deref() } else { None };
        if let Some(id) = id {
            out.push_str(&format!(
                "<w:bookmarkStart w:id=\"{bookmark}\" w:name=\"{}{}\"/>",
                HEADING_BOOKMARK_PREFIX,
                esc_attr(id)
            ));
        }
        let mut open_link: Option<&str> = None;
        let mut open_comments: Vec<&str> = Vec::new();
        for r in &p.runs {
            // Comment ranges close before the hyperlink logic so brackets
            // never straddle a <w:hyperlink> boundary.
            let wanted: Vec<&str> = r.marks.comments.iter().map(String::as_str).filter(|id| live_ids.contains(id)).collect();
            if open_comments.iter().any(|id| !wanted.contains(id)) && open_link.is_some() {
                out.push_str("</w:hyperlink>");
                open_link = None;
            }
            close_comments(out, &mut open_comments, &wanted, comment_ids);
            for id in &wanted {
                if !open_comments.contains(id) {
                    if open_link.is_some() {
                        out.push_str("</w:hyperlink>");
                        open_link = None;
                    }
                    for cid in comment_ids.get(id).into_iter().flatten() {
                        out.push_str(&format!("<w:commentRangeStart w:id=\"{}\"/>", esc_attr(cid)));
                    }
                    open_comments.push(id);
                }
            }
            let link = r.marks.link.as_deref();
            if link != open_link {
                if open_link.is_some() {
                    out.push_str("</w:hyperlink>");
                }
                if let Some(href) = link {
                    if let Some(anchor) = href.strip_prefix('#') {
                        out.push_str(&format!("<w:hyperlink w:anchor=\"{}\">", esc_attr(anchor)));
                    } else {
                        let rid = match links.iter().find(|(_, t)| t == href) {
                            Some((id, _)) => id.clone(),
                            None => {
                                let id = format!("rId{}", links.len() + 10);
                                links.push((id.clone(), href.to_string()));
                                id
                            }
                        };
                        out.push_str(&format!("<w:hyperlink r:id=\"{rid}\">"));
                    }
                }
                open_link = link;
            }
            if let Some(note) = &r.note {
                let list = if note.endnote { &mut *endnotes } else { &mut *footnotes };
                list.push(note.clone());
                let tag = if note.endnote { "w:endnoteReference" } else { "w:footnoteReference" };
                out.push_str(&format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><{tag} w:id=\"{}\"/></w:r>", list.len()));
                continue;
            }
            match &r.image {
                Some(img) => {
                    // One media part per distinct image (pasted copies share bytes).
                    let rid = match images.iter().find(|(_, _, i)| std::sync::Arc::ptr_eq(i, img)) {
                        Some((id, _, _)) => id.clone(),
                        None => {
                            let id = format!("rIdImg{}", images.len() + 1);
                            let target = format!("media/image{}.{}", images.len() + 1, img.extension());
                            images.push((id.clone(), target, img.clone()));
                            id
                        }
                    };
                    out.push_str("<w:r>");
                    out.push_str(&rpr_xml(&Marks { link: None, ..r.marks.clone() }));
                    out.push_str(&drawing_xml(&rid, img, *doc_pr));
                    out.push_str("</w:r>");
                    *doc_pr += 1;
                }
                None => emit_run(out, r),
            }
        }
        if open_link.is_some() {
            out.push_str("</w:hyperlink>");
        }
        // Ranges close at the paragraph end (Word handles per-paragraph
        // ranges most predictably); the next paragraph reopens them.
        close_comments(out, &mut open_comments, &[], comment_ids);
        if id.is_some() {
            out.push_str(&format!("<w:bookmarkEnd w:id=\"{bookmark}\"/>"));
            *bookmark += 1;
        }
        out.push_str("</w:p>");
    }

    /// `emitTable`. A cell a taller one above covers continues it; one beside
    /// a wider one is not written at all.
    fn table(&mut self, g: &Grid) {
        let cols = g.cols().max(1);
        let width = |c: usize| g.widths.get(c).filter(|w| **w > 0).map_or(9350 / cols, |w| *w as usize * 15);
        self.out.push_str("<w:tbl><w:tblPr>");
        self.out.push_str(g.tbl_pr.as_deref().unwrap_or(
            "<w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>\
<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
<w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
</w:tblBorders>",
        ));
        self.out.push_str("</w:tblPr><w:tblGrid>");
        for c in 0..cols {
            self.out.push_str(&format!("<w:gridCol w:w=\"{}\"/>", width(c)));
        }
        self.out.push_str("</w:tblGrid>");
        for r in 0..g.rows() {
            self.out.push_str("<w:tr>");
            for c in 0..cols {
                let (r0, c0) = g.origin(r, c);
                if c0 != c {
                    continue;
                }
                let (cs, rs) = g.spans[r0][c0];
                let (cell, below) = (g.cell(r0, c0), r0 < r);
                let w: usize = (c..(c + cs as usize).min(cols)).map(width).sum();
                self.out.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"));
                if cs > 1 {
                    self.out.push_str(&format!("<w:gridSpan w:val=\"{cs}\"/>"));
                }
                if rs > 1 {
                    self.out.push_str(if below { "<w:vMerge/>" } else { "<w:vMerge w:val=\"restart\"/>" });
                }
                if !below {
                    self.out.push_str(cell.tc_pr.as_deref().unwrap_or(""));
                }
                self.out.push_str("</w:tcPr>");
                match cell.xml.as_deref().filter(|x| !x.contains("comment")) {
                    _ if below => self.out.push_str("<w:p/>"),
                    Some(x) => self.kept(x),
                    None => cell.paras.iter().for_each(|p| self.para(p, None)),
                }
                self.out.push_str("</w:tc>");
            }
            self.out.push_str("</w:tr>");
        }
        self.out.push_str("</w:tbl>");
    }
}

/// `word/numbering.xml` (`buildNumberingXml`): one abstractNum (`1.` /
/// `a.`) and a `<w:num>` per run, each restating its start so Word
/// restarts where CardMirror does.
pub fn numbering_xml(num_ids: &[u32]) -> String {
    let mut x = format!("{PROLOG}\n<w:numbering xmlns:w=\"{W_NS}\"><w:abstractNum w:abstractNumId=\"0\">\
<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/></w:lvl>\
<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"%2.\"/><w:lvlJc w:val=\"left\"/></w:lvl></w:abstractNum>");
    for id in num_ids {
        x.push_str(&format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"0\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride><w:lvlOverride w:ilvl=\"1\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"));
    }
    x.push_str("</w:numbering>");
    x
}

/// `word/footnotes.xml` or `endnotes.xml` and its rels (`buildNotesXml`).
pub fn notes_part(endnote: bool, notes: &[std::sync::Arc<Note>]) -> (String, Option<String>) {
    let (root, tag, rf) = if endnote { ("w:endnotes", "w:endnote", "w:endnoteRef") } else { ("w:footnotes", "w:footnote", "w:footnoteRef") };
    let mut rels: Vec<String> = Vec::new();
    let mut x = format!("{PROLOG}\n<{root} xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\">");
    let sep = "<w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>";
    x.push_str(&format!("<{tag} w:type=\"separator\" w:id=\"-1\">{sep}<w:r><w:separator/></w:r></w:p></{tag}>"));
    x.push_str(&format!("<{tag} w:type=\"continuationSeparator\" w:id=\"0\">{sep}<w:r><w:continuationSeparator/></w:r></w:p></{tag}>"));
    for (k, n) in notes.iter().enumerate() {
        x.push_str(&format!("<{tag} w:id=\"{}\">", k + 1));
        let empty = vec![vec![]];
        let paras = if n.content.is_empty() { &empty } else { &n.content };
        for (i, runs) in paras.iter().enumerate() {
            x.push_str("<w:p>");
            if i == 0 {
                x.push_str(&format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><{rf}/></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>"));
            }
            for r in runs {
                let mut pr = String::new();
                if r.bold {
                    pr.push_str("<w:b/>");
                }
                if r.italic {
                    pr.push_str("<w:i/>");
                }
                if r.underline {
                    pr.push_str("<w:u w:val=\"single\"/>");
                }
                let rpr = if pr.is_empty() { String::new() } else { format!("<w:rPr>{pr}</w:rPr>") };
                let body = format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>", esc_text(&r.text));
                match &r.link {
                    Some(l) => {
                        let id = format!("rIdN{}", rels.len() + 1);
                        rels.push(format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc_attr(l)));
                        x.push_str(&format!("<w:hyperlink r:id=\"{id}\" w:history=\"1\">{body}</w:hyperlink>"));
                    }
                    None => x.push_str(&body),
                }
            }
            x.push_str("</w:p>");
        }
        x.push_str(&format!("</{tag}>"));
    }
    x.push_str(&format!("</{root}>"));
    let r = (!rels.is_empty()).then(|| format!("{PROLOG}\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", rels.concat()));
    (x, r)
}

fn close_comments<'a>(
    out: &mut String,
    open: &mut Vec<&'a str>,
    wanted: &[&'a str],
    ids: &std::collections::HashMap<&str, Vec<&str>>,
) {
    open.retain(|id| {
        if wanted.contains(id) {
            return true;
        }
        for cid in ids.get(id).into_iter().flatten() {
            out.push_str(&format!("<w:commentRangeEnd w:id=\"{}\"/>", esc_attr(cid)));
            out.push_str(&format!(
                "<w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr><w:commentReference w:id=\"{}\"/></w:r>",
                esc_attr(cid)
            ));
        }
        false
    });
}

/// `word/comments.xml` and `word/commentsExtended.xml`
/// (`buildCommentsXml` / `buildCommentsExtendedXml`).
pub fn comments_parts(threads: &[&Thread]) -> (String, String) {
    let mut c = String::from(PROLOG);
    c.push_str("<w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">");
    let mut x = String::from(PROLOG);
    x.push_str("<w15:commentsEx xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\">");
    let mut next = 1u32;
    let mut para_of: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    for t in threads {
        for cm in &t.comments {
            let pid = format!("{next:08X}");
            next += 1;
            para_of.insert(cm.id.as_str(), pid.clone());
            c.push_str(&format!(
                "<w:comment w:id=\"{}\" w:author=\"{}\" w:date=\"{}\" w:initials=\"{}\">",
                esc_attr(&cm.id),
                esc_attr(&cm.author),
                esc_attr(&cm.date),
                esc_attr(&cm.initials)
            ));
            for (k, line) in cm.text.split('\n').enumerate() {
                let id_attr = if k == 0 { format!(" w14:paraId=\"{pid}\"") } else { String::new() };
                c.push_str(&format!("<w:p{id_attr}><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc_text(line)));
            }
            c.push_str("</w:comment>");
        }
        let done = if t.resolved() { "1" } else { "0" };
        for cm in &t.comments {
            let pid = &para_of[cm.id.as_str()];
            let parent = cm.parent_id.as_deref().and_then(|p| para_of.get(p)).map(|pp| format!(" w15:paraIdParent=\"{pp}\"")).unwrap_or_default();
            x.push_str(&format!("<w15:commentEx w15:paraId=\"{pid}\" w15:done=\"{done}\"{parent}/>"));
        }
    }
    c.push_str("</w:comments>");
    x.push_str("</w15:commentsEx>");
    (c, x)
}

/// Inline picture drawing (`buildDrawingXml`): namespaces declared inline
/// so nothing extra is needed on `<w:document>`.
fn drawing_xml(rid: &str, img: &Image, id: u32) -> String {
    let cx = if img.width_emu > 0 { img.width_emu } else { 3_657_600 };
    let cy = if img.height_emu > 0 { img.height_emu } else { 2_743_200 };
    let alt = esc_attr(&img.alt);
    let name = format!("Picture {id}");
    format!(
        "<w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
<wp:docPr id=\"{id}\" name=\"{name}\" descr=\"{alt}\"/>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{name}\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

#[cfg(test)]
pub fn table_xml_for_test(g: &Grid) -> String {
    let mut e = Emit::default();
    e.table(g);
    e.out
}

/// A kept table's carried relationships back as this file's own: each
/// `cmlink-` target and `cmimg-` picture gets a relationship id.
fn restore_rels(raw: &str, links: &mut Vec<(String, String)>, images: &mut Vec<ImagePart>) -> String {
    use base64::Engine;
    use crate::docx_import::{CARRIED_IMAGE, CARRIED_LINK};
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    loop {
        let next = [CARRIED_LINK, CARRIED_IMAGE].into_iter().filter_map(|k| rest.find(&format!("\"{k}")).map(|i| (i, k))).min_by_key(|x| x.0);
        let Some((i, key)) = next else { break };
        out.push_str(&rest[..=i]);
        rest = &rest[i + 1 + key.len()..];
        let end = rest.find('"').unwrap_or(rest.len());
        let val = &rest[..end];
        rest = &rest[end..];
        if key == CARRIED_LINK {
            let target = b64.decode(val).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
            let rid = match links.iter().find(|(_, t)| *t == target) {
                Some((id, _)) => id.clone(),
                None => {
                    let id = format!("rId{}", links.len() + 10);
                    links.push((id.clone(), target));
                    id
                }
            };
            out.push_str(&rid);
        } else {
            let (ext, data) = val.split_once('-').unwrap_or(("bin", val));
            let data = b64.decode(data).unwrap_or_default();
            let content_type = Image::content_type_for(&format!("x.{ext}")).unwrap_or("application/octet-stream").to_string();
            let rid = match images.iter().find(|(_, _, im)| im.data == data) {
                Some((id, _, _)) => id.clone(),
                None => {
                    let img = std::sync::Arc::new(Image { data, content_type, width_emu: 0, height_emu: 0, alt: String::new() });
                    let id = format!("rIdImg{}", images.len() + 1);
                    let target = format!("media/image{}.{}", images.len() + 1, img.extension());
                    images.push((id.clone(), target, img));
                    id
                }
            };
            out.push_str(&rid);
        }
    }
    out.push_str(rest);
    out
}

fn emit_run(out: &mut String, r: &Run) {
    let rpr = rpr_xml(&r.marks);
    // Text, tabs, line breaks and no-break hyphens become separate
    // run children; one <w:r> holds them all.
    out.push_str("<w:r>");
    out.push_str(&rpr);
    let mut buf = String::new();
    let flush = |out: &mut String, buf: &mut String| {
        if !buf.is_empty() {
            let space = if buf.starts_with(' ') || buf.ends_with(' ') || buf.contains("  ") {
                " xml:space=\"preserve\""
            } else {
                ""
            };
            out.push_str(&format!("<w:t{space}>{}</w:t>", esc_text(buf)));
            buf.clear();
        }
    };
    for ch in r.text.chars() {
        match ch {
            '\t' => {
                flush(out, &mut buf);
                out.push_str("<w:tab/>");
            }
            '\u{2028}' | '\n' => {
                flush(out, &mut buf);
                out.push_str("<w:br/>");
            }
            '\u{2011}' => {
                flush(out, &mut buf);
                out.push_str("<w:noBreakHyphen/>");
            }
            '\u{00AD}' => {
                flush(out, &mut buf);
                out.push_str("<w:softHyphen/>");
            }
            c => buf.push(c),
        }
    }
    flush(out, &mut buf);
    out.push_str("</w:r>");
}

/// `<w:rPr>` in Word's element order (`rPrFromMarks`).
pub fn rpr_xml(m: &Marks) -> String {
    let mut p = String::new();
    let rstyle = match m.evidence {
        Some(Evidence::Cite) => Some("Style13ptBold"),
        Some(Evidence::Underline) => Some("StyleUnderline"),
        Some(Evidence::Emphasis) => Some("Emphasis"),
        None if m.undertag => Some("UndertagChar"),
        None if m.analytic => Some("AnalyticChar"),
        None => None,
    };
    if let Some(s) = rstyle {
        p.push_str(&format!("<w:rStyle w:val=\"{s}\"/>"));
    }
    if let Some(f) = m.font.as_deref().filter(|f| !f.is_empty()) {
        let f = esc_attr(f);
        p.push_str(&format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>"));
    }
    if m.bold {
        p.push_str("<w:b/>");
    } else if m.bold_off {
        p.push_str("<w:b w:val=\"0\"/>");
    }
    if m.italic || m.undertag {
        p.push_str("<w:i/><w:iCs/>");
    }
    if m.strike {
        p.push_str("<w:strike/>");
    }
    if let Some(c) = &m.color {
        p.push_str(&format!("<w:color w:val=\"{}\"/>", esc_attr(c)));
    }
    if let Some(hp) = m.size {
        p.push_str(&format!("<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>"));
    } else if m.pilcrow {
        // Verbatim's 6 pt pilcrow.
        p.push_str("<w:sz w:val=\"12\"/><w:szCs w:val=\"12\"/>");
    }
    if m.evidence == Some(Evidence::Underline) || m.underline_direct {
        p.push_str("<w:u w:val=\"single\"/>");
    }
    if let Some(h) = &m.highlight {
        p.push_str(&format!("<w:highlight w:val=\"{}\"/>", esc_attr(h)));
    }
    if let Some(s) = &m.shading {
        p.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", esc_attr(s)));
    }
    // CT_RPr puts vertAlign after shd.
    if m.superscript {
        p.push_str("<w:vertAlign w:val=\"superscript\"/>");
    } else if m.subscript {
        p.push_str("<w:vertAlign w:val=\"subscript\"/>");
    }
    if p.is_empty() {
        p
    } else {
        format!("<w:rPr>{p}</w:rPr>")
    }
}

pub fn esc_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            // Characters XML 1.0 can't carry.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn esc_attr(s: &str) -> String {
    esc_text(s).replace('"', "&quot;")
}

const CONTENT_TYPES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Default Extension="png" ContentType="image/png"/>
  <Default Extension="jpg" ContentType="image/jpeg"/>
  <Default Extension="jpeg" ContentType="image/jpeg"/>
  <Default Extension="gif" ContentType="image/gif"/>
  <Default Extension="bmp" ContentType="image/bmp"/>
  <Default Extension="svg" ContentType="image/svg+xml"/>
  <Default Extension="webp" ContentType="image/webp"/>
  <Default Extension="tiff" ContentType="image/tiff"/>
  <Default Extension="emf" ContentType="image/x-emf"/>
  <Default Extension="wmf" ContentType="image/x-wmf"/>
  <Default Extension="bin" ContentType="application/octet-stream"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>
</Types>"#;

/// `starredPropName`: cmirStarred, cmirStarred2, …
pub fn starred_prop_name(i: usize) -> String {
    if i == 0 { "cmirStarred".into() } else { format!("cmirStarred{}", i + 1) }
}

/// Starred heading ids, comma-joined in chunks of at most 240 chars
/// (`chunkStarredIds`; Word's dialog caps a value at 255).
fn starred_chunks(doc: &Doc) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for id in doc.paras.iter().filter(|p| p.starred && p.kind.is_heading()).filter_map(|p| p.id.as_deref()).filter(|id| !id.is_empty()) {
        if !cur.is_empty() && cur.len() + 1 + id.len() > 240 {
            chunks.push(std::mem::take(&mut cur));
            cur = id.to_string();
        } else {
            if !cur.is_empty() {
                cur.push(',');
            }
            cur.push_str(id);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

const TOP_LEVEL_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

// See the comments on SETTINGS_XML / SETTINGS_RELS_XML in src/ooxml/docx.ts:
// the attached-template hook lets Verbatim show its ribbon, and
// compatibilityMode 15 keeps Word out of Compatibility Mode. w:compat must
// follow w:attachedTemplate.
const SETTINGS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:attachedTemplate r:id="rId1"/>
  <w:compat>
    <w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/>
  </w:compat>
</w:settings>"#;

const SETTINGS_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/attachedTemplate" Target="file:///Debate.dotm" TargetMode="External"/></Relationships>"#;

#[cfg(test)]
mod table_span_tests {
    use super::*;

    #[test]
    fn merged_cells_survive_a_docx_round_trip() {
        let mut g = Grid::plain((0..3).map(|r| (0..3).map(|c| format!("{r}{c}")).collect()).collect());
        g.merge(0, 0, false).unwrap(); // wide
        g.merge(1, 2, true).unwrap(); // tall
        let xml = table_xml_for_test(&g);
        let back = Grid::from_xml(&xml).unwrap();
        assert_eq!(back.spans, g.spans);
        assert_eq!(back.text[0][0], "00\n01");
        assert_eq!(back.text[1][2], "12\n22");
    }
}
