//! Author search (`e a <name>` in Search Everything): a port of
//! `src/editor/author-search.ts`.
//!
//! Two lists come back for a name like "stein": the cards whose cite names
//! that author, and the headings in the user's files that name the author
//! (`AT: Stein`, `Stein is a hack`). A heading that also holds an attack word
//! ranks first as a *response*; one that only names them is a *mention*. The
//! author's own cards are never listed as responses to them. It reads the
//! per-file records the tagline index keeps, so nothing is parsed per query.
//!
//! The desktop matches names with look-behind regexes; this port scans the
//! folded text by hand for the same boundaries.

use std::collections::HashMap;

use regex::Regex;

use crate::search::TaglineFile;

/// The words that make a heading naming an author read as a response to them.
pub const DEFAULT_ATTACK_WORDS: &str = "AT, answer to, hack, biased, bought, funded, unqualified, no qualifications, reject, ignore, discredit, debunked, retracted, indict, strike, agree, agrees, agreed, agreeing";

/// The default before 2026-12-07 (with A2, without strike and the forms of
/// agree). A stored copy of it, never edited, moves to the new list.
pub const PREVIOUS_DEFAULT_ATTACK_WORDS: &str = "AT, A2, answer to, hack, biased, bought, funded, unqualified, no qualifications, reject, ignore, discredit, debunked, retracted, indict";

/// The settings string ("AT, A2, hack, …") as a list.
pub fn parse_attack_words(setting: &str) -> Vec<String> {
    setting.split([',', '\n', ';']).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect()
}

/// Lowercase with accents dropped (the common Latin letters, one char each).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
            'ķ' => 'k',
            'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
            'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
            'ŕ' | 'ŗ' | 'ř' => 'r',
            'ś' | 'ŝ' | 'ş' | 'š' => 's',
            'ţ' | 'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c if ('\u{300}'..='\u{36f}').contains(&c) => '\0',
            c => c,
        })
        .filter(|&c| c != '\0')
        .collect()
}

fn alnum(c: char) -> bool {
    c.is_alphanumeric()
}

fn quote(c: char) -> bool {
    c == '\'' || c == '’'
}

/// The author surnames a cite names, folded: "Stein 21" → ["stein"];
/// "Stein and Lee 23" → ["stein", "lee"]; "Stein et al. 23" → ["stein"].
pub fn authors_from_cite(cite: &str) -> Vec<String> {
    thread_local! {
        static YEAR: Regex = Regex::new(r"(?s)[\s,(\[]+['’‘]?\d{2,4}\b.*$").unwrap();
        static ETAL: Regex = Regex::new(r"(?i)\bet\.?\s*al\.?").unwrap();
        static SPLIT: Regex = Regex::new(r"(?i)\s*(?:,|&|\+|;|\band\b)\s*").unwrap();
        static JUNK: Regex = Regex::new(r"[^\p{L}\p{N}'’\s-]").unwrap();
    }
    let s = cite.trim();
    if s.is_empty() {
        return Vec::new();
    }
    let s = YEAR.with(|r| r.replace(s, "").into_owned());
    let s = ETAL.with(|r| r.replace_all(&s, "").into_owned());
    let mut out: Vec<String> = Vec::new();
    for part in SPLIT.with(|r| r.split(&s).map(str::to_string).collect::<Vec<_>>()) {
        let f = fold(&part);
        let cleaned = JUNK.with(|r| r.replace_all(&f, "").into_owned()).replace('’', "'");
        let name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() >= 2 && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// What was typed after `e a `.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorQuery {
    pub words: Vec<String>,
    /// Two-digit year when one was typed.
    pub year: Option<String>,
}

/// "stein", "stein 21", "de la cruz '19" → words + optional year; None when no name.
pub fn parse_author_query(raw: &str) -> Option<AuthorQuery> {
    let folded = fold(raw);
    let mut tokens: Vec<&str> = folded.split_whitespace().collect();
    let mut year = None;
    if let Some(last) = tokens.last() {
        let digits = last.trim_start_matches(quote);
        if (digits.len() == 2 || digits.len() == 4) && digits.chars().all(|c| c.is_ascii_digit()) {
            year = Some(digits[digits.len() - 2..].to_string());
            tokens.pop();
        }
    }
    let words: Vec<String> = tokens
        .iter()
        .map(|t| t.chars().filter(|&c| alnum(c) || quote(c) || c == '-').collect::<String>().replace('’', "'"))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        None
    } else {
        Some(AuthorQuery { words, year })
    }
}

/// Whether a cite names the author typed (and the year, when one was typed):
/// keeps only the author's own cards out of a Logos text search.
pub fn cite_names_author(cite: &str, raw_query: &str) -> bool {
    let Some(q) = parse_author_query(raw_query) else { return false };
    author_matches(&authors_from_cite(cite), &q) && (q.year.is_none() || cite_year(cite) == q.year)
}

