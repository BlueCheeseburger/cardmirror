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
    assert_eq!((report.images_dropped, report.comments_dropped), (0, 0));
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
fn import_classifies_like_the_ts_importer_and_accepts_track_changes() {
    let doc = format!(
        r#"<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="MyPocket"/></w:pPr><w:r><w:t>Name alone is not enough</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Custom"/></w:pPr><w:r><w:t>Tag via inherited outline + bold</w:t></w:r></w:p>
<w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="44"/></w:rPr><w:t>Hat via outline + 22pt bold</w:t></w:r></w:p>
<w:p><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:r><w:t>Outline without the look stays Normal</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="AnalyticReal"/></w:pPr><w:r><w:t>A</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">kept </w:t></w:r><w:ins><w:r><w:t>inserted</w:t></w:r></w:ins><w:del><w:r><w:delText>gone</w:delText></w:r></w:del>
<w:hyperlink r:id="rId5"><w:r><w:t>link</w:t></w:r></w:hyperlink><w:hyperlink r:id="rId6"><w:r><w:t>bad</w:t></w:r></w:hyperlink></w:p>
<w:p><w:r><w:rPr><w:highlight w:val="cyan"/><w:shd w:val="clear" w:fill="00FFFF"/></w:rPr><w:t>hl</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let styles = format!(
        r#"<w:styles {W}>
<w:style w:type="paragraph" w:styleId="MyPocket"><w:name w:val="Pocket"/></w:style>
<w:style w:type="paragraph" w:styleId="Base"><w:name w:val="Base"/><w:pPr><w:outlineLvl w:val="3"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Custom"><w:name w:val="Custom"/><w:basedOn w:val="Base"/></w:style>
</w:styles>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId5" Target="https://x.org" TargetMode="External"/>
<Relationship Id="rId6" Target="javascript:alert(1)" TargetMode="External"/></Relationships>"#;
    let mut report = ImportReport::default();
    let d = import_xml(&doc, Some(&styles), Some(rels), &mut report).unwrap();
    let kinds: Vec<Kind> = d.paras.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, vec![Kind::Normal, Kind::Tag, Kind::Hat, Kind::Normal, Kind::Analytic, Kind::Normal, Kind::Normal]);
    assert_eq!(d.paras[5].text(), "kept insertedlinkbad");
    let link = d.paras[5].runs.iter().find(|r| r.text == "link").unwrap();
    assert_eq!(link.marks.link.as_deref(), Some("https://x.org"));
    let bad = d.paras[5].runs.iter().find(|r| r.text == "bad").unwrap();
    assert_eq!(bad.marks.link, None);
    let hl = &d.paras[6].runs[0].marks;
    assert_eq!(hl.highlight.as_deref(), Some("cyan"));
    assert_eq!(hl.shading, None);
}

#[test]
fn legacy_template_headings_get_inferred_levels() {
    // Classic pre-Verbatim template: Block Headings at two outline depths,
    // Tags, Cites, Cards, and Debate Underline / Author-Date char styles.
    let doc = format!(
        r#"<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Top</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="BlockHeadings"/></w:pPr><w:r><w:t>Section</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Tags"/></w:pPr><w:r><w:t>Tag</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Cites"/></w:pPr><w:r><w:rPr><w:rStyle w:val="Author-Date"/></w:rPr><w:t>Smith 99</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Cards"/></w:pPr><w:r><w:rPr><w:rStyle w:val="DebateUnderline"/></w:rPr><w:t>read this</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let styles = format!(
        r#"<w:styles {W}>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="BlockHeadings"><w:name w:val="Block Headings"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Tags"><w:name w:val="Tags"/></w:style>
<w:style w:type="paragraph" w:styleId="Cites"><w:name w:val="Cites"/></w:style>
<w:style w:type="paragraph" w:styleId="Cards"><w:name w:val="Cards"/></w:style>
<w:style w:type="character" w:styleId="Author-Date"><w:name w:val="Author-Date"/></w:style>
<w:style w:type="character" w:styleId="DebateUnderline"><w:name w:val="Debate Underline"/></w:style>
</w:styles>"#
    );
    let mut report = ImportReport::default();
    let d = import_xml(&doc, Some(&styles), None, &mut report).unwrap();
    let kinds: Vec<Kind> = d.paras.iter().map(|p| p.kind).collect();
    // Deepest legacy heading (outline 2) → Block, the next (outline 0) → Hat.
    assert_eq!(kinds, vec![Kind::Hat, Kind::Block, Kind::Tag, Kind::Normal, Kind::Normal]);
    assert_eq!(d.paras[3].runs[0].marks.evidence, Some(Evidence::Cite));
    assert_eq!(d.paras[4].runs[0].marks.evidence, Some(Evidence::Underline));
}

#[test]
fn legacy_cite_paragraph_with_tag_formatting_is_still_promoted() {
    // A legacy "Cites" paragraph with a direct outline level 3 and bold text
    // is a plain paragraph to the legacy rules, so outline promotion still
    // makes it a tag (as `resolveNodeType` → `outlineHeadingNode` in the TS).
    let doc = format!(
        r#"<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="Cites"/><w:outlineLvl w:val="3"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>Tag-looking</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Cites"/></w:pPr><w:r><w:t>plain cite line</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let styles = format!(
        r#"<w:styles {W}><w:style w:type="paragraph" w:styleId="Cites"><w:name w:val="Cites"/></w:style></w:styles>"#
    );
    let mut report = ImportReport::default();
    let d = import_xml(&doc, Some(&styles), None, &mut report).unwrap();
    let kinds: Vec<Kind> = d.paras.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, vec![Kind::Tag, Kind::Normal]);
}

