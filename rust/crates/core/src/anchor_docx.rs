//! Anchoring a heading in a Word file so a linked copy can find it again.
//!
//! A linked copy re-locates its section by a stable heading id. A `.cmir`
//! carries one; a `.docx` only does when the heading paragraph holds a
//! `pmd-heading-<id>` bookmark. CardMirror's own saves write those, a raw Word
//! or Verbatim file has none. This adds ONE bookmark around the ONE paragraph
//! being linked, by splicing two elements into `word/document.xml` and copying
//! every other part of the zip byte for byte (`ensureHeadingAnchor`).

use crate::docx_import::{import_docx, W_NS};
use roxmltree::{Document, Node};
use std::io::{Cursor, Read, Write};

pub const HEADING_BOOKMARK_PREFIX: &str = "pmd-heading-";

#[derive(Debug, PartialEq, Eq)]
pub enum AnchorError {
    ParseFailed,
    /// No paragraph at that index: the file changed since it was read.
    ParagraphNotFound,
    /// The paragraph there isn't the heading: refuse to bookmark the wrong one.
    TextMismatch,
}

impl std::fmt::Display for AnchorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AnchorError::ParseFailed => "This Word file can't be prepared as a live source. Save it as .cmir.",
            AnchorError::ParagraphNotFound => "The Word file has changed since it was read. Pick the section again.",
            AnchorError::TextMismatch => "That heading isn't where it was in the Word file. Pick the section again.",
        })
    }
}

#[derive(Debug)]
pub struct Anchored {
    /// The file to write. The input unchanged when `added` is false.
    pub bytes: Vec<u8>,
    /// The id now anchored in the file (an existing bookmark's, or `desired_id`).
    pub heading_id: String,
    /// A bookmark was inserted, so the file must be written back.
    pub added: bool,
}

fn is_w(n: &Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Body paragraphs in order, the way the importer counts them (`walk_body`).
fn body_paragraphs<'a, 'i>(parent: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>) {
    for n in parent.children().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "p" => out.push(n),
            "sdt" => {
                if let Some(c) = n.children().find(|c| is_w(c, "sdtContent")) {
                    body_paragraphs(c, out);
                }
            }
            "customXml" => body_paragraphs(n, out),
            _ => {}
        }
    }
}

fn existing_bookmark(p: Node) -> Option<String> {
    p.children().filter(|c| is_w(c, "bookmarkStart")).find_map(|c| {
        let name = c.attributes().find(|a| a.name() == "name")?.value();
        name.strip_prefix(HEADING_BOOKMARK_PREFIX).filter(|id| !id.is_empty()).map(str::to_string)
    })
}

