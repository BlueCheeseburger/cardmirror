//! Typing aids (`autocorrect.ts`, `smart-quotes-plugin.ts`,
//! `custom-dash-plugin.ts`, `custom-autocorrect-plugin.ts`,
//! `auto-capitalize-plugin.ts`, `autolink.ts`) as pure functions over the
//! paragraph text before the cursor. Each returns what to replace; the
//! editor applies it and lets Backspace right after restore what was typed.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub smart_quotes: bool,
    /// A digit right after an opening ‘ flips it to ’ ('24 → ’24).
    pub quote_years: bool,
    pub custom_dash: bool,
    /// "---" or "--".
    pub dash_trigger: String,
    /// en, en-spaced, em, em-spaced.
    pub dash_style: String,
    pub dash_other: bool,
    pub dash_other_style: String,
    pub custom_autocorrect: bool,
    pub entries: Vec<(String, String)>,
    /// Tags and analytics only.
    pub auto_capitalize: bool,
    pub link_urls: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            smart_quotes: false,
            quote_years: true,
            custom_dash: false,
            dash_trigger: "---".into(),
            dash_style: "em".into(),
            dash_other: false,
            dash_other_style: "en".into(),
            custom_autocorrect: false,
            entries: Vec::new(),
            auto_capitalize: false,
            link_urls: false,
        }
    }
}

/// A replacement: chars `[from, cursor)` of the paragraph become `insert`
/// (which ends with the typed text, if any); Backspace restores `revert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub from: usize,
    pub insert: String,
    pub revert: String,
}

pub fn is_commit_delimiter(t: &str) -> bool {
    matches!(t, " " | "." | "," | ";" | ":" | "!" | "?")
}

/// `curlFor`.
pub fn curl_for(typed: char, prev: Option<char>) -> char {
    let opening = match prev {
        None => true,
        Some(c) => c.is_whitespace() || "{[(<'\"\u{2018}\u{201c}\u{2014}\u{2013}".contains(c),
    };
    match (typed, opening) {
        ('"', true) => '\u{201c}',
        ('"', false) => '\u{201d}',
        (_, true) => '\u{2018}',
        (_, false) => '\u{2019}',
    }
}

fn dash_out(style: &str) -> &'static str {
    match style {
        "en" => "\u{2013}",
        "en-spaced" => " \u{2013} ",
        "em-spaced" => " \u{2014} ",
        _ => "\u{2014}",
    }
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}'
}

/// The fix for typing `typed` at the end of `before` (the paragraph text up
/// to the cursor), or None. `in_heading` is true in tags and analytics.
pub fn on_type(cfg: &Config, before: &str, typed: &str, in_heading: bool) -> Option<Fix> {
    let chars: Vec<char> = before.chars().collect();
    let n = chars.len();
    let t: Vec<char> = typed.chars().collect();
    if t.len() != 1 {
        return None;
    }
    let c = t[0];
    // Smart quotes and the year apostrophe.
    if cfg.smart_quotes && (c == '\'' || c == '"') {
        let q = curl_for(c, chars.last().copied());
        return Some(Fix { from: n, insert: q.to_string(), revert: typed.into() });
    }
    if cfg.smart_quotes && cfg.quote_years && c.is_ascii_digit() && chars.last() == Some(&'\u{2018}') {
        return Some(Fix { from: n - 1, insert: format!("\u{2019}{c}"), revert: format!("\u{2018}{c}") });
    }
    // Custom dash.
    if cfg.custom_dash {
        let other = if cfg.dash_trigger == "---" { "--" } else { "---" };
        let triple_active = cfg.dash_trigger == "---" || (cfg.dash_other && other == "---");
        let rules: Vec<(&str, &str)> = {
            let mut v = vec![(cfg.dash_trigger.as_str(), cfg.dash_style.as_str())];
            if cfg.dash_other {
                v.push((other, cfg.dash_other_style.as_str()));
            }
            v
        };
        for (trigger, style) in rules {
            let deferred = trigger == "--" && triple_active;
            if c == '-' {
                if deferred {
                    continue;
                }
                let need = trigger.len() - 1;
                if n >= need && chars[n - need..].iter().all(|&x| x == '-') && !(n > need && chars[n - need - 1] == '-') {
                    return Some(Fix { from: n - need, insert: dash_out(style).into(), revert: trigger.into() });
                }
            } else if deferred && n >= 2 && chars[n - 2..] == ['-', '-'] && !(n > 2 && chars[n - 3] == '-') {
                return Some(Fix { from: n - 2, insert: format!("{}{c}", dash_out(style)), revert: format!("--{c}") });
            }
        }
    }
    if !is_commit_delimiter(typed) {
        return None;
    }
    // Custom autocorrect (with sentence capitalization layered on).
    if cfg.custom_autocorrect {
        if let Some((start, literal, mut rep)) = find_custom(before, &cfg.entries) {
            if cfg.auto_capitalize && in_heading {
                let prefix: String = chars[..start].iter().collect();
                let lead: String = rep.chars().take_while(|&x| word_char(x)).collect();
                if let Some((ws, _, cap)) = capitalization_for(&format!("{prefix}{lead}")) {
                    if ws == start {
                        rep = format!("{cap}{}", &rep[lead.len()..]);
                    }
                }
            }
            return Some(Fix { from: start, insert: format!("{rep}{typed}"), revert: format!("{literal}{typed}") });
        }
    }
    if cfg.auto_capitalize && in_heading {
        if let Some((ws, word, cap)) = capitalization_for(before) {
            return Some(Fix { from: ws, insert: format!("{cap}{typed}"), revert: format!("{word}{typed}") });
        }
    }
    None
}

