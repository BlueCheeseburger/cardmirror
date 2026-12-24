//! The AI cite creator (`src/editor/ai/cite-creator.ts`, `cite-token-match.ts`
//! and `cite-prompt-presets.ts`): the prompt, reading the model's delimited
//! reply, and replacing the selection with the cite and the cite mark.

use crate::edit::Pos;
use crate::llm::parse_json_loose;
use crate::model::*;

pub const DEFAULT_AI_CITE_PROMPT: &str = include_str!("ai_cite_prompt.txt");
pub const MAX_CITE_PROMPT_PRESETS: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct AiCite {
    pub cite: String,
    pub tokens: Vec<String>,
}

/// Fill the `{DATE}` placeholders with today's date as M-D-YYYY.
pub fn resolve_cite_prompt(template: &str, (y, m, d): (i32, u32, u32)) -> String {
    template.replace("{DATE}", &format!("{m}-{d}-{y}"))
}

pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}' | '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{FFFC}')
}

/// Strip invisible junk, then collapse every whitespace run to one space.
fn sanitize(s: &str) -> String {
    let mut out = String::new();
    let mut ws = false;
    for c in s.chars().filter(|c| !is_invisible(*c)) {
        if c.is_whitespace() {
            if !ws {
                out.push(' ');
            }
            ws = true;
        } else {
            out.push(c);
            ws = false;
        }
    }
    out
}

fn find_marker(text: &str, name: &str) -> Option<usize> {
    regex::Regex::new(&format!(r"(?i)\[\[\s*{name}\s*\]\]")).unwrap().find(text).map(|m| m.start())
}

fn after_first_line(s: &str) -> &str {
    s.find('\n').map(|i| &s[i + 1..]).unwrap_or("")
}

/// `parseCiteResponse`.
pub fn parse_cite_response(text: &str) -> Result<AiCite, String> {
    let cite_i = find_marker(text, "CITE");
    let tok_i = find_marker(text, "TOKENS");
    let end_i = find_marker(text, "END");
    let (Some(c), Some(t)) = (cite_i, tok_i) else {
        return Err("Cite response missing the [[CITE]] / [[TOKENS]] markers.".into());
    };
    if t < c {
        return Err("Cite response missing the [[CITE]] / [[TOKENS]] markers.".into());
    }
    let cite = sanitize(after_first_line(&text[c..t])).trim().to_string();
    if cite.is_empty() {
        return Err("Cite response had an empty cite section.".into());
    }
    let tok_end = end_i.filter(|e| *e > t).unwrap_or(text.len());
    let end_marker = regex::Regex::new(r"(?i)\[\[\s*END\s*\]\]").unwrap();
    let tokens = after_first_line(&text[t..tok_end])
        .trim()
        .lines()
        .filter(|l| !l.trim().is_empty() && !end_marker.is_match(l))
        .map(|l| sanitize(l).trim_start_matches(' ').to_string())
        .collect();
    Ok(AiCite { cite, tokens })
}

/// Case and typography folding that keeps one char per char.
pub fn fold_for_token_match(s: &str) -> String {
    s.chars()
        .map(|c| {
            let c = match c {
                '\u{2018}' | '\u{2019}' | '\u{2BC}' => '\'',
                '\u{201C}' | '\u{201D}' => '"',
                '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
                '\u{A0}' => ' ',
                c => c,
            };
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(x), None) => x,
                _ => c,
            }
        })
        .collect()
}

fn char_find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

/// Where each token lands in `cite_text` (char ranges), and how many
/// tokens found a home (`markCiteTokensInText`): both sides folded, a token
/// that misses retrying with its edge punctuation trimmed.
pub fn locate_tokens(cite_text: &str, tokens: &[String]) -> (Vec<(usize, usize)>, usize) {
    let folded: Vec<char> = fold_for_token_match(cite_text).chars().collect();
    let mut spans = Vec::new();
    let mut hit = 0;
    for token in tokens.iter().filter(|t| !t.is_empty()) {
        let first = fold_for_token_match(token);
        let trimmed = first.trim_matches(|c: char| c.is_whitespace() || ".,;:'\"()".contains(c)).to_string();
        let mut cands = vec![first.clone()];
        if !trimmed.is_empty() && trimmed != first {
            cands.push(trimmed);
        }
        for needle in cands {
            let n: Vec<char> = needle.chars().collect();
            let mut found = false;
            let mut at = 0;
            while let Some(i) = char_find(&folded, &n, at) {
                spans.push((i, i + n.len()));
                found = true;
                at = i + n.len();
            }
            if found {
                hit += 1;
                break;
            }
        }
    }
    (spans, hit)
}

/// How a cite landed: how many tokens were styled.
#[derive(Debug, PartialEq)]
pub struct Applied {
    pub marked: usize,
    pub caret: Pos,
}