fn next_bookmark_id(xml: &str) -> u64 {
    let mut max = 0u64;
    let mut rest = xml;
    while let Some(i) = rest.find("id=\"") {
        let after = &rest[i + 4..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>() {
            max = max.max(n + 1);
        }
        rest = after;
    }
    max
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// Make the body paragraph `src_para` of `docx` findable by `desired_id`.
/// `expected_text` is the heading's text, checked against the paragraph found.
pub fn ensure_heading_anchor(docx: &[u8], src_para: u32, desired_id: &str, expected_text: &str) -> Result<Anchored, AnchorError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(docx)).map_err(|_| AnchorError::ParseFailed)?;
    let xml = {
        let mut f = zip.by_name("word/document.xml").map_err(|_| AnchorError::ParseFailed)?;
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(|_| AnchorError::ParseFailed)?;
        s
    };
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let tree = Document::parse_with_options(&xml, opts).map_err(|_| AnchorError::ParseFailed)?;
    let body = tree.root_element().children().find(|n| is_w(n, "body")).ok_or(AnchorError::ParseFailed)?;
    let mut paras = Vec::new();
    body_paragraphs(body, &mut paras);
    let p = *paras.get(src_para as usize).ok_or(AnchorError::ParagraphNotFound)?;
    let text: String = p.descendants().filter(|d| is_w(d, "t")).filter_map(|t| t.text()).collect();
    let (want, got) = (norm(expected_text), norm(&text));
    if !want.is_empty() && want != got {
        return Err(AnchorError::TextMismatch);
    }
    if let Some(id) = existing_bookmark(p) {
        return Ok(Anchored { bytes: docx.to_vec(), heading_id: id, added: false });
    }
    let pfx = p.lookup_prefix(W_NS).map(|x| format!("{x}:")).unwrap_or_default();
    let wid = next_bookmark_id(&xml);
    let start = format!("<{pfx}bookmarkStart {pfx}id=\"{wid}\" {pfx}name=\"{HEADING_BOOKMARK_PREFIX}{}\"/>", esc(desired_id));
    let end = format!("<{pfx}bookmarkEnd {pfx}id=\"{wid}\"/>");
    let range = p.range();
    let src = &xml[range.clone()];
    // A self-closed `<w:p/>` has no text, so it never passes the check above
    // unless the expected text is empty: nothing to bookmark.
    let close_at = range.start + src.rfind("</").ok_or(AnchorError::ParagraphNotFound)?;
    let open_at = match p.children().find(|c| is_w(c, "pPr")) {
        Some(ppr) => ppr.range().end,
        None => range.start + src.find('>').ok_or(AnchorError::ParseFailed)? + 1,
    };
    if open_at > close_at {
        return Err(AnchorError::ParseFailed);
    }
    let mut new_xml = String::with_capacity(xml.len() + start.len() + end.len());
    new_xml.push_str(&xml[..open_at]);
    new_xml.push_str(&start);
    new_xml.push_str(&xml[open_at..close_at]);
    new_xml.push_str(&end);
    new_xml.push_str(&xml[close_at..]);
    drop(tree);

    // Every other part is copied as it was.
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).map_err(|_| AnchorError::ParseFailed)?;
        if file.name() == "word/document.xml" {
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            out.start_file("word/document.xml", opts).map_err(|_| AnchorError::ParseFailed)?;
            out.write_all(new_xml.as_bytes()).map_err(|_| AnchorError::ParseFailed)?;
        } else {
            out.raw_copy_file(file).map_err(|_| AnchorError::ParseFailed)?;
        }
    }
    let bytes = out.finish().map_err(|_| AnchorError::ParseFailed)?.into_inner();

    // Self-check before this goes over the user's file: it must read back
    // and the heading must now carry the id.
    let (doc, report) = import_docx(&bytes).map_err(|_| AnchorError::ParseFailed)?;
    let ok = report.src_paras.iter().find(|(_, n)| *n == src_para).is_some_and(|(i, _)| doc.paras.get(*i).and_then(|p| p.id.as_deref()) == Some(desired_id));
    if !ok {
        return Err(AnchorError::ParseFailed);
    }
    Ok(Anchored { bytes, heading_id: desired_id.to_string(), added: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn make(doc_xml: &str) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("[Content_Types].xml", o).unwrap();
        z.write_all(b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>").unwrap();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc_xml.as_bytes()).unwrap();
        z.finish().unwrap().into_inner()
    }

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Pocket</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading4"/></w:pPr><w:r><w:t>A tag</w:t></w:r></w:p><w:p><w:r><w:t>body</w:t></w:r></w:p></w:body></w:document>"#;

    #[test]
    fn anchors_one_paragraph_and_reads_back_with_that_id() {
        let bytes = make(DOC);
        let (doc, rep) = import_docx(&bytes).unwrap();
        let (idx, src) = rep.src_paras.iter().copied().find(|(i, _)| doc.paras[*i].kind == Kind::Tag).unwrap();
        let tag_text = doc.paras[idx].text();
        let a = ensure_heading_anchor(&bytes, src, "11111111-2222-3333-4444-555555555555", &tag_text).unwrap();
        assert!(a.added);
        let (doc2, rep2) = import_docx(&a.bytes).unwrap();
        let i2 = rep2.src_paras.iter().find(|(_, n)| *n == src).unwrap().0;
        assert_eq!(doc2.paras[i2].id.as_deref(), Some("11111111-2222-3333-4444-555555555555"));
        // A second call finds the bookmark and writes nothing.
        let b = ensure_heading_anchor(&a.bytes, src, "other", &tag_text).unwrap();
        assert!(!b.added);
        assert_eq!(b.heading_id, "11111111-2222-3333-4444-555555555555");
    }

    #[test]
    fn refuses_the_wrong_paragraph() {
        let bytes = make(DOC);
        assert_eq!(ensure_heading_anchor(&bytes, 1, "x", "Something else").unwrap_err(), AnchorError::TextMismatch);
        assert_eq!(ensure_heading_anchor(&bytes, 99, "x", "A tag").unwrap_err(), AnchorError::ParagraphNotFound);
    }
}