/// `capitalizationFor`: (word start, word, capitalized) when the word just
/// finished starts a sentence (or is a standalone "i").
pub fn capitalization_for(before: &str) -> Option<(usize, String, String)> {
    const ABBR: &[&str] = &[
        "etc", "vs", "cf", "ca", "al", "st", "no", "nos", "vol", "vols", "ed", "eds", "pp", "fig", "figs", "ch", "sec", "para", "approx",
        "dept", "est", "mr", "mrs", "ms", "dr", "prof", "rev", "gen", "sen", "rep", "gov", "jr", "sr", "jan", "feb", "mar", "apr", "jun",
        "jul", "aug", "sep", "sept", "oct", "nov", "dec",
    ];
    let b: Vec<char> = before.chars().collect();
    let mut ws = b.len();
    while ws > 0 && word_char(b[ws - 1]) {
        ws -= 1;
    }
    let word: String = b[ws..].iter().collect();
    let first = word.chars().next()?;
    if !first.is_lowercase() {
        return None;
    }
    let cap: String = first.to_uppercase().chain(word.chars().skip(1)).collect();
    if cap == word {
        return None;
    }
    if word == "i" {
        return if ws > 0 && b[ws - 1] == '(' { None } else { Some((ws, word, "I".into())) };
    }
    let mut i = ws;
    while i > 0 && b[i - 1].is_whitespace() {
        i -= 1;
    }
    if i == ws {
        return if i == 0 { Some((ws, word, cap)) } else { None };
    }
    if i == 0 {
        return Some((ws, word, cap));
    }
    let mut j = i;
    while j > 0 && ")]}\"'\u{2019}\u{201d}".contains(b[j - 1]) {
        j -= 1;
    }
    if j == 0 {
        return None;
    }
    let term = b[j - 1];
    if !".!?".contains(term) {
        return None;
    }
    if term == '.' {
        if j >= 2 && b[j - 2] == '.' {
            return None;
        }
        let mut k = j - 1;
        while k > 0 && b[k - 1].is_alphanumeric() {
            k -= 1;
        }
        let tok: String = b[k..j - 1].iter().collect();
        if tok.is_empty() || (tok.chars().count() == 1 && tok.chars().all(char::is_alphabetic)) || ABBR.contains(&tok.to_lowercase().as_str()) {
            return None;
        }
    }
    Some((ws, word, cap))
}

/// `findCustomMatch`: (start, literal typed, replacement).
pub fn find_custom(before: &str, entries: &[(String, String)]) -> Option<(usize, String, String)> {
    let b: Vec<char> = before.chars().collect();
    let mut sorted: Vec<&(String, String)> = entries.iter().collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.0.chars().count()));
    for (from, to) in sorted {
        let fl = from.chars().count();
        if fl == 0 || fl > b.len() {
            continue;
        }
        let start = b.len() - fl;
        let literal: String = b[start..].iter().collect();
        let all_lower = !from.chars().any(char::is_uppercase);
        let rep = if all_lower { adapt_case(&literal, from, to) } else if literal == *from { Some(to.clone()) } else { None };
        let Some(rep) = rep else { continue };
        if start > 0 {
            let prev = b[start - 1];
            let f0 = from.chars().next().unwrap();
            if word_char(f0) {
                if word_char(prev) {
                    continue;
                }
            } else if prev == f0 {
                continue;
            }
        }
        return Some((start, literal, rep));
    }
    None
}

