//! Find in the document (`find-replace-plugin.ts`): what counts as a match.
//! Curly and straight quotes are the same, as are all dashes, and "..." is
//! the same as "…".

use std::ops::Range;

use crate::edit::Pos;
use crate::model::{Doc, Para};
use crate::motion::is_word;

/// The most matches one search keeps.
pub const CAP: usize = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
}

/// One match, in the text of a paragraph or of a table's cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub para: usize,
    pub from: usize,
    pub to: usize,
    /// The cell's row and column, in a table.
    pub cell: Option<(usize, usize)>,
}

impl Match {
    pub fn start(&self) -> Pos {
        Pos::new(self.para, self.from)
    }

    pub fn end(&self) -> Pos {
        Pos::new(self.para, self.to)
    }
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}'..='\u{201B}' => '\'',
        '\u{201C}'..='\u{201F}' => '"',
        '\u{058A}' | '\u{05BE}' | '\u{1400}' | '\u{1806}' | '\u{2010}'..='\u{2015}' | '\u{2053}' | '\u{207B}' | '\u{208B}' | '\u{2212}' | '\u{2E17}' | '\u{2E1A}' | '\u{2E3A}' | '\u{2E3B}' | '\u{2E40}' | '\u{2E5D}' | '\u{301C}' | '\u{3030}' | '\u{30A0}' | '\u{FE31}' | '\u{FE32}' | '\u{FE58}' | '\u{FE63}' | '\u{FF0D}' => '-',
        c => c,
    }
}

/// `s` as it is compared, with where each character came from (and the end).
fn normalize(s: &[char], case: bool) -> (Vec<char>, Vec<usize>) {
    let (mut out, mut map) = (Vec::with_capacity(s.len()), Vec::with_capacity(s.len() + 1));
    let mut i = 0;
    while i < s.len() {
        map.push(i);
        if s[i..].starts_with(&['.', '.', '.']) {
            out.push('…');
            i += 3;
            continue;
        }
        let c = fold(s[i]);
        let mut low = c.to_lowercase();
        out.push(match (low.next(), low.next()) {
            (Some(l), None) if !case => l,
            _ => c,
        });
        i += 1;
    }
    map.push(s.len());
    (out, map)
}

impl Query {
    /// The ranges of `text` that match, one after another.
    pub fn in_text(&self, text: &str) -> Vec<(usize, usize)> {
        let needle: Vec<char> = self.text.chars().collect();
        let (needle, _) = normalize(&needle, self.case);
        let mut out = Vec::new();
        if needle.is_empty() || text.len() < needle.len() {
            return out;
        }
        let chars: Vec<char> = text.chars().collect();
        let (hay, map) = normalize(&chars, self.case);
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] != needle[..] {
                i += 1;
                continue;
            }
            let (a, b) = (map[i], map[i + needle.len()]);
            if self.word && (a > 0 && is_word(chars[a - 1]) || chars.get(b).copied().is_some_and(is_word)) {
                i += 1;
                continue;
            }
            out.push((a, b));
            i += needle.len();
        }
        out
    }

    /// The matches in paragraphs `r`, in order. A match is within one line of
    /// text; in `scope`, wholly inside it.
    pub fn in_paras(&self, paras: &[Para], r: Range<usize>, scope: Option<(Pos, Pos)>) -> Vec<Match> {
        let mut out = Vec::new();
        if self.text.is_empty() {
            return out;
        }
        let r = match scope {
            Some((a, b)) => r.start.max(a.para)..r.end.min(b.para + 1),
            None => r,
        };
        for i in r {
            if out.len() >= CAP {
                break;
            }
            match paras[i].grid.as_deref() {
                Some(g) => {
                    for (row, col, cell) in g.each() {
                        let mut at = 0;
                        for p in &cell.paras {
                            out.extend(self.in_text(&p.text()).into_iter().map(|(a, b)| Match { para: i, from: at + a, to: at + b, cell: Some((row, col)) }));
                            at += p.len() + 1;
                        }
                    }
                }
                None => {
                    let inside = |a: usize, b: usize| scope.is_none_or(|s| s.0 <= Pos::new(i, a) && Pos::new(i, b) <= s.1);
                    out.extend(self.in_text(&paras[i].text()).into_iter().filter(|&(a, b)| inside(a, b)).map(|(from, to)| Match { para: i, from, to, cell: None }));
                }
            }
        }
        out.truncate(CAP);
        out
    }

    pub fn in_doc(&self, doc: &Doc) -> Vec<Match> {
        self.in_paras(&doc.paras, 0..doc.paras.len(), None)
    }
}