/// Replace `[from, to]` with the cite, mark the tokens, and give the cite a
/// paragraph of its own (`buildCiteTransaction`).
pub fn apply_cite(doc: &mut Doc, from: Pos, to: Pos, cite: &AiCite) -> Applied {
    let (mut from, mut to) = (doc.clamp(from.min(to)), doc.clamp(from.max(to)));
    // A selection that only grabs the paragraph break after its last line
    // stops at the end of that line instead.
    if to.offset == 0 && to.para > from.para {
        let prev = to.para - 1;
        let end = Pos::new(prev, doc.paras[prev].len());
        if end > from {
            to = end;
        }
    }
    if from > to {
        from = to;
    }
    let at = doc.delete(from, to);
    let start = at;
    let none = Marks::default();
    let end = doc.insert_text(at, &cite.cite, &none);
    // The cite is one line, so `end` is on the same paragraph.
    let len = cite.cite.chars().count();
    let (spans, marked) = locate_tokens(&cite.cite, &cite.tokens);
    for (a, b) in spans {
        doc.apply_marks(Pos::new(start.para, start.offset + a), Pos::new(start.para, start.offset + b), |m| m.evidence = Some(Evidence::Cite));
    }
    let _ = len;
    // Its own paragraph: split after, then before.
    let mut cite_para = start.para;
    let split = |doc: &mut Doc, para: usize, off: usize| {
        let p = &mut doc.paras[para];
        let i = p.split_at(off);
        let tail: Vec<Run> = p.runs.split_off(i);
        p.normalize();
        let mut np = Para::new(p.kind, tail);
        np.zone = p.zone;
        np.indent = p.indent;
        np.spacing = p.spacing.clone();
        if p.kind.is_heading() {
            np.id = Some(new_heading_id());
        }
        doc.paras.insert(para + 1, np);
    };
    if end.offset < doc.paras[end.para].len() && !doc.paras[end.para].kind.is_heading() {
        split(doc, end.para, end.offset);
    }
    if start.offset > 0 && !doc.paras[start.para].kind.is_heading() {
        split(doc, start.para, start.offset);
        cite_para = start.para + 1;
    }
    Applied { marked, caret: Pos::new(cite_para, doc.paras[cite_para].len()) }
}

/// The toast for a cite that carries no cite mark, or None when it's styled.
pub fn unstyled_notice(cite: &AiCite, marked: usize) -> Option<&'static str> {
    if cite.tokens.is_empty() {
        Some("Cite created, but the AI named no author/date to style \u{2014} select them and press F8.")
    } else if marked == 0 {
        Some("Cite created, but the author/date couldn\u{2019}t be located to style \u{2014} select them and press F8.")
    } else {
        None
    }
}

/// The text a model reply holds, for callers that only want JSON-ish data.
pub fn json_of(text: &str) -> Option<serde_json::Value> {
    parse_json_loose(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_is_the_desktop_prompt() {
        assert!(DEFAULT_AI_CITE_PROMPT.starts_with("Today's date is {DATE}."));
        assert!(DEFAULT_AI_CITE_PROMPT.contains("[[CITE]]"));
        assert!(resolve_cite_prompt(DEFAULT_AI_CITE_PROMPT, (2026, 12, 3)).starts_with("Today's date is 12-3-2026."));
    }

    #[test]
    fn replies_parse_and_tokens_are_cleaned() {
        let r = parse_cite_response("Sure\n[[CITE]]\nLaura Weiss  &\n John Bresnahan 3/26, text\u{200B}\n[[TOKENS]]\nWeiss & \nBresnahan 3/26\n[[END]]").unwrap();
        assert_eq!(r.cite, "Laura Weiss & John Bresnahan 3/26, text");
        assert_eq!(r.tokens, vec!["Weiss & ".to_string(), "Bresnahan 3/26".to_string()]);
        assert!(parse_cite_response("no markers").is_err());
        assert!(parse_cite_response("[[CITE]]\n\n[[TOKENS]]\nx").is_err());
    }

    #[test]
    fn tokens_match_loosely() {
        let (spans, n) = locate_tokens("Carla Norrl\u{f6}f et al. 24, Prof", &["NORRL\u{d6}F ET AL. 24".to_string(), "missing".to_string()]);
        assert_eq!((spans, n), (vec![(6, 23)], 1));
        let (spans, n) = locate_tokens("Smith 24 and Smith 24", &["(Smith 24)".to_string()]);
        assert_eq!((spans.len(), n), (2, 1));
    }

    #[test]
    fn a_cite_replaces_the_selection_and_stands_alone() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "before RAW INFO after")]);
        let cite = AiCite { cite: "Jo Smith 24, prof".into(), tokens: vec!["Smith 24".into()] };
        let a = apply_cite(&mut d, Pos::new(0, 7), Pos::new(0, 15), &cite);
        assert_eq!(a.marked, 1);
        let texts: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert_eq!(texts, vec!["before ", "Jo Smith 24, prof", " after"]);
        let marked: String = d.paras[1].runs.iter().filter(|r| r.marks.evidence == Some(Evidence::Cite)).map(|r| r.text.as_str()).collect();
        assert_eq!(marked, "Smith 24");
        assert_eq!(a.caret, Pos::new(1, 17));
    }

    #[test]
    fn a_selection_grabbing_the_trailing_break_leaves_the_next_paragraph_alone() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "RAW"), Para::text_para(Kind::Normal, "next")]);
        let cite = AiCite { cite: "Jo Smith 24".into(), tokens: vec!["Smith 24".into()] };
        apply_cite(&mut d, Pos::new(0, 0), Pos::new(1, 0), &cite);
        let texts: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert_eq!(texts, vec!["Jo Smith 24", "next"]);
    }
}
