//! Flows save as .xlsx (`flow-xlsx.ts`), so anyone can open one in Excel or
//! Google Sheets. Formatting Excel can show is real cell formatting; the rest
//! (card links, a tab's side, arrows) rides in a hidden `_cardmirror` sheet
//! as JSON, applied on open only to cells whose text still matches.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write as _};

use roxmltree::{Document, Node};
use serde_json::{json, Value};

use super::{clean_columns, own_columns, parse_cell_key, Arrow, Cell, FlowDoc, Sheet, Side, COLUMNS, DEFAULT_ROWS, MAX_COLUMNS, MAX_ROWS, PF_COLUMNS, PF_COLUMNS_NEG_FIRST};

const META_SHEET: &str = "_cardmirror";
/// Excel's cell limit is 32,767 characters.
const META_CHUNK: usize = 30000;
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Characters XML 1.0 forbids outright.
            '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' => {}
            c => out.push(c),
        }
    }
    out
}

fn col_letter(col: usize) -> String {
    let (mut n, mut s) = (col + 1, String::new());
    while n > 0 {
        s.insert(0, (b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    s
}

/// `B12` → (11, 1).
fn cell_ref(r: &str) -> Option<(usize, usize)> {
    let d = r.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = r.split_at(d);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let col = letters.bytes().fold(0usize, |n, b| n * 26 + (b.to_ascii_uppercase() - 64) as usize) - 1;
    Some((digits.parse::<usize>().ok()?.checked_sub(1)?, col))
}

/// A color washed toward white, as ARGB.
fn tint(hex: &str, amount: f64) -> String {
    let n = u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).ok().filter(|_| hex.trim().trim_start_matches('#').len() == 6).unwrap_or(0);
    let mix = |v: u32| (255.0 - (255.0 - (v & 255) as f64) * amount).round() as u8;
    format!("FF{:02X}{:02X}{:02X}", mix(n >> 16), mix(n >> 8), mix(n))
}

/// Excel sheet names: ≤31 characters, none of `[]:*?/\`, unique.
fn excel_names(sheets: &[Sheet]) -> Vec<String> {
    let mut used = vec![META_SHEET.to_lowercase()];
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    sheets
        .iter()
        .map(|s| {
            let clean = s.name.replace(['[', ']', ':', '*', '?', '/', '\\'], " ");
            let base = clean.trim_matches('\'').trim();
            let base = cut(if base.is_empty() { "Sheet" } else { base }, 31);
            let mut name = base.clone();
            for i in 2.. {
                if !used.contains(&name.to_lowercase()) {
                    break;
                }
                let suffix = format!(" ({i})");
                name = cut(&base, 31 - suffix.len()) + &suffix;
            }
            used.push(name.to_lowercase());
            name
        })
        .collect()
}

/// Cell formats, in the order `cellXfs` lists them.
struct Styles {
    fonts: Vec<(bool, bool, u8, bool)>,
    fills: Vec<String>,
    /// Font, indent, fill, centered.
    xfs: Vec<(usize, u8, usize, bool)>,
}

impl Styles {
    fn new() -> Self {
        Styles { fonts: vec![(false, false, 0, false)], fills: Vec::new(), xfs: vec![(0, 0, 0, false)] }
    }

    fn index<T: PartialEq>(list: &mut Vec<T>, v: T) -> usize {
        list.iter().position(|x| *x == v).unwrap_or_else(|| {
            list.push(v);
            list.len() - 1
        })
    }

    fn xf(&mut self, font: (bool, bool, u8, bool), indent: u8, fill: String, center: bool) -> usize {
        let font = Self::index(&mut self.fonts, font);
        let fill = Self::index(&mut self.fills, fill) + 2;
        Self::index(&mut self.xfs, (font, indent, fill, center))
    }

    fn xml(&self) -> String {
        let mut s = format!(r#"{HEAD}<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="{}">"#, self.fonts.len());
        for (b, i, u, strike) in &self.fonts {
            let _ = write!(
                s,
                r#"<font>{}{}{}{}<sz val="11"/><color rgb="FF000000"/><name val="Calibri"/><family val="2"/></font>"#,
                if *b { "<b/>" } else { "" },
                if *i { "<i/>" } else { "" },
                if *strike { "<strike/>" } else { "" },
                ["", "<u/>", r#"<u val="double"/>"#][*u as usize]
            );
        }
        let _ = write!(s, r#"</fonts><fills count="{}"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>"#, self.fills.len() + 2);
        for c in &self.fills {
            let _ = write!(s, r#"<fill><patternFill patternType="solid"><fgColor rgb="{c}"/><bgColor indexed="64"/></patternFill></fill>"#);
        }
        let _ = write!(
            s,
            r#"</fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="{}">"#,
            self.xfs.len()
        );
        for (n, (font, indent, fill, center)) in self.xfs.iter().enumerate() {
            let _ = write!(
                s,
                r#"<xf numFmtId="0" fontId="{font}" fillId="{fill}" borderId="0" xfId="0"{}{}><alignment vertical="top" wrapText="1"{}{}/></xf>"#,
                if n > 0 { r#" applyFont="1" applyAlignment="1""# } else { "" },
                if *fill > 0 { r#" applyFill="1""# } else { "" },
                if *center { r#" horizontal="center""# } else { "" },
                if *indent > 0 { format!(r#" indent="{indent}""#) } else { String::new() }
            );
        }
        s.push_str(r#"</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#);
        s
    }
}

fn inline_cell(r: &str, text: &str, xf: usize) -> String {
    let s = if xf > 0 { format!(r#" s="{xf}""#) } else { String::new() };
    format!(r#"<c r="{r}" t="inlineStr"{s}><is><t xml:space="preserve">{}</t></is></c>"#, esc(text))
}

fn sheet_xml(doc: &FlowDoc, sheet: &Sheet, styles: &mut Styles, aff: &str, neg: &str) -> String {
    let side = |c: usize| if doc.is_aff(c) { aff } else { neg };
    let mut rows = String::from(r#"<row r="1">"#);
    for (c, name) in doc.column_names().iter().enumerate() {
        rows += &inline_cell(&format!("{}1", col_letter(c)), name, styles.xf((true, false, 0, false), 0, tint(side(c), 0.32), true));
    }
    rows.push_str("</row>");
    let mut by_row: BTreeMap<usize, String> = BTreeMap::new();
    for ((r, c), cell) in sheet.cells.iter().filter(|(_, c)| !c.text.is_empty()) {
        let font = (cell.bold, cell.italic, if cell.dunder { 2 } else { cell.underline as u8 }, cell.strike);
        let xf = styles.xf(font, cell.indent, tint(side(*c), 0.14), false);
        *by_row.entry(*r).or_default() += &inline_cell(&format!("{}{}", col_letter(*c), r + 2), &cell.text, xf);
    }
    for (r, cells) in by_row {
        let _ = write!(rows, r#"<row r="{}">{cells}</row>"#, r + 2);
    }
    let mut cols = String::new();
    for c in 0..doc.cols() {
        let xf = styles.xf((false, false, 0, false), 0, tint(side(c), 0.14), false);
        let _ = write!(cols, r#"<col min="{0}" max="{0}" width="32" customWidth="1" style="{xf}"/>"#, c + 1);
    }
    format!(
        r#"{HEAD}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight="15"/><cols>{cols}</cols><sheetData>{rows}</sheetData></worksheet>"#
    )
}

fn meta_xml(json: &str) -> String {
    let mut rows = format!(r#"<row r="1">{}</row>"#, inline_cell("A1", "CardMirror flow data (styles and card links). Editing it can break them.", 0));
    // Excel counts UTF-16 units.
    let (mut chunk, mut units, mut r) = (String::new(), 0, 2);
    let mut flush = |chunk: &mut String, r: &mut usize| {
        if !chunk.is_empty() {
            let _ = write!(rows, r#"<row r="{r}">{}</row>"#, inline_cell(&format!("A{r}"), chunk, 0));
            chunk.clear();
            *r += 1;
        }
    };
    for c in json.chars() {
        if units + c.len_utf16() > META_CHUNK {
            flush(&mut chunk, &mut r);
            units = 0;
        }
        units += c.len_utf16();
        chunk.push(c);
    }
    flush(&mut chunk, &mut r);
    format!(r#"{HEAD}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#)
}

/// `aff` / `neg`: the column colors, `#rrggbb`.
pub fn flow_to_xlsx(doc: &FlowDoc, aff: &str, neg: &str) -> Vec<u8> {
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut styles = Styles::new();
    let names = excel_names(&doc.sheets);
    let sheets: Vec<Value> = doc
        .sheets
        .iter()
        .zip(&names)
        .map(|(s, n)| {
            let mut v = serde_json::to_value(s).expect("plain data");
            v["name"] = json!(n);
            v
        })
        .collect();
    let mut meta = json!({ "app": "cardmirror-flow", "v": 1, "activeSheet": doc.active_sheet, "sheets": sheets });
    if let Some(c) = &doc.columns {
        meta["columns"] = json!(c);
    }
    let mut parts: Vec<(String, String)> = doc.sheets.iter().zip(&names).map(|(s, n)| (n.clone(), sheet_xml(doc, s, &mut styles, aff, neg))).collect();
    parts.push((META_SHEET.into(), meta_xml(&meta.to_string())));
    let (mut entries, mut rels, mut overrides) = (String::new(), String::new(), String::new());
    for (i, (name, _)) in parts.iter().enumerate() {
        let n = i + 1;
        let _ = write!(entries, r#"<sheet name="{}" sheetId="{n}"{} r:id="rId{n}"/>"#, esc(name), if name == META_SHEET { r#" state="hidden""# } else { "" });
        let _ = write!(rels, r#"<Relationship Id="rId{n}" Type="{REL}/worksheet" Target="worksheets/sheet{n}.xml"/>"#);
        let _ = write!(overrides, r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#);
    }
    let _ = write!(rels, r#"<Relationship Id="rId{}" Type="{REL}/styles" Target="styles.xml"/>"#, parts.len() + 1);
    let mut files = vec![
        (
            "[Content_Types].xml".to_string(),
            format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{overrides}</Types>"#),
        ),
        (
            "_rels/.rels".to_string(),
            format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
        ),
        (
            "xl/workbook.xml".to_string(),
            format!(
                r#"{HEAD}<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{REL}"><bookViews><workbookView activeTab="{}"/></bookViews><sheets>{entries}</sheets></workbook>"#,
                doc.active_index()
            ),
        ),
        ("xl/_rels/workbook.xml.rels".to_string(), format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#)),
        ("xl/styles.xml".to_string(), styles.xml()),
    ];
    files.extend(parts.into_iter().enumerate().map(|(i, (_, xml))| (format!("xl/worksheets/sheet{}.xml", i + 1), xml)));
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in files {
        z.start_file(name, o).and_then(|_| Ok(z.write_all(text.as_bytes())?)).expect("writing to memory");
    }
    z.finish().expect("writing to memory").into_inner()
}

// ---- Reading ----

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn part(zip: &mut Zip, name: &str) -> Option<String> {
    let mut s = String::new();
    // No flow part is anywhere near this big; a zip bomb's can be.
    zip.by_name(name).ok()?.take(64 << 20).read_to_string(&mut s).ok()?;
    Some(s)
}

fn by_local<'a, 'i>(root: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    root.descendants().filter(move |n| n.tag_name().name() == name)
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.tag_name().name() == name)
}

fn own_text(n: Node) -> String {
    n.children().filter_map(|c| c.text()).collect()
}

/// Every `<t>` joined, without phonetic runs (`<rPh>`).
fn rich_text(n: Node) -> String {
    by_local(n, "t").filter(|t| t.parent().is_none_or(|p| p.tag_name().name() != "rPh")).map(own_text).collect()
}

/// The styles a cell format carries, on an empty cell.
fn read_styles(xml: &str) -> Vec<Cell> {
    let Ok(doc) = Document::parse(xml) else { return Vec::new() };
    let root = doc.root_element();
    let fonts: Vec<Cell> = by_local(root, "fonts")
        .next()
        .into_iter()
        .flat_map(|f| f.children().filter(|n| n.tag_name().name() == "font"))
        .map(|f| {
            let on = |k: &str| child(f, k).is_some_and(|n| n.attribute("val") != Some("0"));
            let u = child(f, "u").map(|u| u.attribute("val").unwrap_or("single"));
            let double = matches!(u, Some("double" | "doubleAccounting"));
            Cell { bold: on("b"), italic: on("i"), strike: on("strike"), dunder: double, underline: !double && u.is_some_and(|v| v != "none"), ..Default::default() }
        })
        .collect();
    let xfs = by_local(root, "cellXfs").next();
    xfs
        .into_iter()
        .flat_map(|x| x.children().filter(|n| n.tag_name().name() == "xf"))
        .map(|xf| {
            let font = xf.attribute("fontId").and_then(|f| f.parse::<usize>().ok()).unwrap_or(0);
            let indent = child(xf, "alignment").and_then(|a| a.attribute("indent")).and_then(|i| i.parse::<u32>().ok()).unwrap_or(0);
            Cell { indent: indent.min(3) as u8, ..fonts.get(font).cloned().unwrap_or_default() }
        })
        .collect()
}

pub fn xlsx_to_flow(bytes: &[u8]) -> Result<FlowDoc, String> {
    const NO_SHEETS: &str = "This spreadsheet has no sheets to flow on.";
    let mut zip = Zip::new(Cursor::new(bytes)).map_err(|_| "This file isn’t an .xlsx spreadsheet.".to_string())?;
    let book = part(&mut zip, "xl/workbook.xml").ok_or("This spreadsheet has no workbook in it.")?;
    let book = Document::parse(&book).map_err(|_| "This spreadsheet has no workbook in it.".to_string())?;
    let mut targets = HashMap::new();
    if let Some(x) = part(&mut zip, "xl/_rels/workbook.xml.rels") {
        if let Ok(d) = Document::parse(&x) {
            for r in by_local(d.root_element(), "Relationship") {
                let t = r.attribute("Target").unwrap_or("");
                let path = t.strip_prefix('/').map_or_else(|| format!("xl/{}", t.trim_start_matches("./")), str::to_string);
                targets.insert(r.attribute("Id").unwrap_or("").to_string(), path);
            }
        }
    }
    let strings: Vec<String> = part(&mut zip, "xl/sharedStrings.xml")
        .and_then(|x| Document::parse(&x).ok().map(|d| by_local(d.root_element(), "si").map(rich_text).collect()))
        .unwrap_or_default();
    let formats = part(&mut zip, "xl/styles.xml").map(|x| read_styles(&x)).unwrap_or_default();

    let mut sheets: Vec<Sheet> = Vec::new();
    let mut meta: Option<Value> = None;
    // The first header row, for a spreadsheet with no CardMirror data.
    let mut first_header: Option<Vec<String>> = None;
    // CardMirror's own data first: it says what the columns are called.
    let mut listed: Vec<Node> = by_local(book.root_element(), "sheet").collect();
    listed.sort_by_key(|s| s.attribute("name") != Some(META_SHEET));
    for s in listed {
        let name = s.attribute("name").unwrap_or("Sheet");
        let rid = s.attributes().find(|a| a.name() == "id").map_or("", |a| a.value());
        let Some(xml) = targets.get(rid).and_then(|t| part(&mut zip, t)) else { continue };
        let Ok(xml) = Document::parse(&xml) else { continue };
        let mut cells: Vec<(usize, usize, Cell)> = Vec::new();
        for c in by_local(xml.root_element(), "c") {
            let Some((row, col)) = c.attribute("r").and_then(cell_ref) else { continue };
            let v = child(c, "v").map(own_text).unwrap_or_default();
            let text = match c.attribute("t") {
                Some("s") => v.trim().parse::<usize>().ok().and_then(|i| strings.get(i).cloned()).unwrap_or_default(),
                Some("inlineStr") => child(c, "is").map(rich_text).unwrap_or_default(),
                Some("b") => if v == "1" { "TRUE" } else { "FALSE" }.into(),
                _ => v,
            };
            if !text.is_empty() {
                let fmt = c.attribute("s").and_then(|s| formats.get(s.parse::<usize>().ok()?)).cloned().unwrap_or_default();
                cells.push((row, col, Cell { text, ..fmt }));
            }
        }
        if name == META_SHEET {
            cells.retain(|(r, c, _)| *c == 0 && *r >= 1);
            cells.sort_by_key(|(r, _, _)| *r);
            let text: String = cells.into_iter().map(|(_, _, c)| c.text).collect();
            meta = serde_json::from_str::<Value>(&text).ok().filter(|m| m["app"] == "cardmirror-flow");
            continue;
        }
        // Row 1 is the speech header when it names one of the flow's own
        // columns in its place, one of policy's speeches, or all of Public
        // Forum's (AS or AR alone could be anything).
        let mut top: Vec<(usize, String)> = cells.iter().filter(|(r, _, _)| *r == 0).map(|(_, c, x)| (*c, x.text.trim().to_string())).collect();
        top.sort_by_key(|(c, _)| *c);
        let own = meta.as_ref().and_then(|m| m["columns"].as_array().cloned()).unwrap_or_default();
        let header = top.iter().any(|(c, n)| own.get(*c).is_some_and(|o| o == n.as_str()) || COLUMNS.iter().any(|p| p.eq_ignore_ascii_case(n)));
        let names: Vec<String> = top.into_iter().map(|(_, n)| n).collect();
        let header = header || pf_header(&names).is_some();
        if header {
            first_header.get_or_insert(names);
        }
        let mut sheet = Sheet::new(name, None);
        for (r, c, cell) in cells {
            let Some(r) = r.checked_sub(header as usize).filter(|r| *r < MAX_ROWS && c < MAX_COLUMNS) else { continue };
            sheet.set_cell(r, c, Some(cell));
        }
        sheet.rows = sheet.rows.max(DEFAULT_ROWS);
        sheets.push(sheet);
    }
    // Columns past the last speech go once the flow's own are known.
    let columns = match &meta {
        Some(m) if m["columns"].is_array() => clean_columns(m["columns"].as_array().into_iter().flatten().filter_map(Value::as_str)),
        _ => first_header.as_deref().and_then(pf_header),
    };
    let ncols = columns.as_ref().map_or(COLUMNS.len(), Vec::len);
    for s in &mut sheets {
        s.cells.retain(|k, _| k.1 < ncols);
    }
    let mut active = sheets.first().ok_or(NO_SHEETS)?.id.clone();
    if let Some(meta) = meta {
        for sheet in &mut sheets {
            let Some(m) = meta["sheets"].as_array().into_iter().flatten().find(|m| m["name"] == sheet.name) else { continue };
            match m["side"].as_str() {
                Some("aff") => sheet.side = Side::Aff,
                Some("neg") => sheet.side = Side::Neg,
                _ => {}
            }
            if let Some(id) = m["id"].as_str().filter(|i| !i.is_empty()) {
                if meta["activeSheet"] == id {
                    active = id.to_string();
                }
                sheet.id = id.to_string();
            }
            if let Some(n) = m["rows"].as_u64() {
                sheet.rows = sheet.rows.max(n as usize).min(MAX_ROWS);
            }
            sheet.arrows = m["arrows"].as_array().into_iter().flatten().filter_map(Arrow::from_json).collect();
            for (k, saved) in m["cells"].as_object().into_iter().flatten() {
                // Only where the text is still what CardMirror wrote.
                let (Some((r, c)), Some(saved)) = (parse_cell_key(k), Cell::from_json(saved)) else { continue };
                if sheet.cell(r, c).is_some_and(|here| here.text == saved.text) {
                    sheet.set_cell(r, c, Some(saved));
                }
            }
        }
    }
    Ok(FlowDoc { v: 1, sheets, active_sheet: active, columns: own_columns(columns) })
}

/// Public Forum's columns when a header row names exactly its speeches (a PF
/// flow saved without CardMirror's data).
fn pf_header(names: &[String]) -> Option<Vec<String>> {
    [PF_COLUMNS, PF_COLUMNS_NEG_FIRST].into_iter().find(|c| c.len() == names.len() && c.iter().zip(names).all(|(a, b)| a.eq_ignore_ascii_case(b))).map(|c| c.map(String::from).to_vec())
}

/// Did CardMirror save this .xlsx? (It carries the hidden data sheet.)
pub fn is_cardmirror_xlsx(bytes: &[u8]) -> bool {
    let Ok(mut zip) = Zip::new(Cursor::new(bytes)) else { return false };
    let Some(book) = part(&mut zip, "xl/workbook.xml") else { return false };
    Document::parse(&book).is_ok_and(|d| by_local(d.root_element(), "sheet").any(|s| s.attribute("name") == Some(META_SHEET)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> FlowDoc {
        let mut d = FlowDoc::new(false);
        let s = &mut d.sheets[3];
        s.name = "T: what/else?".into();
        s.set_cell(0, 1, Some(Cell { text: "Link <&> \"hat\"".into(), bold: true, dunder: true, src: Some("cmsrc1.x".into()), ..Default::default() }));
        s.set_cell(1, 1, Some(Cell { text: "two\nlines ".into(), italic: true, strike: true, indent: 1, ..Default::default() }));
        s.set_cell(120, 6, Some(Cell { text: "é🎉".repeat(9000), underline: true, ..Default::default() }));
        s.arrows.push(Arrow { id: "a1".into(), fx1: 0.25, fy1: 0.5, fx2: 0.75, fy2: 0.125 });
        d.active_sheet = s.id.clone();
        d
    }

    #[test]
    fn saves_and_opens_again() {
        let d = sample();
        let bytes = flow_to_xlsx(&d, "#1d4ed8", "#b91c1c");
        assert!(is_cardmirror_xlsx(&bytes));
        let mut back = xlsx_to_flow(&bytes).unwrap();
        assert_eq!(back.sheets[3].name, "T  what else");
        back.sheets[3].name = d.sheets[3].name.clone();
        assert_eq!(back, d);
    }

    /// The file with its hidden data sheet renamed, as another app would leave it.
    fn without_data(bytes: &[u8]) -> Vec<u8> {
        let mut zin = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let (name, mut s) = (f.name().to_string(), String::new());
            f.read_to_string(&mut s).unwrap();
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(s.replace(META_SHEET, "Notes").as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn other_columns_are_kept() {
        for (format, custom) in [("pf", ""), ("custom", "One,Two,Three")] {
            let mut d = FlowDoc::with_columns(false, super::super::columns_for_format(format, custom));
            d.sheets[0].set_text(0, 2, "third");
            assert_eq!(xlsx_to_flow(&flow_to_xlsx(&d, "#1d4ed8", "#b91c1c")).unwrap(), d);
        }
        let mut d = FlowDoc::with_columns(false, super::super::columns_for_format("pf", ""));
        d.swap_pf_order(0.0);
        d.sheets[1].set_text(3, 7, "last");
        let got = xlsx_to_flow(&without_data(&flow_to_xlsx(&d, "#1d4ed8", "#b91c1c"))).unwrap();
        assert_eq!((got.pf_first(), got.sheets[1].cell(3, 7).unwrap().text.as_str()), (Some(Side::Neg), "last"));
    }

    #[test]
    fn without_our_data_excels_formatting_is_read() {
        let bytes = flow_to_xlsx(&sample(), "#1d4ed8", "#b91c1c");
        let plain = without_data(&bytes);
        assert!(!is_cardmirror_xlsx(&plain));
        let d = xlsx_to_flow(&plain).unwrap();
        let hat = d.sheets[3].cell(0, 1).unwrap();
        assert!(hat.bold && hat.dunder && hat.src.is_none());
        assert_eq!(d.sheets[3].cell(1, 1).unwrap().indent, 1);
        assert_eq!(d.sheets[3].side, Side::Neg);
    }

    #[test]
    fn what_is_not_a_flow() {
        assert_eq!(xlsx_to_flow(b"nope").unwrap_err(), "This file isn’t an .xlsx spreadsheet.");
        assert!(!is_cardmirror_xlsx(b"nope"));
        assert_eq!((cell_ref("AB12"), cell_ref("12"), cell_ref("A")), (Some((11, 27)), None, None));
        assert_eq!(col_letter(27), "AB");
        assert_eq!(tint("#000000", 0.14), "FFDBDBDB");
    }
}