/// The text either side of a match, for the results list: 30 characters,
/// "…" where there is more.
pub fn snippet(doc: &Doc, m: &Match) -> [String; 3] {
    const PAD: usize = 30;
    let text = match m.cell {
        None => doc.paras.get(m.para).map(Para::text),
        Some((r, c)) => doc.paras.get(m.para).and_then(|p| p.grid.as_deref()).filter(|g| r < g.rows() && c < g.cols()).map(|g| g.cell(r, c).text()),
    };
    let chars: Vec<char> = text.unwrap_or_default().chars().collect();
    let (a, b) = (m.from.min(chars.len()), m.to.min(chars.len()));
    // Runs of spaces and line breaks show as one space.
    let one = |s: &[char]| {
        let mut out = String::new();
        for &c in s {
            if !c.is_whitespace() {
                out.push(c);
            } else if !out.ends_with(' ') {
                out.push(' ');
            }
        }
        out
    };
    let (from, to) = (a.saturating_sub(PAD), (b + PAD).min(chars.len()));
    [
        format!("{}{}", if from > 0 { "…" } else { "" }, one(&chars[from..a])),
        chars[a..b].iter().collect(),
        format!("{}{}", one(&chars[b..to]), if to < chars.len() { "…" } else { "" }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use crate::tablegrid::Grid;

    fn q(text: &str, case: bool, word: bool) -> Query {
        Query { text: text.into(), case, word }
    }

    #[test]
    fn quotes_dashes_and_ellipses_match_however_they_were_typed() {
        assert_eq!(q("don't", false, false).in_text("I DON’T"), [(2, 7)]);
        assert_eq!(q("“a”", false, false).in_text("\"a\""), [(0, 3)]);
        assert_eq!(q("a-b", false, false).in_text("a—b a–b"), [(0, 3), (4, 7)]);
        assert_eq!(q("so…on", false, false).in_text("x... so...on"), [(5, 12)]);
        assert_eq!(q("...", false, false).in_text("a … b"), [(2, 3)]);
    }

    #[test]
    fn case_and_whole_words() {
        assert_eq!(q("US", false, false).in_text("us US use").len(), 3);
        assert_eq!(q("US", true, false).in_text("us US use"), [(3, 5)]);
        assert_eq!(q("us", false, true).in_text("us US use bus_us"), [(0, 2), (3, 5), (14, 16)]);
        // An apostrophe is part of the word, as it is for the caret.
        assert!(q("don", false, true).in_text("don’t").is_empty());
        assert!(q("", false, true).in_text("don’t").is_empty());
    }

    #[test]
    fn a_scope_and_tables() {
        let t = |s: &str| Para::text_para(Kind::Normal, s);
        let table = Para::table(None, None, Grid::plain(vec![vec!["no".into(), "one cat".into()]]));
        let doc = Doc::new(vec![t("cat cat"), table, t("cat")]);
        let all = q("cat", false, false).in_doc(&doc);
        assert_eq!(all.iter().map(|m| (m.para, m.from, m.cell)).collect::<Vec<_>>(), [(0, 0, None), (0, 4, None), (1, 4, Some((0, 1))), (2, 0, None)]);
        let some = q("cat", false, false).in_paras(&doc.paras, 0..3, Some((Pos::new(0, 1), Pos::new(2, 2))));
        assert_eq!(some, all[1..3], "a match cut by the edge is out");
        assert_eq!(snippet(&doc, &all[2]), ["one ".to_string(), "cat".into(), "".into()]);
    }
}
