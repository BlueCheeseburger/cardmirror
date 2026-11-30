use cardmirror_core::docx_import::{import_xml, ImportReport};
use cardmirror_core::*;

fn m(f: impl FnOnce(&mut Marks)) -> Marks {
    let mut x = Marks::default();
    f(&mut x);
    x
}

fn sample() -> Doc {
    let mut tag = Para::new(
        Kind::Tag,
        vec![
            Run::plain("Warming causes "),
            Run::new("extinction", m(|m| m.underline_direct = true)),
        ],
    );
    tag.id = Some("11111111-2222-3333-4444-555555555555".into());
    let cite = Para::new(
        Kind::Normal,
        vec![Run::new("Smith 24", m(|m| m.evidence = Some(Evidence::Cite))), Run::plain(" (Professor, MIT)")],
    );
    let body = Para::new(
        Kind::Normal,
        vec![
            Run::plain("Some "),
            Run::new(
                "underlined & highlighted",
                m(|m| {
                    m.evidence = Some(Evidence::Underline);
                    m.highlight = Some("cyan".into());
                }),
            ),
            Run::plain(" text "),
            Run::new("emph", m(|m| m.evidence = Some(Evidence::Emphasis))),
            Run::new(" link", m(|m| m.link = Some("https://example.com/a?b=1&c=2".into()))),
            Run::new("  spaced\tTab", m(|m| {
                m.bold = true;
                m.size = Some(16);
                m.color = Some("FF0000".into());
                m.font = Some("Arial".into());
            })),
        ],
    );
    let mut d = Doc::new(vec![
        Para::text_para(Kind::Pocket, "1AC"),
        Para::text_para(Kind::Hat, "Advantage"),
        Para::text_para(Kind::Block, "Warming"),
        tag,
        cite,
        body,
        Para::text_para(Kind::Analytic, "This is an analytic"),
        Para::text_para(Kind::Undertag, "undertag text"),
        Para::new(Kind::Tag, vec![Run::new("not bold", m(|m| m.bold_off = true))]),
    ]);
    d.paras.iter_mut().for_each(|p| p.normalize());
    d
}

fn read_docx_part(bytes: &[u8], name: &str) -> Option<String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

#[test]
fn docx_round_trip_preserves_structure_and_marks() {
    let doc = sample();
    let bytes = export_docx(&doc, &ExportOptions::default());
    let (back, report) = import_docx(&bytes).expect("import");
    assert_eq!(report, ImportReport::default());
    assert_eq!(back.paras.len(), doc.paras.len());
    for (a, b) in doc.paras.iter().zip(&back.paras) {
        assert_eq!(a.kind, b.kind, "kind of {:?}", a.text());
        assert_eq!(a.runs, b.runs, "runs of {:?}", a.text());
        if a.kind.is_heading() {
            assert_eq!(a.id, b.id);
        }
    }
}