#[test]
fn docx_carries_the_doc_id_in_custom_properties() {
    let mut d = sample();
    d.doc_id = Some("abc-123".into());
    d.paras[0].starred = true;
    d.paras[0].id = Some("h1".into());
    let bytes = export_docx(&d, &ExportOptions::default());
    let custom = read_docx_part(&bytes, "docProps/custom.xml").unwrap();
    assert!(custom.contains(r#"name="cmirDocId"><vt:lpwstr>abc-123</vt:lpwstr>"#), "{custom}");
    let (back, _) = import_docx(&bytes).unwrap();
    assert_eq!(back.doc_id.as_deref(), Some("abc-123"));
    assert!(back.paras[0].starred);
    // No id, no stars: no custom part at all.
    let plain = export_docx(&Doc::new(vec![Para::text_para(Kind::Normal, "x")]), &ExportOptions::default());
    assert!(read_docx_part(&plain, "docProps/custom.xml").is_none());
}

fn cmir_json(doc: &str) -> Vec<u8> {
    format!(r#"{{"format":"cardmirror-doc","formatVersion":1,"doc":{doc}}}"#).into_bytes()
}

#[test]
fn cmir_reader_refuses_empty_and_incomplete_files_with_the_ts_messages() {
    let msg = |b: &[u8]| parse_native(b).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(msg(b"").starts_with("This file is empty or hasn’t finished downloading."));
    assert_eq!(msg(br#"{"format":"cardmirror-doc","formatVersion":1}"#), "CardMirror file is missing its doc field.");
    assert_eq!(msg(br#"{"format":"cardmirror-doc","doc":{"type":"doc","content":[]}}"#), "CardMirror file is missing formatVersion.");
    assert_eq!(msg(br#"{"format":"other","formatVersion":1,"doc":{"type":"doc"}}"#), "Not a CardMirror file: missing or unrecognized format identifier (other).");
    assert!(msg(b"{not json").starts_with("Not a CardMirror file: failed to parse JSON ("));
    assert!(msg(br#"{"format":"cardmirror-doc","formatVersion":9,"doc":{"type":"doc"}}"#).contains("newer than this build supports (max 1)"));
}

#[test]
fn cmir_reader_lists_what_it_leaves_out_and_reads_reading_markers() {
    let bytes = cmir_json(
        r#"{"type":"doc","content":[
          {"type":"paragraph","content":[{"type":"text","text":"keep"},{"type":"reading_marker","attrs":{"time":"7:32"}}]},
          {"type":"mystery_box","content":[{"type":"paragraph","content":[{"type":"text","text":"lost   words here"}]}]},
          {"type":"paragraph","content":[{"type":"text","text":"x"},{"type":"sparkle"}]}
        ]}"#,
    );
    let f = parse_native(&bytes).unwrap();
    let texts: Vec<String> = f.doc.paras.iter().map(|p| p.text()).collect();
    assert_eq!(texts, vec!["keepMarked 7:32", "x"]);
    assert!(cardmirror_core::edit::is_marker_run(&f.doc.paras[0].runs[1]));
    let dropped: Vec<(String, String)> = f.report.dropped.iter().map(|d| (d.ty.clone(), d.text_preview.clone())).collect();
    assert_eq!(dropped, vec![("mystery_box".to_string(), "lost words here".to_string()), ("sparkle".to_string(), String::new())]);
}

#[test]
fn cmir_reader_reports_formatting_it_does_not_know_and_only_that() {
    let bytes = cmir_json(
        r#"{"type":"doc","content":[
          {"type":"paragraph","content":[
            {"type":"text","text":"first  words","marks":[{"type":"bold"},{"type":"small_caps","attrs":{"x":1}}]},
            {"type":"text","text":"again","marks":[{"type":"small_caps"}]}]},
          {"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","content":[
            {"type":"paragraph","content":[{"type":"text","text":"in a cell","marks":[{"type":"glow"}]}]}]}]}]}
        ]}"#,
    );
    let f = parse_native(&bytes).unwrap();
    let unknown: Vec<(&str, &str)> = f.report.unknown_marks.iter().map(|d| (d.ty.as_str(), d.text_preview.as_str())).collect();
    assert_eq!(unknown, [("small_caps", "first words"), ("glow", "in a cell")]);
    assert!(f.report.dropped.is_empty() && !f.report.whole());
    assert!(f.doc.paras[0].runs[0].marks.bold, "what it does know is read");

    // Every mark the Electron app writes (`src/schema/marks.ts`) is known.
    let all = [
        "font_size", "cite_mark", "underline_mark", "underline_direct", "emphasis_mark", "undertag_mark", "analytic_mark", "pilcrow_marker", "bold", "bold_off",
        "italic", "strikethrough", "superscript", "subscript", "link", "shading", "highlight", "font_color", "font_family", "comment_range",
    ];
    let marks = all.map(|m| format!(r#"{{"type":"{m}"}}"#)).join(",");
    let bytes = cmir_json(&format!(r#"{{"type":"doc","content":[{{"type":"paragraph","content":[{{"type":"text","text":"x","marks":[{marks}]}}]}}]}}"#));
    assert!(parse_native(&bytes).unwrap().report.whole());
}

#[test]
fn cmir_reader_stamps_missing_and_duplicate_heading_ids_once() {
    let bytes = cmir_json(
        r#"{"type":"doc","content":[
          {"type":"block","attrs":{"id":"same"},"content":[{"type":"text","text":"A"}]},
          {"type":"block","attrs":{"id":"same"},"content":[{"type":"text","text":"B"}]},
          {"type":"hat","attrs":{"id":""},"content":[{"type":"text","text":"C"}]},
          {"type":"hat","content":[{"type":"text","text":"D"}]}
        ]}"#,
    );
    let f = parse_native(&bytes).unwrap();
    let ids: Vec<Option<String>> = f.doc.paras.iter().map(|p| p.id.clone()).collect();
    assert_eq!(ids[0].as_deref(), Some("same"));
    assert!(ids[1].is_some() && ids[1] != ids[0]);
    assert!(ids[2].as_deref().is_some_and(|i| !i.is_empty()));
    assert!(ids[3].is_some());
    // The duplicate and the empty id (an id-less heading gets one on reading anyway).
    assert_eq!(f.report.ids_repaired, 2, "{ids:?}");
    // Saving and reading again keeps them (no new id per save).
    let again = parse_native(&serialize_native(&f.doc, "t")).unwrap();
    assert_eq!(again.doc.paras.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), ids);
    assert_eq!(again.report.ids_repaired, 0);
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
    let cmir = serialize_native(&back, "test");
    let n = parse_native(&cmir).unwrap();
    assert_eq!(n.doc.paras[1].kind, Kind::Raw);
    assert_eq!(n.doc.paras[1].table, d.paras[1].table);
}

#[test]
fn table_with_a_link_and_a_picture_keeps_its_grid() {
    let png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
    let doc = format!(
        r#"<w:document {W}><w:body><w:tbl><w:tr><w:tc><w:p><w:hyperlink r:id="rId7"><w:r><w:t>site</w:t></w:r></w:hyperlink></w:p></w:tc><w:tc><w:p><w:r><w:drawing><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:embed="rId8"/></w:drawing></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/a?b=1&amp;c=2" TargetMode="External"/><Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/></Relationships>"#;
    let mut media = std::collections::HashMap::new();
    media.insert("word/media/image1.png".to_string(), png.clone());
    let mut report = ImportReport::default();
    let d = cardmirror_core::docx_import::import_parts(&doc, None, Some(rels), &media, &mut report).unwrap();
    assert_eq!(d.paras[0].kind, Kind::Raw);
    // .cmir keeps the grid in its own table form.
    let n = parse_native(&serialize_native(&d, "test")).unwrap().doc;
    assert_eq!(n.paras[0].table, d.paras[0].table);
    let bytes = export_docx(&d, &ExportOptions::default());
    let xml = read_docx_part(&bytes, "word/document.xml").unwrap();
    assert!(xml.contains("<w:tbl>") && !xml.contains("cmlink-") && !xml.contains("cmimg-"));
    let rels = read_docx_part(&bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(rels.contains("https://example.com/a?b=1&amp;c=2"), "{rels}");
    assert!(rels.contains("media/image1.png"));
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name("word/media/image1.png").unwrap(), &mut got).unwrap();
    assert_eq!(got, png);
    let (back, rep) = import_docx(&bytes).unwrap();
    assert_eq!(back.paras[0].kind, Kind::Raw);
}

/// The runs of a table's cell, as (text, bold, highlight).
fn cell_runs(d: &Doc, i: usize, r: usize, c: usize) -> Vec<(String, bool, Option<String>)> {
    d.paras[i].table_grid().unwrap().cell(r, c).paras.iter().flat_map(|p| p.runs.clone()).map(|r| (r.text, r.marks.bold, r.marks.highlight)).collect()
}

#[test]
fn an_edited_table_keeps_its_formatting_links_and_pictures_in_both_formats() {
    let png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
    let doc = format!(
        r#"<w:document {W}><w:body><w:tbl><w:tblPr><w:tblStyle w:val="Fancy"/></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="1500"/><w:shd w:fill="00FF00"/></w:tcPr><w:p><w:hyperlink r:id="rId7"><w:r><w:t>site</w:t></w:r></w:hyperlink><w:r><w:drawing><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:embed="rId8"/></w:drawing></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>plain </w:t></w:r><w:r><w:rPr><w:b/><w:highlight w:val="yellow"/></w:rPr><w:t>loud</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/><Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/></Relationships>"#;
    let media = std::collections::HashMap::from([("word/media/image1.png".to_string(), png)]);
    let mut d = cardmirror_core::docx_import::import_parts(&doc, None, Some(rels), &media, &mut ImportReport::default()).unwrap();
    let mut g = d.paras[0].table_grid().unwrap();
    g.text[0][1] = "plain louder\ntwo".into();
    d.paras[0].set_table_grid(g);
    let want = [("plain ".to_string(), false, None), ("louder".into(), true, Some("yellow".into())), ("two".into(), false, None)];
    assert_eq!(cell_runs(&d, 0, 0, 1), want);
    let native = parse_native(&serialize_native(&d, "test")).unwrap().doc;
    for (d, form) in [(&d, "docx"), (&native, "cmir then docx")] {
        let bytes = export_docx(d, &ExportOptions::default());
        let xml = read_docx_part(&bytes, "word/document.xml").unwrap();
        for part in ["Fancy", "00FF00", r#"<w:gridCol w:w="1500"/>"#] {
            assert!(xml.contains(part), "{form}: {part}: {xml}");
        }
        assert!(!xml.contains("cmlink-") && !xml.contains("cmimg-"), "{form}");
        assert!(read_docx_part(&bytes, "word/_rels/document.xml.rels").unwrap().contains("https://example.com/"), "{form}");
        let back = import_docx(&bytes).unwrap().0;
        assert_eq!(cell_runs(&back, 0, 0, 1), want, "{form}");
        let first = back.paras[0].table_grid().unwrap().cell(0, 0);
        assert!(first.paras[0].runs.iter().any(|r| r.marks.link.as_deref() == Some("https://example.com/")), "{form}");
        assert!(first.paras[0].runs.iter().any(|r| r.image.is_some()), "{form}");
    }
}

#[test]
fn cmir_round_trip() {
    let mut doc = sample();
    doc.doc_id = Some("doc-123".into());
    let bytes = serialize_native(&doc, "0.1.0");
    assert_eq!(&bytes[..2], &[0x1F, 0x8B]);
    let f = parse_native(&bytes).unwrap();
    assert_eq!(f.doc.doc_id.as_deref(), Some("doc-123"));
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
fn word_counts() {
    let mut d = doc_of(&[(Kind::Normal, "one two three four")]);
    d.apply_marks(Pos::new(0, 4), Pos::new(0, 13), |m| m.highlight = Some("yellow".into()));
    assert_eq!(d.word_count(), 4);
    assert_eq!(d.highlighted_word_count(), 2);
}

// ---- images ----

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F,
    0, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn image_doc() -> Doc {
    let img = Image {
        data: PNG_1X1.to_vec(),
        content_type: "image/png".into(),
        width_emu: 914400,
        height_emu: 457200,
        alt: "A \"quoted\" chart & more".into(),
    };
    Doc::new(vec![Para::new(Kind::Normal, vec![Run::plain("Before "), Run::image(img, Marks::default()), Run::plain(" after")])])
}

#[test]
fn image_docx_round_trip() {
    let doc = image_doc();
    assert_eq!(doc.paras[0].len(), "Before ".len() + 1 + " after".len());
    let bytes = export_docx(&doc, &ExportOptions::default());
    let xml = read_docx_part(&bytes, "word/document.xml").unwrap();
    roxmltree::Document::parse(&xml).unwrap();
    assert!(read_docx_part(&bytes, "word/_rels/document.xml.rels").unwrap().contains("media/image1.png"));
    let (back, report) = import_docx(&bytes).unwrap();
    assert_eq!(report.images_dropped, 0);
    let img = back.paras[0].runs.iter().find_map(|r| r.image.clone()).expect("image survives");
    assert_eq!(img.data, PNG_1X1);
    assert_eq!((img.width_emu, img.height_emu), (914400, 457200));
    assert_eq!(img.alt, "A \"quoted\" chart & more");
    assert_eq!(back.paras[0].text(), doc.paras[0].text());
}

#[test]
fn image_cmir_round_trip_and_editing() {
    let doc = image_doc();
    let f = parse_native(&serialize_native(&doc, "t")).unwrap();
    assert_eq!(f.doc.paras, doc.paras);
    // Copying a range with the image and deleting around it.
    let mut d = doc.clone();
    let s = d.slice(Pos::new(0, 5), Pos::new(0, 9));
    assert!(s[0].runs.iter().any(|r| r.image.is_some()));
    d.delete(Pos::new(0, 7), Pos::new(0, 8));
    assert!(d.paras[0].runs.iter().all(|r| r.image.is_none()));
    assert_eq!(d.paras[0].text(), "Before  after");
}

#[test]
fn vml_picture_imports() {
    let doc = format!(
        r#"<w:document {W} xmlns:v="urn:schemas-microsoft-com:vml"><w:body><w:p><w:r><w:pict><v:shape style="width:72pt;height:36pt"><v:imagedata r:id="rId9"/></v:shape></w:pict></w:r></w:p></w:body></w:document>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Target="media/old.gif"/></Relationships>"#;
    let mut media = std::collections::HashMap::new();
    media.insert("word/media/old.gif".to_string(), vec![1u8, 2, 3]);
    let mut report = ImportReport::default();
    let d = cardmirror_core::docx_import::import_parts(&doc, None, Some(rels), &media, &mut report).unwrap();
    let img = d.paras[0].runs[0].image.clone().unwrap();
    assert_eq!(img.content_type, "image/gif");
    assert_eq!((img.width_emu, img.height_emu), (914400, 457200));
}

// ---- comments ----

fn commented_doc() -> Doc {
    let mut d = Doc::new(vec![
        Para::text_para(Kind::Normal, "alpha beta gamma"),
        Para::text_para(Kind::Normal, "delta"),
    ]);
    d.apply_marks(Pos::new(0, 6), Pos::new(1, 2), |m| m.comments = vec!["7".into()]);
    let c = |id: &str, parent: Option<&str>, text: &str| Comment {
        id: id.into(),
        author: "Ann \"A\" Lee".into(),
        initials: "AL".into(),
        date: "2026-11-30T12:00:00Z".into(),
        text: text.into(),
        kind: "human".into(),
        parent_id: parent.map(Into::into),
        resolved: false,
    };
    let mut root = c("7", None, "Is this right?\nSecond line & <more>");
    root.resolved = true;
    d.threads = vec![
        Thread { id: "7".into(), comments: vec![root, c("8", Some("7"), "Yes")] },
        // Orphan: no text carries it, so it is not saved.
        Thread { id: "99".into(), comments: vec![c("99", None, "gone")] },
    ];
    d
}

#[test]
fn comments_docx_round_trip() {
    let doc = commented_doc();
    let bytes = export_docx(&doc, &ExportOptions::default());
    for part in ["word/comments.xml", "word/commentsExtended.xml", "word/document.xml"] {
        roxmltree::Document::parse(&read_docx_part(&bytes, part).unwrap()).unwrap();
    }
    let (back, _) = import_docx(&bytes).unwrap();
    assert_eq!(back.threads.len(), 1);
    let t = &back.threads[0];
    assert_eq!(t.id, "7");
    assert!(t.resolved());
    assert_eq!(t.comments.len(), 2);
    assert_eq!(t.comments[0].text, "Is this right?\nSecond line & <more>");
    assert_eq!(t.comments[0].author, "Ann \"A\" Lee");
    assert_eq!(t.comments[1].parent_id.as_deref(), Some("7"));
    assert_eq!(back.thread_range("7"), Some((Pos::new(0, 6), Pos::new(1, 2))));
}

#[test]
fn comments_cmir_round_trip() {
    let doc = commented_doc();
    let f = parse_native(&serialize_native(&doc, "t")).unwrap();
    assert_eq!(f.doc.threads.len(), 1);
    assert_eq!(f.doc.threads[0], doc.threads[0]);
    assert_eq!(f.doc.paras, doc.paras);
}

#[test]
fn typing_inside_a_comment_does_not_extend_it() {
    let mut d = commented_doc();
    let m = d.paras[0].marks_at(10);
    assert!(m.comments.is_empty());
    d.insert_text(Pos::new(0, 10), "X", &m);
    assert_eq!(d.thread_order(), vec!["7".to_string()]);
}

// ---- footnotes ----

#[test]
fn footnotes_round_trip_docx_and_cmir() {
    let note = Note {
        endnote: false,
        content: vec![vec![
            NoteRun { text: "Smith, ".into(), ..Default::default() },
            NoteRun { text: "Title".into(), italic: true, ..Default::default() },
            NoteRun { text: " link".into(), link: Some("https://x.org".into()), ..Default::default() },
        ]],
    };
    let end = Note::from_plain(true, "An endnote\nsecond line");
    let doc = Doc::new(vec![Para::new(
        Kind::Normal,
        vec![Run::plain("Claim"), Run::note(note.clone(), Marks::default()), Run::plain(" more"), Run::note(end.clone(), Marks::default())],
    )]);
    let bytes = export_docx(&doc, &ExportOptions::default());
    for part in ["word/footnotes.xml", "word/endnotes.xml", "word/_rels/footnotes.xml.rels"] {
        roxmltree::Document::parse(&read_docx_part(&bytes, part).unwrap_or_else(|| panic!("{part}"))).unwrap();
    }
    let (back, _) = import_docx(&bytes).unwrap();
    let notes: Vec<Note> = back.paras[0].runs.iter().filter_map(|r| r.note.as_deref().cloned()).collect();
    assert_eq!(notes, vec![note, end]);
    let f = parse_native(&serialize_native(&back, "t")).unwrap();
    assert_eq!(f.doc.paras, back.paras);
}

// ---- card numbering ----

fn numbered_doc() -> Doc {
    let mut paras = vec![Para::text_para(Kind::Hat, "Hat")];
    let card = |role: NumRole, restart: bool, t: &str| {
        let mut p = Para::text_para(Kind::Tag, t);
        p.num_role = role;
        p.num_restart = restart;
        p
    };
    paras.push(card(NumRole::Number, false, "one"));
    paras.push(Para::text_para(Kind::Normal, "body"));
    paras.push(card(NumRole::Sub, false, "one-a"));
    paras.push(card(NumRole::Sub, false, "one-b"));
    paras.push(card(NumRole::None, false, "skipped"));
    paras.push(card(NumRole::Number, false, "two"));
    let mut cont = Para::text_para(Kind::Block, "continue block");
    cont.num_restart = false;
    paras.push(cont);
    paras.push(card(NumRole::Number, false, "three"));
    paras.push(card(NumRole::Number, true, "restart one"));
    paras.push(Para::text_para(Kind::Block, "restart block"));
    paras.push(card(NumRole::Number, false, "one again"));
    Doc::new(paras)
}

fn labels(d: &Doc) -> Vec<String> {
    d.numbering().iter().map(|l| l.as_ref().map(|l| l.text()).unwrap_or_default()).collect()
}

#[test]
fn numbering_is_derived_from_the_skeleton() {
    let d = numbered_doc();
    assert_eq!(labels(&d), vec!["", "1", "", "a", "b", "", "2", "", "3", "1", "", "1"]);
    assert_eq!(to_letters(27), "aa");
}

#[test]
fn numbering_round_trips_docx_and_cmir() {
    let d = numbered_doc();
    let bytes = export_docx(&d, &ExportOptions::default());
    roxmltree::Document::parse(&read_docx_part(&bytes, "word/numbering.xml").unwrap()).unwrap();
    let (back, _) = import_docx(&bytes).unwrap();
    assert_eq!(labels(&back), labels(&d));
    let roles = |d: &Doc| d.paras.iter().map(|p| (p.num_role, p.num_restart)).collect::<Vec<_>>();
    assert_eq!(roles(&back), roles(&d));
    let f = parse_native(&serialize_native(&d, "t")).unwrap();
    assert_eq!(roles(&f.doc), roles(&d));
}

#[test]
fn quick_card_slice_json_round_trip() {
    let d = sample();
    let v = cardmirror_core::native::slice_json(&d.paras[3..6]);
    assert_eq!(v["content"][0]["type"], "card");
    let back = cardmirror_core::native::paras_from_slice_json(&v);
    assert_eq!(back, d.paras[3..6].to_vec());
    // A partial-paragraph slice (bare inline nodes).
    let inline = serde_json::json!({"content":[{"type":"text","text":"just words"}],"openStart":1,"openEnd":1});
    assert_eq!(cardmirror_core::native::paras_from_slice_json(&inline)[0].text(), "just words");
}

#[test]
fn insert_blocks_never_merges() {
    let card = vec![Para::text_para(Kind::Tag, "T"), Para::text_para(Kind::Normal, "b")];
    let mut d = doc_of(&[(Kind::Analytic, "end here")]);
    let end = d.insert_blocks(Pos::new(0, 8), &card);
    assert_eq!(d.paras.iter().map(|p| p.kind).collect::<Vec<_>>(), vec![Kind::Analytic, Kind::Tag, Kind::Normal]);
    assert_eq!(end, Pos::new(2, 1));
    let mut d = doc_of(&[(Kind::Normal, "abcd")]);
    d.insert_blocks(Pos::new(0, 2), &card);
    assert_eq!(d.plain_text(), "ab\nT\nb\ncd");
    let mut d = doc_of(&[(Kind::Normal, "")]);
    d.insert_blocks(Pos::new(0, 0), &card);
    assert_eq!(d.plain_text(), "T\nb");
}

#[test]
fn reading_marker_toggles_and_stays_one_per_card() {
    let mut d = doc_of(&[(Kind::Tag, "T"), (Kind::Normal, "one two three"), (Kind::Normal, "four")]);
    let p = d.toggle_reading_marker(Pos::new(1, 4), "Marked 3:07");
    assert_eq!(d.paras[1].text(), "one Marked 3:07two three");
    assert_eq!(p, Pos::new(1, 15));
    // A second marker elsewhere in the card replaces the first.
    d.toggle_reading_marker(Pos::new(2, 4), "Marked 3:09");
    assert_eq!(d.paras[1].text(), "one two three");
    assert_eq!(d.paras[2].text(), "fourMarked 3:09");
    // Toggling on the marker removes it.
    d.toggle_reading_marker(Pos::new(2, 6), "Marked 3:10");
    assert_eq!(d.paras[2].text(), "four");
    assert!(cardmirror_core::edit::is_marker_text("Marked at 12:05"));
    assert!(!cardmirror_core::edit::is_marker_text("Marked later"));
}

// ---- linked copies ----

fn source_doc() -> Doc {
    let mut d = doc_of(&[(Kind::Block, "Impacts"), (Kind::Tag, "Warming bad"), (Kind::Normal, "body one"), (Kind::Tag, "Second"), (Kind::Normal, "body two"), (Kind::Block, "Other")]);
    d.paras[0].id = Some("blk".into());
    d.paras[1].id = Some("tag1".into());
    d
}

#[test]
fn linked_copy_lifecycle() {
    let src = source_doc();
    let mut d = doc_of(&[(Kind::Hat, "Host"), (Kind::Normal, "")]);
    d.insert_zone(Pos::new(1, 0), &src, "blk", "src.cmir", "doc", "/x/src.cmir", "src.cmir", false, 5.0).unwrap();
    let id = d.zones[0].id;
    assert_eq!(d.zone_paras(id).iter().map(|p| p.text()).collect::<Vec<_>>(), vec!["Warming bad", "body one", "Second", "body two"]);
    assert_eq!(d.zones[0].source_label, "src \u{203A} Impacts");
    assert!(!d.zone_edited(id));
    assert!(!d.zone_diverged(id, &src.extract_section("blk").unwrap().0));
    // Survives .cmir.
    let back = parse_native(&serialize_native(&d, "t")).unwrap().doc;
    assert_eq!(back.zones.len(), 1);
    assert!(!back.zone_edited(back.zones[0].id));
    // Local edit → edited; source edit → diverged.
    d.insert_text(Pos::new(2, 0), "X", &Marks::default());
    assert!(d.zone_edited(id));
    let mut src2 = src.clone();
    src2.insert_text(Pos::new(2, 0), "changed ", &Marks::default());
    assert!(d.zone_diverged(id, &src2.extract_section("blk").unwrap().0));
    // Refresh pulls the new source and clears both.
    d.refresh_zone(id, &src2, None, 9.0).unwrap();
    assert!(!d.zone_edited(id));
    assert!(!d.zone_diverged(id, &src2.extract_section("blk").unwrap().0));
    assert_eq!(d.paras[2].text(), "changed body one");
    // A tag copies its whole card; detach makes it plain.
    let mut e = doc_of(&[(Kind::Normal, "")]);
    e.insert_zone(Pos::new(0, 0), &src, "tag1", " self", "doc", "", "", false, 1.0).unwrap();
    assert_eq!(e.plain_text(), "Warming bad\nbody one");
    let zid = e.zones[0].id;
    e.detach_zone(zid);
    assert!(e.zones.is_empty() && e.paras.iter().all(|p| p.zone.is_none()));
    // Docx flattens.
    let (flat, _) = import_docx(&export_docx(&d, &ExportOptions::default())).unwrap();
    assert!(flat.zones.is_empty());
}

#[test]
fn hash_primitives_match_javascript() {
    // cyrb53("") and a UTF-16 string, as computed by the TS implementation.
    assert_eq!(cardmirror_core::native::cyrb53(""), 3338908027751811);
    assert_eq!(cardmirror_core::zones::relative_source_ref("/a/b/doc.cmir", "/a/c/src.cmir").as_deref(), Some("../c/src.cmir"));
    assert_eq!(cardmirror_core::zones::relative_source_ref("C:\\a\\doc.cmir", "D:\\src.cmir"), None);
}

#[test]
fn library_root_source_refs() {
    use cardmirror_core::zones::{choose_source_ref, resolve_source};
    let roots = vec!["/lib".to_string(), "/lib/team".to_string()];
    // Both under a root: root-relative, deepest root wins.
    assert_eq!(choose_source_ref("/lib/team/a/doc.cmir", "/lib/team/b/src.cmir", &roots), Some(("b/src.cmir".into(), "root")));
    assert_eq!(choose_source_ref("/lib/x/doc.cmir", "/lib/y/src.cmir", &roots), Some(("y/src.cmir".into(), "root")));
    // Outside every root: document-relative.
    assert_eq!(choose_source_ref("/a/doc.cmir", "/a/s/src.cmir", &roots), Some(("s/src.cmir".into(), "doc")));

    // Resolving: a root ref finds the file under the root wherever the document is,
    // and a `..` escape is refused.
    let t = std::env::temp_dir().join(format!("cm-roots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(t.join("lib/b")).unwrap();
    std::fs::create_dir_all(t.join("lib/a")).unwrap();
    std::fs::write(t.join("lib/b/src.cmir"), b"x").unwrap();
    std::fs::write(t.join("secret.cmir"), b"x").unwrap();
    let src = source_doc();
    let mut d = doc_of(&[(Kind::Hat, "Host"), (Kind::Normal, "")]);
    d.insert_zone(Pos::new(1, 0), &src, "blk", "b/src.cmir", "root", "", "src.cmir", false, 1.0).unwrap();
    let z = d.zones[0].clone();
    let lib = t.join("lib").to_string_lossy().into_owned();
    let doc_path = t.join("lib/a/doc.cmir");
    let got = resolve_source(Some(&doc_path), &z, &[lib.clone()]).unwrap();
    assert!(got.ends_with("lib/b/src.cmir"));
    assert!(resolve_source(Some(&doc_path), &z, &[]).is_none());
    let mut evil = z.clone();
    evil.source_ref = "../secret.cmir".into();
    assert!(resolve_source(Some(&doc_path), &evil, &[lib.clone()]).is_none());
    // A Word source resolves too (it needs a heading bookmark to refresh).
    std::fs::write(t.join("lib/b/src.docx"), b"x").unwrap();
    let mut w = z.clone();
    w.source_ref = "b/src.docx".into();
    assert!(resolve_source(Some(&doc_path), &w, &[lib.clone()]).unwrap().ends_with("lib/b/src.docx"));
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn live_view_follows_its_source_section() {
    // A source section, then a place for its live view.
    let mut d = source_doc();
    d.paras.push(Para::text_para(Kind::Hat, "Elsewhere"));
    d.paras.push(Para::text_para(Kind::Normal, ""));
    let copy = d.clone();
    let at = Pos::new(d.paras.len() - 1, 0);
    d.insert_zone(at, &copy, "blk", " self", "doc", "", "", true, 1.0).unwrap();
    let id = d.zones[0].id;
    // Nothing to do while they match.
    assert!(d.sync_live_view(id).is_none());
    // Edit the source: the view picks it up.
    let body = d.paras.iter().position(|p| p.text() == "body one").unwrap();
    d.paras[body] = Para::text_para(Kind::Normal, "body ONE edited");
    let (old, new_len) = d.sync_live_view(id).unwrap();
    assert_eq!(old.len(), new_len);
    assert!(d.zone_paras(id).iter().any(|p| p.text() == "body ONE edited"));
    assert!(!d.zone_edited(id));
    // Edited through the view (as if typed there): put back from the source.
    let zi = d.zone_range(id).unwrap().start;
    d.paras[zi + 1] = Para::text_para(Kind::Normal, "typed in the view");
    d.paras[zi + 1].zone = Some(id);
    assert!(d.sync_live_view(id).is_some());
    assert!(!d.zone_paras(id).iter().any(|p| p.text() == "typed in the view"));
}

#[test]
fn column_widths_and_merged_cells_survive_both_formats_and_the_clipboard() {
    let mut g = cardmirror_core::tablegrid::Grid::plain((0..3).map(|r| (0..3).map(|c| format!("{r}{c}")).collect()).collect());
    g.widths = vec![120, 80, 301];
    g.merge_rect((0, 0, 2, 2));
    let doc = Doc::new(vec![Para::text_para(Kind::Normal, "before"), Para::table(None, None, g.clone())]);
    let table = |d: &[Para]| {
        let g = d.iter().find_map(|p| p.table_grid()).expect("a table");
        (g.widths.clone(), g.spans.clone(), g.text.clone())
    };
    let want = (g.widths.clone(), g.spans.clone(), g.text.clone());
    let word = docx_import::import_docx(&docx_export::export_docx(&doc, &Default::default())).unwrap().0;
    assert_eq!(table(&word.paras), want);
    let cmir = parse_native(&serialize_native(&doc, "test")).unwrap().doc;
    assert_eq!(table(&cmir.paras), want);
    let html = cardmirror_core::clipboard_html::paras_html(&doc.paras[1..], &[], &Default::default());
    assert_eq!(table(&cardmirror_core::html_paste::convert(&html)), want, "{html}");
}
