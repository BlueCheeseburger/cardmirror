//! Send to Verbatim Flow (`flow-port.ts`): the text of the selected blocks
//! as the cells to write down the Flow workbook's active column.

use crate::model::{Doc, Kind};
use crate::similar::block_type;
use crate::Pos;

/// The cell values to send. Every paragraph the selection touches counts
/// whole; with a caret, the card or analytic unit around it (else its
/// paragraph). `headings_only` skips card body prose and sends only the
/// cite-marked words of a cite line; `single_cell` joins everything into
/// one cell, one line per block.
pub fn cells(doc: &Doc, from: Pos, to: Pos, headings_only: bool, single_cell: bool) -> Vec<String> {
    let (from, to) = (from.min(to), from.max(to));
    let range = if from == to {
        let mut h = from.para;
        while h > 0 && matches!(doc.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
            h -= 1;
        }
        if matches!(doc.paras[h].kind, Kind::Tag | Kind::Analytic) && doc.card_range(h).contains(&from.para) {
            doc.card_range(h)
        } else {
            from.para..from.para + 1
        }
    } else {
        from.para..to.para + 1
    };
    let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut blocks = Vec::new();
    for i in range {
        let p = &doc.paras[i];
        if p.kind == Kind::Raw {
            // A table's cell paragraphs are blocks of their own.
            for row in &p.table {
                for c in row.iter().flat_map(|c| c.split('\n')) {
                    let t = clean(c);
                    if !t.is_empty() {
                        blocks.push(t);
                    }
                }
            }
            continue;
        }
        let ty = block_type(doc, i);
        if headings_only && ty == "card_body" {
            continue;
        }
        let raw = if headings_only && ty == "cite_paragraph" { crate::cites::collect_cite_text(std::slice::from_ref(p)) } else { p.text() };
        let t = clean(&raw.replace(crate::model::IMAGE_CHAR, ""));
        if !t.is_empty() {
            blocks.push(t);
        }
    }
    if single_cell && !blocks.is_empty() {
        vec![blocks.join("\n")]
    } else {
        blocks
    }
}

/// The message for a bridge error (`flowError`).
pub fn error_message(e: &str) -> String {
    match e {
        "excel-not-open" => "Open Excel with your Flow before sending.".into(),
        "no-flow-workbook" => "Open an Excel workbook with \"Flow\" in its name.".into(),
        "no-active-sheet" => "Your Flow workbook has no active sheet.".into(),
        "template-not-found" => "Verbatim Flow isn’t installed (Debate.xltm not found).".into(),
        "windows-only" | "unsupported" => "The Verbatim Flow integration is Windows-only.".into(),
        other => format!("Flow: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Evidence, Marks, Para, Run};

    #[test]
    fn cells_for_a_card_and_headings_only() {
        let doc = Doc::new(vec![
            Para::text_para(Kind::Block, "Block  heading"),
            Para::text_para(Kind::Tag, "Warming bad"),
            Para::new(Kind::Normal, vec![Run::new("Smith", Marks { evidence: Some(Evidence::Cite), ..Default::default() }), Run::plain(" 24, professor at a place")]),
            Para::text_para(Kind::Normal, "Body\\nprose here."),
        ]);
        let caret = Pos::new(3, 2);
        assert_eq!(cells(&doc, caret, caret, false, false), vec!["Warming bad", "Smith 24, professor at a place", "Body\\nprose here."]);
        assert_eq!(cells(&doc, caret, caret, true, false), vec!["Warming bad", "Smith"]);
        assert_eq!(cells(&doc, Pos::new(0, 1), Pos::new(1, 2), false, true), vec!["Block heading\nWarming bad"]);
        assert_eq!(cells(&Doc::new(vec![Para::text_para(Kind::Normal, " ")]), Pos::new(0, 0), Pos::new(0, 0), false, false), Vec::<String>::new());
    }
}