fn adapt_case(typed: &str, from: &str, to: &str) -> Option<String> {
    if typed == from {
        return Some(to.into());
    }
    if typed.to_lowercase() != from {
        return None;
    }
    if typed.chars().count() > 1 && typed == typed.to_uppercase() {
        return Some(to.to_uppercase());
    }
    let mut tc = typed.chars();
    let f = tc.next()?;
    if f.is_uppercase() && tc.as_str() == &from[from.chars().next()?.len_utf8()..] {
        let mut out = to.chars();
        return Some(out.next().map(|c| c.to_uppercase().chain(out).collect()).unwrap_or_default());
    }
    None
}

/// A URL that just ended at the cursor (on a space or Enter):
/// (start, end) chars, without trailing punctuation.
pub fn url_before(before: &str) -> Option<(usize, usize, String)> {
    let b: Vec<char> = before.chars().collect();
    let mut s = b.len();
    while s > 0 && !b[s - 1].is_whitespace() {
        s -= 1;
    }
    let mut e = b.len();
    while e > s && ".,;:!?)]}\"'\u{2019}\u{201d}".contains(b[e - 1]) {
        e -= 1;
    }
    let word: String = b[s..e].iter().collect();
    let lower = word.to_lowercase();
    let href = if lower.starts_with("http://") || lower.starts_with("https://") {
        word.clone()
    } else if lower.starts_with("www.") && word.len() > 4 {
        format!("https://{word}")
    } else {
        return None;
    };
    (word.len() > 8).then_some((s, e, href))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Config {
        Config {
            smart_quotes: true,
            custom_dash: true,
            custom_autocorrect: true,
            auto_capitalize: true,
            entries: vec![("fwk".into(), "framework".into()), ("(c)".into(), "\u{a9}".into())],
            ..Default::default()
        }
    }

    #[test]
    fn quotes() {
        let c = on();
        assert_eq!(on_type(&c, "he said ", "\"", false).unwrap().insert, "\u{201c}");
        assert_eq!(on_type(&c, "don", "'", false).unwrap().insert, "\u{2019}");
        assert_eq!(on_type(&c, "", "'", false).unwrap().insert, "\u{2018}");
        let f = on_type(&c, "Smith \u{2018}", "2", false).unwrap();
        assert_eq!((f.from, f.insert.as_str()), (6, "\u{2019}2"));
    }

    #[test]
    fn dashes() {
        let c = on();
        assert!(on_type(&c, "a-", "-", false).is_none());
        let f = on_type(&c, "a--", "-", false).unwrap();
        assert_eq!((f.from, f.insert.as_str(), f.revert.as_str()), (1, "\u{2014}", "---"));
        let mut both = on();
        both.dash_other = true;
        let f = on_type(&both, "a--", "b", false).unwrap();
        assert_eq!(f.insert, "\u{2013}b");
    }

    #[test]
    fn custom_and_capitalize() {
        let c = on();
        assert_eq!(on_type(&c, "the fwk", " ", false).unwrap().insert, "framework ");
        assert_eq!(on_type(&c, "the Fwk", " ", false).unwrap().insert, "Framework ");
        assert_eq!(on_type(&c, "the FWK", " ", false).unwrap().insert, "FRAMEWORK ");
        assert!(on_type(&c, "thefwk", " ", false).is_none());
        // Sentence start in a tag capitalizes the expansion.
        assert_eq!(on_type(&c, "Done. fwk", " ", true).unwrap().insert, "Framework ");
        assert_eq!(on_type(&c, "warming", " ", true).unwrap().insert, "Warming ");
        assert!(on_type(&c, "warming", " ", false).is_none(), "only tags and analytics");
        assert!(on_type(&c, "See etc. next", " ", true).is_none());
        assert!(on_type(&c, "The U.S. economy", " ", true).is_none());
        assert_eq!(on_type(&c, "It works. so", " ", true).unwrap().insert, "So ");
        assert_eq!(on_type(&c, "then i", " ", true).unwrap().insert, "I ");
    }

    #[test]
    fn urls() {
        assert_eq!(url_before("see https://x.org/a."), Some((4, 19, "https://x.org/a".into())));
        assert_eq!(url_before("www.example.com").unwrap().2, "https://www.example.com");
        assert!(url_before("not a url").is_none());
    }
}