#[test]
fn exported_parts_are_well_formed_xml() {
    let bytes = export_docx(&sample(), &ExportOptions { default_font: "Times \"New\" & Roman".into() });
    for part in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/styles.xml",
        "word/settings.xml",
        "word/_rels/settings.xml.rels",
        "word/_rels/document.xml.rels",
    ] {
        let s = read_docx_part(&bytes, part).unwrap_or_else(|| panic!("missing {part}"));
        roxmltree::Document::parse(&s).unwrap_or_else(|e| panic!("{part}: {e}"));
    }
    let doc = read_docx_part(&bytes, "word/document.xml").unwrap();
    assert!(doc.contains(r#"<w:rStyle w:val="StyleUnderline"/>"#));
    assert!(doc.contains(r#"<w:u w:val="single"/>"#));
    assert!(doc.contains(r#"<w:b w:val="0"/>"#));
    assert!(doc.contains("pmd-heading-11111111-2222-3333-4444-555555555555"));
    let settings = read_docx_part(&bytes, "word/_rels/settings.xml.rels").unwrap();
    assert!(settings.contains("Debate.dotm"));
}

#[test]
fn underline_follows_slot() {
    // Named underline in a structural slot becomes direct; direct underline
    // in body becomes the named style.
    let mut p = Para::new(Kind::Tag, vec![Run::new("x", m(|m| m.evidence = Some(Evidence::Underline)))]);
    assert!(p.runs[0].marks.underline_direct && p.runs[0].marks.evidence.is_none());
    p.kind = Kind::Normal;
    p.normalize();
    assert_eq!(p.runs[0].marks.evidence, Some(Evidence::Underline));
}

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

#[test]
fn import_classifies_by_style_name_outline_and_tracks_changes() {
    let doc = format!(
        r#"<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="MyPocket"/></w:pPr><w:r><w:t>P</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Custom"/></w:pPr><w:r><w:t>Tag via outline</w:t></w:r></w:p>
<w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>Hat via pPr outline</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="AnalyticReal"/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">kept </w:t></w:r><w:ins><w:r><w:t>inserted</w:t></w:r></w:ins><w:del><w:r><w:delText>gone</w:delText></w:r></w:del>
<w:hyperlink r:id="rId5"><w:r><w:t>link</w:t></w:r></w:hyperlink><w:hyperlink r:id="rId6"><w:r><w:t>bad</w:t></w:r></w:hyperlink></w:p>
<w:p><w:r><w:rPr><w:highlight w:val="cyan"/><w:shd w:val="clear" w:fill="00FFFF"/></w:rPr><w:t>hl</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let styles = format!(
        r#"<w:styles {W}>
<w:style w:type="paragraph" w:styleId="MyPocket"><w:name w:val="Pocket"/></w:style>
<w:style w:type="paragraph" w:styleId="Base"><w:name w:val="Base"/><w:pPr><w:outlineLvl w:val="3"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Custom"><w:name w:val="Custom"/><w:basedOn w:val="Base"/></w:style>
</w:styles>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId5" Target="https://x.org" TargetMode="External"/>
<Relationship Id="rId6" Target="javascript:alert(1)" TargetMode="External"/></Relationships>"#;
    let mut report = ImportReport::default();
    let d = import_xml(&doc, Some(&styles), Some(rels), &mut report).unwrap();
    let kinds: Vec<Kind> = d.paras.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, vec![Kind::Pocket, Kind::Tag, Kind::Hat, Kind::Analytic, Kind::Normal, Kind::Normal]);
    assert_eq!(d.paras[4].text(), "kept insertedlinkbad");
    let link = d.paras[4].runs.iter().find(|r| r.text == "link").unwrap();
    assert_eq!(link.marks.link.as_deref(), Some("https://x.org"));
    let bad = d.paras[4].runs.iter().find(|r| r.text == "bad").unwrap();
    assert_eq!(bad.marks.link, None);
    let hl = &d.paras[5].runs[0].marks;
    assert_eq!(hl.highlight.as_deref(), Some("cyan"));
    assert_eq!(hl.shading, None);
}

#[test]
fn raw_table_round_trips_verbatim() {
    let doc = format!(
        r#"<w:document {W}><w:body><w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let mut report = ImportReport::default();
    let d = import_xml(&doc, None, None, &mut report).unwrap();
    assert_eq!(d.paras[1].kind, Kind::Raw);
    assert_eq!(d.paras[1].table, vec![vec!["A1".to_string(), "B1".to_string()]]);
    let bytes = export_docx(&d, &ExportOptions::default());
    let xml = read_docx_part(&bytes, "word/document.xml").unwrap();
    assert!(xml.contains("<w:tbl><w:tr><w:tc>"));
    let (back, _) = import_docx(&bytes).unwrap();
    assert_eq!(back.paras[1].table, d.paras[1].table);
    // And through .cmir and back to docx.
    let cmir = serialize_native(&back, None, "test");
    let n = parse_native(&cmir).unwrap();
    assert_eq!(n.doc.paras[1].kind, Kind::Raw);
    assert_eq!(n.doc.paras[1].table, d.paras[1].table);
}

#[test]
fn cmir_round_trip() {
    let mut doc = sample();
    doc.doc_id = Some("doc-123".into());
    let threads = serde_json::json!([{ "id": "t1", "comments": [] }]);
    let bytes = serialize_native(&doc, Some(&threads), "0.1.0");
    assert_eq!(&bytes[..2], &[0x1F, 0x8B]);
    let f = parse_native(&bytes).unwrap();
    assert_eq!(f.doc.doc_id.as_deref(), Some("doc-123"));
    assert_eq!(f.threads, Some(threads));
    assert_eq!(f.doc.paras, doc.paras);
    // Cards are nested on disk.
    let j = cardmirror_core::native::doc_json(&doc);
    let types: Vec<&str> = j["content"].as_array().unwrap().iter().map(|n| n["type"].as_str().unwrap()).collect();
    assert_eq!(types, vec!["pocket", "hat", "block", "card", "analytic_unit", "card"]);
    assert_eq!(j["content"][3]["content"][1]["type"], "cite_paragraph");
    assert_eq!(j["content"][3]["content"][2]["type"], "card_body");
}

#[test]
fn opens_the_typescript_template_cmir() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../apps/desktop/resources/new-template.cmir")).unwrap();
    let f = parse_native(&bytes).unwrap();
    assert_eq!(f.doc.paras.len(), 1);
    assert_eq!(f.doc.paras[0].kind, Kind::Normal);
}

#[test]
fn plain_json_cmir_still_opens() {
    let s = r#"{"format":"cardmirror-doc","formatVersion":1,"doc":{"type":"doc","content":[{"type":"card","content":[{"type":"tag","attrs":{"id":"abc"},"content":[{"type":"text","text":"T"}]},{"type":"card_body","content":[{"type":"text","marks":[{"type":"highlight","attrs":{"color":"green"}}],"text":"b"}]}]}]}}"#;
    let f = parse_native(s.as_bytes()).unwrap();
    assert_eq!(f.doc.paras[0].id.as_deref(), Some("abc"));
    assert_eq!(f.doc.paras[1].runs[0].marks.highlight.as_deref(), Some("green"));
    assert!(parse_native(br#"{"format":"x"}"#).is_err());
}

// ---- editing ----

fn doc_of(lines: &[(Kind, &str)]) -> Doc {
    Doc::new(lines.iter().map(|(k, t)| Para::text_para(*k, t)).collect())
}

#[test]
fn typing_inherits_marks_and_merges_runs() {
    let mut d = doc_of(&[(Kind::Normal, "")]);
    let hl = m(|m| m.highlight = Some("yellow".into()));
    let p = d.insert_text(Pos::new(0, 0), "abc", &hl);
    let marks = d.paras[0].marks_at(p.offset);
    d.insert_text(p, "d", &marks);
    assert_eq!(d.paras[0].runs.len(), 1);
    assert_eq!(d.paras[0].text(), "abcd");
}

#[test]
fn enter_splits_and_heading_end_continues_as_body() {
    let mut d = doc_of(&[(Kind::Tag, "Tag text")]);
    let p = d.split_para(Pos::new(0, 8));
    assert_eq!(p, Pos::new(1, 0));
    assert_eq!(d.paras[1].kind, Kind::Normal);
    let mut d = doc_of(&[(Kind::Tag, "Tag text")]);
    d.split_para(Pos::new(0, 3));
    assert_eq!((d.paras[0].text(), d.paras[1].text()), ("Tag".into(), " text".into()));
    assert_eq!(d.paras[1].kind, Kind::Tag);
    assert_ne!(d.paras[0].id, d.paras[1].id);
}

#[test]
fn delete_across_paragraphs_joins() {
    let mut d = doc_of(&[(Kind::Hat, "Hello"), (Kind::Normal, "middle"), (Kind::Normal, "World")]);
    let p = d.delete(Pos::new(0, 2), Pos::new(2, 3));
    assert_eq!(p, Pos::new(0, 2));
    assert_eq!(d.paras.len(), 1);
    assert_eq!(d.paras[0].text(), "Held");
    assert_eq!(d.paras[0].kind, Kind::Hat);
}

#[test]
fn copy_paste_slice() {
    let mut d = doc_of(&[(Kind::Tag, "Tag one"), (Kind::Normal, "body one"), (Kind::Normal, "")]);
    let s = d.slice(Pos::new(0, 0), Pos::new(1, 8));
    assert_eq!(s.len(), 2);
    let end = d.insert_slice(Pos::new(2, 0), &s);
    assert_eq!(d.paras.len(), 4);
    assert_eq!(d.paras[2].kind, Kind::Tag);
    assert_ne!(d.paras[2].id, d.paras[0].id);
    assert_eq!(end, Pos::new(3, 8));
    // Single-paragraph paste merges inline.
    let mut d = doc_of(&[(Kind::Normal, "ab")]);
    let s = vec![Para::new(Kind::Tag, vec![Run::new("X", m(|m| m.bold = true))])];
    let end = d.insert_slice(Pos::new(0, 1), &s);
    assert_eq!(d.paras[0].text(), "aXb");
    assert_eq!(end, Pos::new(0, 2));
    // Multi-paragraph paste in the middle of text.
    let mut d = doc_of(&[(Kind::Normal, "ab")]);
    let s = vec![Para::text_para(Kind::Normal, "1"), Para::text_para(Kind::Normal, "2")];
    let end = d.insert_slice(Pos::new(0, 1), &s);
    assert_eq!(d.plain_text(), "a1\n2b");
    assert_eq!(end, Pos::new(1, 1));
}

#[test]
fn apply_and_query_marks() {
    let mut d = doc_of(&[(Kind::Normal, "one two"), (Kind::Normal, "three")]);
    d.apply_marks(Pos::new(0, 4), Pos::new(1, 2), |m| m.evidence = Some(Evidence::Underline));
    assert!(d.all_marks(Pos::new(0, 4), Pos::new(1, 2), |m| m.evidence == Some(Evidence::Underline)));
    assert!(!d.all_marks(Pos::new(0, 0), Pos::new(1, 2), |m| m.evidence == Some(Evidence::Underline)));
    assert_eq!(d.paras[1].runs.len(), 2);
}

#[test]
fn outline_and_sections() {
    let d = doc_of(&[
        (Kind::Pocket, "P"),
        (Kind::Hat, "H"),
        (Kind::Tag, "T1"),
        (Kind::Normal, "b"),
        (Kind::Tag, "T2"),
        (Kind::Hat, "H2"),
    ]);
    assert_eq!(d.outline().len(), 5);
    assert_eq!(d.section_range(1), 1..5);
    assert_eq!(d.section_range(2), 2..4);
    assert_eq!(d.section_range(0), 0..6);
}

#[test]
fn find_is_case_insensitive() {
    let d = doc_of(&[(Kind::Normal, "Nuclear war, NUCLEAR winter")]);
    assert_eq!(d.find_all("nuclear").len(), 2);
}

#[test]
fn word_counts() {
    let mut d = doc_of(&[(Kind::Normal, "one two three four")]);
    d.apply_marks(Pos::new(0, 4), Pos::new(0, 13), |m| m.highlight = Some("yellow".into()));
    assert_eq!(d.word_count(), 4);
    assert_eq!(d.highlighted_word_count(), 2);
}
