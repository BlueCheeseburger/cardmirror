//! Find in the flow (`flow-find.ts`): cells holding a query, tab by tab.

use regex::Regex;

use super::{CellPos, FlowDoc};

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub sheet_id: String,
    pub sheet_name: String,
    pub pos: CellPos,
    pub text: String,
    /// Byte range of the first hit.
    pub at: std::ops::Range<usize>,
}

/// Byte ranges of every hit of `query` in `text`.
pub fn hits(text: &str, query: &str, match_case: bool, whole_word: bool) -> Vec<std::ops::Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let Ok(re) = Regex::new(&format!("{}{}", if match_case { "" } else { "(?i)" }, regex::escape(query))) else { return Vec::new() };
    let wordy = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(m) = re.find_at(text, from) {
        if !whole_word || !(wordy(text[..m.start()].chars().next_back()) || wordy(text[m.end()..].chars().next())) {
            out.push(m.range());
            from = m.end();
        } else {
            from = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

pub fn find_in_flow(doc: &FlowDoc, query: &str, match_case: bool, whole_word: bool) -> Vec<Match> {
    let mut out = Vec::new();
    for s in &doc.sheets {
        // The map is in row, then column order.
        for (&(row, col), c) in &s.cells {
            if let Some(at) = hits(&c.text, query, match_case, whole_word).into_iter().next() {
                out.push(Match { sheet_id: s.id.clone(), sheet_name: s.name.clone(), pos: CellPos { row, col }, text: c.text.clone(), at });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn across_tabs_in_order() {
        let mut d = FlowDoc::new(false);
        d.sheets[0].set_text(2, 0, "Warming war");
        d.sheets[0].set_text(0, 3, "WAR");
        d.sheets[4].set_text(1, 1, "prewar");
        let at = |m: &[Match]| m.iter().map(|m| (m.sheet_name.clone(), m.pos.row, m.at.start)).collect::<Vec<_>>();
        assert_eq!(at(&find_in_flow(&d, "war", false, false)), [("Adv 1".into(), 0, 0), ("Adv 1".into(), 2, 0), ("Off 2".into(), 1, 3)]);
        assert_eq!(at(&find_in_flow(&d, "war", false, true)), [("Adv 1".into(), 0, 0), ("Adv 1".into(), 2, 8)]);
        assert_eq!(find_in_flow(&d, "WAR", true, false).len(), 1);
        assert_eq!(hits("a.b aXb", "a.b", false, false).len(), 1);
    }
}
