//! Read or stamp a file's document id straight on its bytes (`docid.ts`),
//! without re-rendering its content: a `.docx` keeps every part and only
//! gains the `cmirDocId` custom property; a `.cmir` gets its `docId` field
//! (staying compressed or plain as it was).

use std::io::{Cursor, Read, Write};

const FMTID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";

fn is_gzip(b: &[u8]) -> bool {
    b.len() > 2 && b[0] == 0x1f && b[1] == 0x8b
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn cmir_json(bytes: &[u8]) -> Option<serde_json::Value> {
    let text = if is_gzip(bytes) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(bytes).read_to_string(&mut s).ok()?;
        s
    } else {
        String::from_utf8(bytes.to_vec()).ok()?
    };
    serde_json::from_str(&text).ok()
}

fn zip_text(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// The file's document id, if it has one.
pub fn read_doc_id(bytes: &[u8], docx: bool) -> Option<String> {
    if docx {
        let xml = zip_text(bytes, "docProps/custom.xml")?;
        let i = xml.find("name=\"cmirDocId\"")?;
        let rest = &xml[i..];
        let a = rest.find("<vt:lpwstr>")? + "<vt:lpwstr>".len();
        let b = rest[a..].find("</vt:lpwstr>")?;
        let v = rest[a..a + b].to_string();
        return (!v.is_empty()).then_some(v);
    }
    cmir_json(bytes)?.get("docId")?.as_str().filter(|s| !s.is_empty()).map(Into::into)
}

/// `writeCustomProperty`: custom.xml with `name` set to `value`.
fn with_property(existing: Option<&str>, name: &str, value: &str) -> String {
    let prop = |pid: u32| format!("<property fmtid=\"{FMTID}\" pid=\"{pid}\" name=\"{}\"><vt:lpwstr>{}</vt:lpwstr></property>", esc(name), esc(value));
    match existing.filter(|x| x.contains("<Properties")) {
        Some(x) => {
            // Drop a prior property of this name; the new one gets a fresh pid.
            let mut s = x.to_string();
            if let Some(i) = s.find(&format!("name=\"{name}\"")) {
                if let (Some(a), Some(b)) = (s[..i].rfind("<property"), s[i..].find("</property>")) {
                    s.replace_range(a..i + b + "</property>".len(), "");
                }
            }
            let mut next = 1;
            let mut rest = s.as_str();
            while let Some(i) = rest.find("pid=\"") {
                rest = &rest[i + 5..];
                let n: u32 = rest.split('"').next().and_then(|d| d.parse().ok()).unwrap_or(0);
                next = next.max(n);
            }
            s.replacen("</Properties>", &format!("{}</Properties>", prop(next + 1)), 1)
        }
        None => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">{}</Properties>",
            prop(2)
        ),
    }
}

/// A copy of the file with `id` as its document id, everything else kept.
pub fn stamp_doc_id(bytes: &[u8], docx: bool, id: &str) -> Result<Vec<u8>, String> {
    if !docx {
        let mut v = cmir_json(bytes).ok_or("not a readable .cmir file")?;
        v.as_object_mut().ok_or("not a .cmir file")?.insert("docId".into(), serde_json::Value::String(id.into()));
        let out = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
        if is_gzip(bytes) {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(&out).map_err(|e| e.to_string())?;
            return gz.finish().map_err(|e| e.to_string());
        }
        return Ok(out);
    }
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not a .docx file: {e}"))?;
    let custom = with_property(zip_text(bytes, "docProps/custom.xml").as_deref(), "cmirDocId", id);
    let mut ct = zip_text(bytes, "[Content_Types].xml");
    if let Some(c) = ct.as_mut().filter(|c| !c.contains("docProps/custom.xml")) {
        *c = c.replacen("</Types>", "<Override PartName=\"/docProps/custom.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/></Types>", 1);
    }
    let mut rels = zip_text(bytes, "_rels/.rels");
    if let Some(r) = rels.as_mut().filter(|r| !r.contains("custom-properties")) {
        let mut max = 0;
        let mut rest = r.as_str();
        while let Some(i) = rest.find("Id=\"rId") {
            rest = &rest[i + 7..];
            max = max.max(rest.split('"').next().and_then(|d| d.parse::<u32>().ok()).unwrap_or(0));
        }
        *r = r.replacen("</Relationships>", &format!("<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties\" Target=\"docProps/custom.xml\"/></Relationships>", max + 1), 1);
    }
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut wrote_custom = false;
        for i in 0..z.len() {
            let name = z.by_index(i).map_err(|e| e.to_string())?.name().to_string();
            let replaced = match name.as_str() {
                "docProps/custom.xml" => {
                    wrote_custom = true;
                    Some(custom.clone())
                }
                "[Content_Types].xml" => ct.clone(),
                "_rels/.rels" => rels.clone(),
                _ => None,
            };
            match replaced {
                Some(text) => {
                    w.start_file(name, o).map_err(|e| e.to_string())?;
                    w.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                }
                None => w.raw_copy_file(z.by_index(i).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?,
            }
        }
        if !wrote_custom {
            w.start_file("docProps/custom.xml", o).map_err(|e| e.to_string())?;
            w.write_all(custom.as_bytes()).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_docx_and_cmir_and_keeps_the_rest() {
        let doc = crate::Doc::new(vec![crate::Para::text_para(crate::Kind::Tag, "A tag")]);
        let docx = crate::docx_export::export_docx(&doc, &Default::default());
        assert_eq!(read_doc_id(&docx, true), None);
        let out = stamp_doc_id(&docx, true, "abc-123").unwrap();
        assert_eq!(read_doc_id(&out, true).as_deref(), Some("abc-123"));
        let (back, _) = crate::import_docx(&out).unwrap();
        assert_eq!(back.paras[0].text(), "A tag");
        assert_eq!(back.doc_id.as_deref(), Some("abc-123"));
        // Stamping again replaces it.
        let again = stamp_doc_id(&out, true, "xyz").unwrap();
        assert_eq!(read_doc_id(&again, true).as_deref(), Some("xyz"));
        assert_eq!(zip_text(&again, "docProps/custom.xml").unwrap().matches("cmirDocId").count(), 1);
        let cmir = crate::serialize_native(&doc, "t");
        let out = stamp_doc_id(&cmir, false, "c-1").unwrap();
        assert_eq!(is_gzip(&out), is_gzip(&cmir));
        assert_eq!(read_doc_id(&out, false).as_deref(), Some("c-1"));
    }
}
