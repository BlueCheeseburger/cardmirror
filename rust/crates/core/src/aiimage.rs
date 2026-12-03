//! Image AI (`image-ai.ts`): alt text for a picture and a table read off a
//! picture. The pure parts: prompts, the context sent with the image, the
//! table JSON and its grid.

use serde_json::Value;

use crate::model::{Doc, Kind, IMAGE_CHAR};
use crate::tablegrid::Grid;

pub const ALT_TEXT_SYSTEM_PROMPT: &str = "You write short, plain-English alt text for images embedded in debate evidence documents. Keep the description to ONE sentence, under 25 words, factual, no commentary. Do not start with \"An image of\" or similar filler. Just describe what's visible.\n\nYou may also receive surrounding text from the document (the card's tag, cite, and the paragraphs immediately before and after the image) as context. Use it to decide which features of the image are salient enough to mention \u{2014} but the alt text describes the IMAGE itself, not the surrounding text. Do not quote or summarize the context in the alt text.";

const TABLE_SCHEMA_AND_RULES: &str = "the JSON schema (cells keep ONLY the fields they need):\n{\n  \"rows\": [\n    { \"cells\": [ { \"text\": \"string\", \"bold\": true, \"italic\": true, \"colspan\": 2, \"rowspan\": 2 } ] }\n  ]\n}\n\nRules:\n- One \"rows\" entry per visible row; one \"cells\" entry per visible cell.\n- OMIT cells that are spanned over by a merge from a previous cell (they are represented by colspan/rowspan on the merging cell).\n- \"text\" is the visible cell content as a plain string. Use a single space to separate words across line wraps.\n- Keep the JSON COMPACT to avoid running out of room: include \"bold\"/\"italic\" ONLY when they are true, and \"colspan\"/\"rowspan\" ONLY when they are greater than 1. Omit them otherwise \u{2014} a plain, unmerged cell is just { \"text\": \"...\" }.\n- (When you do include bold/italic, they reflect the dominant style of the whole cell.)\n- Do NOT include keys other than the five above.\n- Do NOT include any text outside the JSON.";

pub fn table_system_prompt() -> String {
    format!("You extract tables from images. Return ONLY valid JSON in {TABLE_SCHEMA_AND_RULES}")
}

pub fn table_repair_prompt() -> String {
    format!("You repair malformed table data. You are given another model's output that was supposed to be table JSON but FAILED validation (wrong shape, extra keys, markdown table, prose, truncation, etc.). Rewrite it as valid JSON matching exactly {TABLE_SCHEMA_AND_RULES}\n\nPreserve all of the table's content and structure from the input as faithfully as possible \u{2014} do not add, drop, or invent rows, cells, or text. Just fix the format. Return ONLY the corrected JSON.")
}

pub const TABLE_MAX_TOKENS: u32 = 16384;

/// The text sent with an image: the card's tag and cite, and the paragraphs
/// either side of the image's own (`formatImageContextForPrompt`).
pub fn image_context(doc: &Doc, para: usize) -> String {
    let t = |i: usize| doc.paras.get(i).filter(|p| p.kind != Kind::Raw).map(|p| p.text().replace(IMAGE_CHAR, "").trim().to_string()).unwrap_or_default();
    let (mut tag, mut cite) = (String::new(), String::new());
    // The card the image sits in: back to its Tag.
    for i in (0..=para.min(doc.paras.len().saturating_sub(1))).rev() {
        match doc.paras[i].kind {
            Kind::Tag => {
                for p in &doc.paras[doc.card_range(i)] {
                    if p.kind == Kind::Tag && tag.is_empty() {
                        tag = p.text().trim().to_string();
                    } else if p.kind == Kind::Normal && p.has_cite() && cite.is_empty() {
                        cite = p.text().trim().to_string();
                    }
                }
                break;
            }
            Kind::Normal | Kind::Undertag | Kind::Analytic | Kind::Raw => {}
            _ => break,
        }
    }
    let before = if para > 0 { t(para - 1) } else { String::new() };
    let after = t(para + 1);
    let mut lines = Vec::new();
    if !tag.is_empty() {
        lines.push(format!("Card tag: {tag}"));
    }
    if !cite.is_empty() {
        lines.push(format!("Cite: {cite}"));
    }
    if !before.is_empty() {
        lines.push(format!("Paragraph before the image: {before}"));
    }
    if !after.is_empty() {
        lines.push(format!("Paragraph after the image: {after}"));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("Context from the surrounding document:\n{}", lines.join("\n"))
    }
}

/// The `[ALT TEXT: …]` line, in the omission-bracket style (`[` when the
/// warning marker is a custom pair).
pub fn alt_label(alt: &str, open: &str) -> String {
    format!("{open}ALT TEXT: {alt}{}", crate::cites::close_for(open))
}

/// A reply's alt text: one line, whitespace folded.
pub fn clean_alt(reply: &str) -> String {
    reply.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub text: String,
    pub colspan: usize,
    pub rowspan: usize,
}

fn extract_json(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    if let Some(a) = t.find("```") {
        let rest = &t[a + 3..];
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        if let Some(b) = rest.find("```") {
            if let Ok(v) = serde_json::from_str::<Value>(rest[..b].trim()) {
                return Some(v);
            }
        }
    }
    let (a, b) = (t.find('{')?, t.rfind('}')?);
    if b > a {
        serde_json::from_str(&t[a..=b]).ok()
    } else {
        None
    }
}

