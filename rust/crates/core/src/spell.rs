//! Spellcheck (`viewport-spellcheck.ts`). The TS app runs nspell over the
//! en `.aff` / `.dic` plus `dict/debate.dic`; here the same three files go
//! through `spellbook`, a Rust Hunspell. The word rule, the skips (short
//! words, ALL CAPS, names) and the personal dictionary / session ignore
//! list follow the TS module.

use std::collections::{HashMap, HashSet};

use crate::model::*;

const AFF: &str = include_str!("../../../../src/editor/dict/en.aff");
const DIC: &str = include_str!("../../../../src/editor/dict/en.dic");
const DEBATE: &str = include_str!("../../../../src/editor/dict/debate.dic");

pub struct Speller {
    dict: spellbook::Dictionary,
    cache: HashMap<String, bool>,
    ignored: HashSet<String>,
    /// Bumped whenever a verdict can change (a word added or ignored), so
    /// callers can drop cached results.
    pub generation: u64,
}

impl Speller {
    /// Build the dictionary and teach it the user's own words.
    pub fn new(user_words: &[String]) -> Self {
        let dic = format!("{DIC}\n{DEBATE}");
        let mut dict = spellbook::Dictionary::new(AFF, &dic).expect("bundled dictionary parses");
        for w in user_words {
            let _ = dict.add(w);
        }
        Speller { dict, cache: HashMap::new(), ignored: HashSet::new(), generation: 1 }
    }

    pub fn is_correct(&mut self, w: &str) -> bool {
        if self.ignored.contains(w) {
            return true;
        }
        if let Some(&v) = self.cache.get(w) {
            return v;
        }
        let v = self.dict.check(w);
        self.cache.insert(w.to_string(), v);
        v
    }

    /// Up to seven suggestions, as the TS menu shows.
    pub fn suggest(&self, w: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dict.suggest(w, &mut out);
        out.truncate(7);
        out
    }

    /// Add to Dictionary (the caller persists the word).
    pub fn add(&mut self, w: &str) {
        let _ = self.dict.add(w);
        self.cache.remove(w);
        self.generation += 1;
    }

    /// Ignore, for this session only.
    pub fn ignore(&mut self, w: &str) {
        self.ignored.insert(w.to_string());
        self.generation += 1;
    }
}

/// Curly apostrophes → straight, 1:1 (`foldApostrophes`).
pub fn fold_apostrophes(w: &str) -> String {
    w.chars().map(|c| if c == '\u{2019}' || c == '\u{02BC}' { '\'' } else { c }).collect()
}

fn is_word_start(c: char) -> bool {
    c.is_ascii_alphabetic()
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\'' || c == '\u{2019}' || c == '\u{02BC}'
}

/// `misspelledRangesIn`: misspelled words of one paragraph as char ranges.
/// The paragraph's text is checked whole, so a word whose formatting
/// changes mid-word is one word; a picture or note ends a word.
pub fn misspelled(p: &Para, is_correct: &mut dyn FnMut(&str) -> bool, skip_names: bool) -> Vec<(usize, usize)> {
    if p.kind == Kind::Raw {
        return Vec::new();
    }
    let text: Vec<char> = p.runs.iter().flat_map(|r| if r.is_atom() { vec!['\u{FFFF}'] } else { r.text.chars().collect() }).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if !is_word_start(text[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < text.len() && is_word_char(text[i]) {
            i += 1;
        }
        let raw: String = text[start..i].iter().collect();
        let w = fold_apostrophes(&raw).trim_end_matches('\'').to_string();
        let n = w.chars().count();
        if n < 3 || w == w.to_uppercase() || is_correct(&w) {
            continue;
        }
        if skip_names && looks_like_name(&text, start, &w) {
            continue;
        }
        out.push((start, start + n));
    }
    out
}

/// `looksLikeName`: a capital inside the word, or a capitalized word not
/// opening a sentence (a paragraph's start doesn't count as one; a word
/// after `.` is checked unless the period closes an abbreviation).
fn looks_like_name(text: &[char], index: usize, word: &str) -> bool {
    if word.chars().skip(1).any(|c| c.is_ascii_uppercase()) {
        return true;
    }
    if !word.starts_with(|c: char| c.is_ascii_uppercase()) {
        return false;
    }
    let mut i = index as isize - 1;
    let skip = |c: char| c.is_whitespace() || "\"'\u{201C}\u{201D}\u{2018}\u{2019}([{".contains(c);
    while i >= 0 && skip(text[i as usize]) {
        i -= 1;
    }
    if i < 0 {
        return true;
    }
    let c = text[i as usize];
    if c == '!' || c == '?' {
        return false;
    }
    if c != '.' {
        return true;
    }
    let mut j = i - 1;
    while j >= 0 && (text[j as usize].is_ascii_alphabetic() || text[j as usize] == '.') {
        j -= 1;
    }
    let token: String = text[(j + 1) as usize..i as usize].iter().collect();
    token.chars().count() <= 3 || token.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_skips() {
        let mut sp = Speller::new(&["Zorblax".into()]);
        let p = Para::new(
            Kind::Normal,
            vec![Run::plain("Teh signifi"), Run::new("cant recieve weren\u{2019}t NATO dogs' McKinsey. Smithers agreed. Dr. Smithers too! Zorblax", Marks { italic: true, ..Default::default() })],
        );
        let mut check = |w: &str| sp.is_correct(w);
        let hits: Vec<String> = misspelled(&p, &mut check, true).iter().map(|&(a, b)| p.text().chars().skip(a).take(b - a).collect()).collect();
        // "Teh" opens the paragraph (treated as a name); "Smithers" after a
        // sentence end is checked; after "Dr." it is a name.
        assert_eq!(hits, vec!["recieve", "Smithers"]);
        let mut check = |w: &str| sp.is_correct(w);
        assert!(misspelled(&p, &mut check, false).len() >= 4);
        assert!(sp.suggest("recieve").contains(&"receive".to_string()));
        sp.ignore("recieve");
        assert!(sp.is_correct("recieve"));
        sp.add("Smithers");
        assert!(sp.is_correct("Smithers"));
    }
}