fn author_matches(authors: &[String], q: &AuthorQuery) -> bool {
    authors.iter().any(|a| {
        let have: Vec<&str> = a.split(' ').collect();
        q.words.iter().all(|w| have.contains(&w.as_str()))
    })
}

/// The two-digit year a cite carries (the first run of exactly 2 or 4 digits).
fn cite_year(cite: &str) -> Option<String> {
    let cs: Vec<char> = cite.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_ascii_digit() {
            let s = i;
            while i < cs.len() && cs[i].is_ascii_digit() {
                i += 1;
            }
            if i - s == 2 || i - s == 4 {
                return Some(cs[i - 2..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Every place the query's words (joined by whitespace) occur in `t`, with a
/// non-letter before; each is the char index just past the last word.
fn name_ends(t: &[char], words: &[String]) -> Vec<usize> {
    let ws: Vec<Vec<char>> = words.iter().map(|w| w.chars().collect()).collect();
    let mut out = Vec::new();
    for start in 0..t.len() {
        if start > 0 && alnum(t[start - 1]) {
            continue;
        }
        let mut p = start;
        let mut ok = true;
        for (k, w) in ws.iter().enumerate() {
            if k > 0 {
                let s = p;
                while p < t.len() && t[p].is_whitespace() {
                    p += 1;
                }
                if p == s {
                    ok = false;
                    break;
                }
            }
            if t.len() < p + w.len() || t[p..p + w.len()] != w[..] {
                ok = false;
                break;
            }
            p += w.len();
        }
        if ok {
            out.push(p);
        }
    }
    out
}

/// The name as a word: boundary after it, allowing `'s`, `s'` and `'`.
fn names_author(t: &[char], words: &[String]) -> bool {
    let after = |p: usize| p >= t.len() || !alnum(t[p]);
    name_ends(t, words).into_iter().any(|e| {
        after(e)
            || (e < t.len() && quote(t[e]) && (after(e + 1) || (e + 1 < t.len() && t[e + 1] == 's' && after(e + 2))))
            || (e + 1 < t.len() && t[e] == 's' && quote(t[e + 1]) && after(e + 2))
    })
}

/// A year written right after the name ("stein 21", "stein '2021"), as two digits.
fn year_after_name(t: &[char], words: &[String]) -> Option<String> {
    for e in name_ends(t, words) {
        let mut p = e;
        while p < t.len() && t[p].is_whitespace() {
            p += 1;
        }
        if p < t.len() && quote(t[p]) {
            p += 1;
        }
        let s = p;
        while p < t.len() && t[p].is_ascii_digit() {
            p += 1;
        }
        if p - s == 2 || p - s == 4 {
            return Some(t[p - 2..p].iter().collect());
        }
    }
    None
}

/// The attack words found in `text`, as the list spells them. Whole words
/// only; a short all-caps entry like AT / A2 matches as written.
pub fn attack_words_in(text: &str, words: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for w in words {
        let strict = w.chars().count() <= 2 && *w == w.to_uppercase();
        let norm = |s: &str| -> Vec<char> { if strict { s.chars().collect() } else { s.chars().flat_map(|c| c.to_lowercase()).collect() } };
        let (t, n) = (norm(text), norm(w));
        if n.is_empty() || n.len() > t.len() {
            continue;
        }
        let hit = (0..=t.len() - n.len()).any(|i| t[i..i + n.len()] == n[..] && (i == 0 || !alnum(t[i - 1])) && (i + n.len() == t.len() || !alnum(t[i + n.len()])));
        if hit && !found.contains(w) {
            found.push(w.clone());
        }
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A card by the author.
    By,
    /// A heading naming the author that also holds an attack word.
    Response,
    /// A heading that only names the author.
    Mention,
}

/// One row of the answer. `idx` is the card's ordinal for a `By` row, the
/// heading's index among all the file's headings otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorRow {
    pub path: std::path::PathBuf,
    pub rel_path: String,
    pub name: String,
    pub mtime_ms: u64,
    pub role: Role,
    pub idx: usize,
    /// Outline level of the heading (1 pocket … 3 block, 4 tag / analytic).
    pub level: u8,
    pub text: String,
    pub cite: String,
    pub matched: Vec<String>,
    pub also_in: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthorResult {
    pub by: Vec<AuthorRow>,
    pub responses: Vec<AuthorRow>,
    pub mentions: Vec<AuthorRow>,
    pub total_by: usize,
    pub total_responses: usize,
    pub total_mentions: usize,
}

/// The author's cards and the headings that answer them, over `files`.
pub fn search_authors(files: &[TaglineFile], raw_query: &str, attack: &[String], limit: usize) -> AuthorResult {
    let Some(q) = parse_author_query(raw_query) else { return AuthorResult::default() };
    struct Hit<'a> {
        file: &'a TaglineFile,
        row: AuthorRow,
    }
    // Insertion-ordered, deduplicated by text (and cite / level), newest file wins.
    let mut by: Vec<Hit> = Vec::new();
    let mut about: Vec<Hit> = Vec::new();
    let mut by_ix: HashMap<String, usize> = HashMap::new();
    let mut about_ix: HashMap<String, usize> = HashMap::new();
    fn keep<'a>(into: &mut Vec<Hit<'a>>, ix: &mut HashMap<String, usize>, key: String, file: &'a TaglineFile, row: AuthorRow) {
        match ix.get(&key) {
            None => {
                ix.insert(key, into.len());
                into.push(Hit { file, row });
            }
            Some(&k) => {
                let prev = &mut into[k];
                let also = prev.row.also_in + 1;
                if file.file.mtime_ms > prev.file.file.mtime_ms {
                    prev.file = file;
                    prev.row = row;
                }
                prev.row.also_in = also;
            }
        }
    }
    let make = |f: &TaglineFile, role, idx, level, text: &str, cite: &str, matched: Vec<String>| AuthorRow {
        path: f.file.path.clone(),
        rel_path: f.file.rel_path.clone(),
        name: f.file.name.clone(),
        mtime_ms: f.file.mtime_ms,
        role,
        idx,
        level,
        text: text.to_string(),
        cite: cite.to_string(),
        matched,
        also_in: 0,
    };
    for f in files {
        let rec = &f.record;
        // Indexed before author data existed: waits for its re-index.
        if rec.authors.len() != rec.tags.len() || rec.heads.t.is_empty() && !rec.tags.is_empty() {
            continue;
        }
        let mut own = std::collections::HashSet::new();
        for (i, authors) in rec.authors.iter().enumerate() {
            if !author_matches(authors, &q) {
                continue;
            }
            if let Some(y) = &q.year {
                if cite_year(rec.cites.get(i).map(String::as_str).unwrap_or("")).as_ref() != Some(y) {
                    continue;
                }
            }
            own.insert(i);
            let text = &rec.tags[i];
            if text.is_empty() {
                continue;
            }
            let cite = rec.cites.get(i).cloned().unwrap_or_default();
            let key = format!("{}\0{}", text.to_lowercase(), cite.to_lowercase());
            keep(&mut by, &mut by_ix, key, f, make(f, Role::By, i, 4, text, &cite, Vec::new()));
        }
        for h in 0..rec.heads.t.len() {
            let text = &rec.heads.t[h];
            if text.is_empty() {
                continue;
            }
            let folded: Vec<char> = fold(text).chars().collect();
            if !names_author(&folded, &q.words) {
                continue;
            }
            let card_ord = rec.heads.c[h];
            if card_ord >= 0 && rec.authors.get(card_ord as usize).is_some_and(|a| author_matches(a, &q)) {
                continue; // their own card
            }
            if let (Some(y), Some(near)) = (&q.year, year_after_name(&folded, &q.words)) {
                if &near != y {
                    continue; // a different year of the same surname
                }
            }
            let matched = attack_words_in(text, attack);
            let role = if matched.is_empty() { Role::Mention } else { Role::Response };
            let cite = if card_ord >= 0 { rec.cites.get(card_ord as usize).cloned().unwrap_or_default() } else { String::new() };
            let key = format!("{}\0{}", text.to_lowercase(), rec.heads.l[h]);
            keep(&mut about, &mut about_ix, key, f, make(f, role, h, rec.heads.l[h], text, &cite, matched));
        }
        let _ = own;
    }
    let newest = |a: &Hit, b: &Hit| {
        b.file.file.mtime_ms.cmp(&a.file.file.mtime_ms).then_with(|| a.file.file.name.to_lowercase().cmp(&b.file.file.name.to_lowercase())).then(a.row.idx.cmp(&b.row.idx))
    };
    by.sort_by(newest);
    let mut responses: Vec<Hit> = Vec::new();
    let mut mentions: Vec<Hit> = Vec::new();
    for h in about {
        if h.row.role == Role::Response {
            responses.push(h);
        } else {
            mentions.push(h);
        }
    }
    responses.sort_by(|a, b| b.row.matched.len().cmp(&a.row.matched.len()).then_with(|| newest(a, b)));
    mentions.sort_by(newest);
    let take = |v: Vec<Hit>| -> (usize, Vec<AuthorRow>) { (v.len(), v.into_iter().take(limit).map(|h| h.row).collect()) };
    let (total_by, by) = take(by);
    let (total_responses, responses) = take(responses);
    let (total_mentions, mentions) = take(mentions);
    AuthorResult { by, responses, mentions, total_by, total_responses, total_mentions }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{FileEntry, Heads, TaglineRecord};
    use std::path::PathBuf;

    #[test]
    fn cites_become_surnames() {
        assert_eq!(authors_from_cite("Stein 21"), vec!["stein"]);
        assert_eq!(authors_from_cite("Stein and Lee 23"), vec!["stein", "lee"]);
        assert_eq!(authors_from_cite("Stein et al. 23"), vec!["stein"]);
        assert_eq!(authors_from_cite("O'Brien '19"), vec!["o'brien"]);
        assert_eq!(authors_from_cite("de la Cruz 21"), vec!["de la cruz"]);
        assert_eq!(authors_from_cite("Müller, Åkesson 20"), vec!["muller", "akesson"]);
        assert!(authors_from_cite("").is_empty());
    }

    #[test]
    fn queries_take_a_year() {
        let q = parse_author_query("de la Cruz '19").unwrap();
        assert_eq!((q.words, q.year), (vec!["de".into(), "la".into(), "cruz".into()], Some("19".into())));
        assert_eq!(parse_author_query("stein 2021").unwrap().year, Some("21".into()));
        assert!(parse_author_query("21").is_none());
    }

    #[test]
    fn a_cite_is_kept_only_for_its_own_author_and_year() {
        assert!(cite_names_author("Stein 21 [prof]", "stein"));
        assert!(cite_names_author("Stein and Lee 21", "lee 21"));
        assert!(!cite_names_author("Stein 21", "stein 19"));
        assert!(!cite_names_author("Lee 21", "stein"));
    }

    #[test]
    fn attack_words_need_whole_words_and_caps_for_short_ones() {
        let w = parse_attack_words(DEFAULT_ATTACK_WORDS);
        assert_eq!(attack_words_in("AT: Stein", &w), vec!["AT"]);
        assert!(attack_words_in("look at Stein", &w).is_empty());
        assert_eq!(attack_words_in("Stein is a hack and biased", &w), vec!["hack", "biased"]);
        assert!(attack_words_in("Stein hacker", &w).is_empty());
    }

    #[test]
    fn names_allow_possessives_but_not_longer_words() {
        let t = |s: &str| fold(s).chars().collect::<Vec<_>>();
        let w = vec!["stein".to_string()];
        assert!(names_author(&t("AT: Stein"), &w));
        assert!(names_author(&t("Stein's evidence"), &w));
        assert!(names_author(&t("Steins' evidence"), &w));
        assert!(!names_author(&t("Steinberg says"), &w));
        assert!(!names_author(&t("Bernstein says"), &w));
        assert_eq!(year_after_name(&t("AT: Stein 19"), &w), Some("19".into()));
    }

    fn file(name: &str, mtime: u64, tags: &[(&str, &str)], heads: &[(u8, &str, i32)]) -> TaglineFile {
        let rec = TaglineRecord {
            tags: tags.iter().map(|t| t.0.to_string()).collect(),
            cites: tags.iter().map(|t| t.1.to_string()).collect(),
            authors: tags.iter().map(|t| authors_from_cite(t.1)).collect(),
            heads: Heads { l: heads.iter().map(|h| h.0).collect(), t: heads.iter().map(|h| h.1.to_string()).collect(), c: heads.iter().map(|h| h.2).collect() },
        };
        TaglineFile::new(FileEntry::new(PathBuf::from(name), name.to_string(), mtime), rec)
    }

    #[test]
    fn finds_cards_responses_and_mentions() {
        let a = file("a.docx", 2, &[("Stein proves it", "Stein 21"), ("It is false", "Lee 20")], &[(3, "AT: Stein", -1), (4, "Stein proves it", 0), (4, "It is false", 1), (3, "Stein is cited often", -1)]);
        let b = file("b.docx", 1, &[("Stein proves it", "Stein 21")], &[(4, "Stein proves it", 0)]);
        let r = search_authors(&[a, b], "stein", &parse_attack_words(DEFAULT_ATTACK_WORDS), 50);
        assert_eq!((r.total_by, r.by.len()), (1, 1));
        assert_eq!((r.by[0].name.as_str(), r.by[0].also_in), ("a", 1));
        assert_eq!(r.responses.len(), 1);
        assert_eq!((r.responses[0].text.as_str(), r.responses[0].matched.clone()), ("AT: Stein", vec!["AT".to_string()]));
        assert_eq!(r.mentions.len(), 1);
        assert_eq!(r.mentions[0].text, "Stein is cited often");
        // Their own card is not a response to them, and a different year drops the match.
        assert!(search_authors(&[file("c.docx", 1, &[("x", "Stein 21")], &[(4, "AT: Stein 19", -1)])], "stein 21", &[], 5).mentions.is_empty());
    }
}