/// `parseTableSpec`: rows of cells, defaults filled in; None when it isn't a table.
pub fn parse_table_spec(text: &str) -> Option<Vec<Vec<Cell>>> {
    let v = extract_json(text)?;
    let rows = v.get("rows")?.as_array().filter(|r| !r.is_empty())?;
    let span = |c: &Value, k: &str| c.get(k).and_then(Value::as_f64).filter(|n| *n >= 1.0).map_or(1, |n| (n as usize).min(200));
    let mut out = Vec::new();
    for r in rows {
        let cells = r.get("cells")?.as_array()?;
        let mut row = Vec::new();
        for c in cells {
            if !c.is_object() {
                return None;
            }
            row.push(Cell { text: c.get("text").and_then(Value::as_str).unwrap_or("").to_string(), colspan: span(c, "colspan"), rowspan: span(c, "rowspan") });
        }
        out.push(row);
    }
    Some(out)
}

/// Lay the cells out on a grid: each goes in the next free column of its
/// row, merges cover the cells they span (`(0, 0)`, no text). Bold and
/// italic aren't kept (the table editor's cells are plain text).
pub fn build_grid(rows: &[Vec<Cell>]) -> Grid {
    let nrows = rows.len();
    let mut occupied: Vec<Vec<bool>> = vec![Vec::new(); nrows];
    let mut origins: Vec<(usize, usize, Cell)> = Vec::new();
    let mut ncols = 0;
    for (r, row) in rows.iter().enumerate() {
        let mut c = 0;
        for cell in row {
            while occupied[r].get(c).copied().unwrap_or(false) {
                c += 1;
            }
            let rs = cell.rowspan.min(nrows - r);
            for dr in 0..rs {
                let o = &mut occupied[r + dr];
                if o.len() < c + cell.colspan {
                    o.resize(c + cell.colspan, false);
                }
                for dc in 0..cell.colspan {
                    o[c + dc] = true;
                }
            }
            origins.push((r, c, Cell { text: cell.text.clone(), colspan: cell.colspan, rowspan: rs }));
            ncols = ncols.max(c + cell.colspan);
            c += cell.colspan;
        }
    }
    let mut g = Grid::plain(vec![vec![String::new(); ncols]; nrows]);
    for (r, c, cell) in origins {
        for dr in 0..cell.rowspan {
            for dc in 0..cell.colspan {
                g.spans[r + dr][c + dc] = (0, 0);
            }
        }
        g.spans[r][c] = (cell.colspan as u16, cell.rowspan as u16);
        g.text[r][c] = cell.text;
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Para;

    #[test]
    fn table_json_parses_through_fences_and_defaults() {
        let t = parse_table_spec("```json\n{\"rows\":[{\"cells\":[{\"text\":\"A\",\"colspan\":2,\"bold\":true},{\"text\":\"B\"}]},{\"cells\":[{\"text\":\"c\"}]}]}\n```").unwrap();
        assert_eq!((t.len(), t[0][0].colspan, t[0][1].rowspan, t[1][0].text.as_str()), (2, 2, 1, "c"));
        assert!(parse_table_spec("| a | b |\n|---|---|").is_none());
        assert!(parse_table_spec("{\"rows\":[]}").is_none());
        assert!(parse_table_spec("{\"rows\":[{\"cells\":[3]}]}").is_none());
        assert!(parse_table_spec("here you go: {\"rows\":[{\"cells\":[{\"text\":\"x\"}]}]} done").is_some());
    }

    #[test]
    fn merges_cover_the_cells_they_span() {
        let c = |t: &str, cs, rs| Cell { text: t.into(), colspan: cs, rowspan: rs };
        // Row 1: a (2 wide), b (2 tall). Row 2: c, d under a; b covers the third column.
        let g = build_grid(&[vec![c("a", 2, 1), c("b", 1, 2)], vec![c("c", 1, 1), c("d", 1, 1)]]);
        assert_eq!((g.rows(), g.cols()), (2, 3));
        assert_eq!(g.spans[0], vec![(2, 1), (0, 0), (1, 2)]);
        assert_eq!(g.spans[1], vec![(1, 1), (1, 1), (0, 0)]);
        assert_eq!(g.text[1], vec!["c", "d", ""]);
        // A merge reaching past the last row is cut to it.
        let g = build_grid(&[vec![c("x", 1, 5)]]);
        assert_eq!(g.spans[0][0], (1, 1));
    }

    #[test]
    fn context_and_label() {
        let mut tag = Para::text_para(Kind::Tag, "A tag");
        tag.id = Some("h".into());
        let d = Doc::new(vec![tag, Para::text_para(Kind::Normal, "before text"), Para::text_para(Kind::Normal, "\u{FFFC}"), Para::text_para(Kind::Normal, "after text")]);
        let c = image_context(&d, 2);
        assert_eq!(c, "Context from the surrounding document:\nCard tag: A tag\nParagraph before the image: before text\nParagraph after the image: after text");
        assert_eq!(image_context(&Doc::new(vec![Para::text_para(Kind::Normal, "\u{FFFC}")]), 0), "");
        assert_eq!(alt_label("a map", "<<"), "<<ALT TEXT: a map>>");
        assert_eq!(clean_alt(" a  map\nof  x "), "a map of x");
    }
}
