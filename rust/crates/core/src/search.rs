//! Search Everything's matching and file index: ports of
//! `src/editor/file-search.ts` (the matcher, file-name ranking, exclusions),
//! `src/editor/tagline-search.ts` (card taglines across files) and the
//! listing / tagline crawl of `apps/desktop/src/file-index-core.ts` and
//! `tagline-index-core.ts` (one folder walk, then the taglines of each file,
//! newest first, re-read only when a file's modified time changes, kept in
//! a JSON cache, capped at 600,000 taglines).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Doc, Evidence, Kind};

pub fn tokenize_query(q: &str) -> Vec<String> {
    q.to_lowercase().split_whitespace().map(str::to_string).collect()
}

fn starts_at_word_boundary(text: &str, tok: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(tok) {
        let at = from + i;
        let prev = text[..at].chars().next_back();
        if prev.is_none_or(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit())) {
            return true;
        }
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

pub fn matches_all_tokens(p: &str, s: &str, tokens: &[String]) -> bool {
    tokens.iter().all(|t| p.contains(t.as_str()) || (!s.is_empty() && s.contains(t.as_str())))
}

/// `matchTier`: 0 exact, 1 prefix, 2 all tokens in the primary field with
/// the first at a word start, 3 all in the primary, 4 some only in the
/// secondary; None when a token is missing.
pub fn match_tier(p: &str, s: &str, tokens: &[String], q: &str, t0: &str) -> Option<u8> {
    if !matches_all_tokens(p, s, tokens) {
        return None;
    }
    if p == q {
        return Some(0);
    }
    if p.starts_with(q) {
        return Some(1);
    }
    if tokens.iter().all(|t| p.contains(t.as_str())) {
        return Some(if starts_at_word_boundary(p, t0) { 2 } else { 3 });
    }
    Some(4)
}

/// Rank `items` by match tier, then `tiebreak` (an empty query keeps all).
pub fn rank<T: Clone>(items: &[T], query: &str, primary: impl Fn(&T) -> String, secondary: impl Fn(&T) -> String, tiebreak: impl Fn(&T, &T) -> std::cmp::Ordering) -> Vec<T> {
    let tokens = tokenize_query(query);
    if tokens.is_empty() {
        let mut v = items.to_vec();
        v.sort_by(&tiebreak);
        return v;
    }
    let q = tokens.join(" ");
    let mut m: Vec<(u8, &T)> = items.iter().filter_map(|it| match_tier(&primary(it), &secondary(it), &tokens, &q, &tokens[0]).map(|t| (t, it))).collect();
    m.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| tiebreak(a.1, b.1)));
    m.into_iter().map(|(_, t)| t.clone()).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Relative to its search folder.
    pub rel_path: String,
    /// Name without the extension.
    pub name: String,
    pub mtime_ms: u64,
    #[serde(skip)]
    pub name_lower: String,
    #[serde(skip)]
    pub dir_lower: String,
}

impl FileEntry {
    pub fn new(path: PathBuf, rel_path: String, mtime_ms: u64) -> Self {
        let base = rel_path.rsplit(['/', '\\']).next().unwrap_or(&rel_path).to_string();
        let lower = base.to_lowercase();
        let name = if lower.ends_with(".cmir") || lower.ends_with(".docx") { base[..base.len() - 5].to_string() } else { base };
        let dir = match rel_path.rfind(['/', '\\']) {
            Some(i) => rel_path[..i].to_lowercase(),
            None => String::new(),
        };
        FileEntry { name_lower: name.to_lowercase(), dir_lower: dir, path, rel_path, name, mtime_ms }
    }

    pub fn is_docx(&self) -> bool {
        self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    }
}

/// `searchFiles`: the name first, the folder second; ties by most recently
/// modified (or by name).
pub fn search_files(files: &[FileEntry], query: &str, alphabetical: bool) -> Vec<FileEntry> {
    rank(
        files,
        query,
        |f| f.name_lower.clone(),
        |f| f.dir_lower.clone(),
        |a, b| if alphabetical { a.name_lower.cmp(&b.name_lower) } else { b.mtime_ms.cmp(&a.mtime_ms) },
    )
}

pub fn is_at_or_under(path: &str, dir: &str) -> bool {
    let d = dir.trim_end_matches(['/', '\\']);
    if d.is_empty() {
        return false;
    }
    path == d || (path.len() > d.len() && path.starts_with(d) && matches!(path.as_bytes()[d.len()], b'/' | b'\\'))
}

/// The section a path falls in for Search Everything's file results:
/// 2 highest, 1 preferred, 0 normal. The deepest matching folder across both
/// lists wins, so a preferred subfolder of a highest folder is just preferred.
pub fn folder_priority(path: &str, highest: &[String], preferred: &[String]) -> u8 {
    let (mut level, mut best) = (0u8, -1i64);
    for (dirs, lvl) in [(highest, 2u8), (preferred, 1u8)] {
        for d in dirs {
            let len = d.trim_end_matches(['/', '\\']).len() as i64;
            if len > best && is_at_or_under(path, d) {
                level = lvl;
                best = len;
            }
        }
    }
    level
}

/// `searchFilesByPriority`: highest-priority matches first, then the rest;
/// within each, by match tier, preferred before normal inside a tier, then
/// the tiebreak. An empty query lists highest, preferred, normal.
pub fn search_files_by_priority(files: &[FileEntry], query: &str, alphabetical: bool, highest: &[String], preferred: &[String]) -> Vec<FileEntry> {
    if highest.is_empty() && preferred.is_empty() {
        return search_files(files, query, alphabetical);
    }
    let tokens = tokenize_query(query);
    let q = tokens.join(" ");
    let t0 = tokens.first().cloned().unwrap_or_default();
    let mut m: Vec<(u8, u8, &FileEntry)> = files
        .iter()
        .filter_map(|f| {
            let tier = if tokens.is_empty() { Some(0) } else { match_tier(&f.name_lower, &f.dir_lower, &tokens, &q, &t0) }?;
            Some((tier, folder_priority(&f.path.to_string_lossy(), highest, preferred), f))
        })
        .collect();
    let top = |l: u8| if l == 2 { 0 } else { 1 };
    m.sort_by(|a, b| {
        top(a.1)
            .cmp(&top(b.1))
            .then(a.0.cmp(&b.0))
            .then(b.1.cmp(&a.1))
            .then_with(|| if alphabetical { a.2.name_lower.cmp(&b.2.name_lower) } else { b.2.mtime_ms.cmp(&a.2.mtime_ms) })
    });
    m.into_iter().map(|(_, _, f)| f.clone()).collect()
}

/// `isPathExcluded`: under an exclusion, unless a search folder nested
/// deeper inside it holds the path.
pub fn is_path_excluded(path: &str, exclusions: &[String], roots: &[String]) -> bool {
    let by = exclusions.iter().filter(|e| is_at_or_under(path, e)).map(|e| e.trim_end_matches(['/', '\\']).len()).max();
    let Some(by) = by else { return false };
    !roots.iter().any(|r| is_at_or_under(path, r) && r.trim_end_matches(['/', '\\']).len() > by)
}

/// File search settings (Settings → Files → File search).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Scope {
    pub roots: Vec<String>,
    pub exclusions: Vec<String>,
    /// "both" (default), "cmir" or "docx".
    pub formats: String,
}

impl Scope {
    fn wants(&self, name: &str) -> bool {
        let l = name.to_lowercase();
        match self.formats.as_str() {
            "cmir" => l.ends_with(".cmir"),
            "docx" => l.ends_with(".docx"),
            _ => l.ends_with(".cmir") || l.ends_with(".docx"),
        }
    }
}

fn mtime_ms(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Walk the search folders for openable files (`scan`): `.cmir` / `.docx`,
/// not Word's `~$` lock files, minus exclusions; one entry per path.
pub fn list_files(scope: &Scope) -> Vec<FileEntry> {
    fn walk(root: &Path, cur: &Path, scope: &Scope, out: &mut Vec<FileEntry>, depth: usize) {
        if depth > 64 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(cur) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let full = e.path();
            if is_path_excluded(&full.to_string_lossy(), &scope.exclusions, &scope.roots) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk(root, &full, scope, out, depth + 1);
            } else if ft.is_file() && !name.starts_with("~$") && scope.wants(&name) {
                let Ok(md) = e.metadata() else { continue };
                let rel = full.strip_prefix(root).unwrap_or(&full).to_string_lossy().into_owned();
                out.push(FileEntry::new(full, rel, mtime_ms(&md)));
            }
        }
    }
    let mut out = Vec::new();
    for r in &scope.roots {
        let root = PathBuf::from(r);
        walk(&root, &root, scope, &mut out, 0);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    out
}

/// The taglines of one file: each card's tag and its cite text.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct TaglineRecord {
    pub tags: Vec<String>,
    pub cites: Vec<String>,
    /// Author surnames of each card, index-aligned with `tags` (empty in a
    /// record read before author search existed).
    #[serde(default)]
    pub authors: Vec<Vec<String>>,
    /// Every heading, in outline order.
    #[serde(default)]
    pub heads: Heads,
}

/// Every heading in a file (pocket, hat, block, tag, analytic): its level, its
/// text, and the ordinal of the card it heads (-1 when it heads no card).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Heads {
    pub l: Vec<u8>,
    pub t: Vec<String>,
    pub c: Vec<i32>,
}

/// A heading's text is kept to this many characters in the index.
pub const MAX_HEAD_CHARS: usize = 240;

/// `extractTaglines`: every card tag in order, with its cite
/// (`collectCiteText`: the cite-marked runs, joined across whitespace).
pub fn extract_taglines(doc: &Doc) -> TaglineRecord {
    let mut rec = TaglineRecord::default();
    for (i, p) in doc.paras.iter().enumerate() {
        let Some(level) = p.kind.outline_level() else { continue };
        let text = p.text().replace('\u{FFFC}', "").trim().to_string();
        if p.kind != Kind::Tag {
            rec.heads.l.push(level);
            rec.heads.t.push(text.chars().take(MAX_HEAD_CHARS).collect());
            rec.heads.c.push(-1);
            continue;
        }
        rec.heads.l.push(level);
        rec.heads.t.push(text.chars().take(MAX_HEAD_CHARS).collect());
        rec.heads.c.push(rec.tags.len() as i32);
        rec.tags.push(text);
        let mut out = String::new();
        let runs: Vec<_> = doc.paras[doc.card_range(i)].iter().flat_map(|q| q.runs.iter()).collect();
        for (k, r) in runs.iter().enumerate() {
            let is_cite = r.marks.evidence == Some(Evidence::Cite);
            if is_cite {
                out.push_str(&r.text);
            } else if !out.is_empty() && !r.text.is_empty() && r.text.trim().is_empty() && runs[k + 1..].iter().any(|x| x.marks.evidence == Some(Evidence::Cite)) {
                out.push_str(&r.text);
            }
        }
        rec.cites.push(out.trim().to_string());
        rec.authors.push(crate::authorsearch::authors_from_cite(out.trim()));
    }
    rec
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaglineRow {
    pub path: PathBuf,
    pub rel_path: String,
    pub name: String,
    pub mtime_ms: u64,
    /// Which card in the file (among its tags).
    pub ord: usize,
    pub text: String,
    pub cite: String,
    /// How many other files hold the same tagline and cite.
    pub also_in: usize,
}

/// One indexed file, with its lowercased fields (computed once).
#[derive(Clone, Debug)]
pub struct TaglineFile {
    pub file: FileEntry,
    pub record: TaglineRecord,
    lower: Vec<String>,
    cite_lower: Vec<String>,
}

impl TaglineFile {
    pub fn new(file: FileEntry, record: TaglineRecord) -> Self {
        let lower = record.tags.iter().map(|t| t.to_lowercase()).collect();
        let cite_lower = record.cites.iter().map(|t| t.to_lowercase()).collect();
        TaglineFile { file, record, lower, cite_lower }
    }
}

/// `searchTaglines`: every word in the tagline (the cite counts as the
/// weaker field); the same card in several files shows once, from the
/// newest, with a count of the rest. An empty query finds nothing.
pub fn search_taglines(files: &[TaglineFile], query: &str, limit: usize) -> (Vec<TaglineRow>, usize) {
    let tokens = tokenize_query(query);
    if tokens.is_empty() {
        return (Vec::new(), 0);
    }
    let q = tokens.join(" ");
    struct Hit<'a> {
        f: &'a TaglineFile,
        ord: usize,
        tier: u8,
        also: usize,
    }
    let mut best: HashMap<(String, String), Hit> = HashMap::new();
    for f in files {
        for (i, text) in f.lower.iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            let cite = &f.cite_lower[i];
            let Some(tier) = match_tier(text, cite, &tokens, &q, &tokens[0]) else { continue };
            let key = (text.clone(), cite.clone());
            match best.get_mut(&key) {
                None => {
                    best.insert(key, Hit { f, ord: i, tier, also: 0 });
                }
                Some(h) => {
                    h.also += 1;
                    if f.file.mtime_ms > h.f.file.mtime_ms {
                        h.f = f;
                        h.ord = i;
                    }
                }
            }
        }
    }
    let mut hits: Vec<Hit> = best.into_values().collect();
    hits.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then(b.f.file.mtime_ms.cmp(&a.f.file.mtime_ms))
            .then_with(|| a.f.file.name.to_lowercase().cmp(&b.f.file.name.to_lowercase()))
            .then(a.ord.cmp(&b.ord))
    });
    let total = hits.len();
    let rows = hits
        .into_iter()
        .take(limit)
        .map(|h| TaglineRow {
            path: h.f.file.path.clone(),
            rel_path: h.f.file.rel_path.clone(),
            name: h.f.file.name.clone(),
            mtime_ms: h.f.file.mtime_ms,
            ord: h.ord,
            text: h.f.record.tags[h.ord].clone(),
            cite: h.f.record.cites[h.ord].clone(),
            also_in: h.also,
        })
        .collect();
    (rows, total)
}

/// The `ord`-th card of `doc` (paragraph range), or the first card whose tag
/// reads `text` if the file changed since it was indexed (`findTaglineEntry`).
pub fn find_card(doc: &Doc, ord: usize, text: &str) -> Option<std::ops::Range<usize>> {
    let tags: Vec<usize> = doc.paras.iter().enumerate().filter(|(_, p)| p.kind == Kind::Tag).map(|(i, _)| i).collect();
    let same = |i: usize| doc.paras[i].text().replace('\u{FFFC}', "").trim() == text;
    let at = tags.get(ord).copied().filter(|&i| same(i)).or_else(|| tags.iter().copied().find(|&i| same(i)))?;
    Some(doc.card_range(at))
}

pub const MAX_TAGLINES: usize = 600_000;

/// The persisted tagline cache: per path, the modified time it was read at.
#[derive(Default, Serialize, Deserialize)]
pub struct TaglineCache {
    pub version: u32,
    pub files: HashMap<String, (u64, TaglineRecord)>,
}

impl TaglineCache {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<TaglineCache>(&b).ok()).filter(|c| c.version == 2).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Ok(b) = serde_json::to_vec(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

/// Files larger than this are skipped (a stray archive, not a document).
pub const MAX_FILE_BYTES: u64 = 150 * 1024 * 1024;

/// Read one file's taglines (`parseTaglines`).
pub fn parse_taglines(path: &Path) -> Option<TaglineRecord> {
    let md = std::fs::metadata(path).ok()?;
    if md.len() > MAX_FILE_BYTES {
        return Some(TaglineRecord::default());
    }
    let bytes = std::fs::read(path).ok()?;
    let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        crate::import_docx(&bytes).ok()?.0
    } else {
        crate::parse_native(&bytes).ok()?.doc
    };
    Some(extract_taglines(&doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    fn f(rel: &str, t: u64) -> FileEntry {
        FileEntry::new(PathBuf::from(format!("/r/{rel}")), rel.into(), t)
    }

    #[test]
    fn tiers_rank_like_the_ts() {
        let toks = tokenize_query("Warming");
        assert_eq!(match_tier("warming", "", &toks, "warming", "warming"), Some(0));
        assert_eq!(match_tier("warming da", "", &toks, "warming", "warming"), Some(1));
        assert_eq!(match_tier("neg warming", "", &toks, "warming", "warming"), Some(2));
        assert_eq!(match_tier("antiwarming", "", &toks, "warming", "warming"), Some(3));
        assert_eq!(match_tier("da", "neg/warming", &toks, "warming", "warming"), Some(4));
        assert_eq!(match_tier("da", "", &toks, "warming", "warming"), None);
    }

    #[test]
    fn files_rank_by_name_then_folder_then_recency() {
        let files = vec![f("Neg/Warming DA.docx", 1), f("Aff/1AC.docx", 5), f("Warming/Old.cmir", 9), f("Warming DA.cmir", 3)];
        let r: Vec<String> = search_files(&files, "warming", false).into_iter().map(|e| e.rel_path).collect();
        assert_eq!(r, ["Warming DA.cmir", "Neg/Warming DA.docx", "Warming/Old.cmir"]);
        let all: Vec<String> = search_files(&files, "", false).into_iter().map(|e| e.name).collect();
        assert_eq!(all[0], "Old");
        assert_eq!(f("Neg/Warming DA.docx", 1).name, "Warming DA");
    }

    #[test]
    fn exclusions_respect_deeper_roots() {
        let ex = vec!["/a/old".to_string()];
        assert!(is_path_excluded("/a/old/x.docx", &ex, &["/a".into()]));
        assert!(!is_path_excluded("/a/old/keep/x.docx", &ex, &["/a".into(), "/a/old/keep".into()]));
        assert!(!is_path_excluded("/a/older/x.docx", &ex, &["/a".into()]));
    }

    fn card(tag: &str, cite: &str) -> Vec<Para> {
        let c = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        // Cite runs, a whitespace-only gap (bridged) and plain text (left out),
        // as `collectCiteText` reads them.
        vec![Para::text_para(Kind::Tag, tag), Para::new(Kind::Normal, vec![Run::new(cite, c.clone()), Run::plain(" "), Run::new("24", c.clone()), Run::plain(" (Professor) "), Run::new("Nature", c)])]
    }

    #[test]
    fn taglines_dedupe_across_files_and_keep_the_newest() {
        let mut paras = card("Warming causes extinction", "Smith");
        paras.extend(card("Trade solves war", "Lee"));
        let rec = extract_taglines(&Doc::new(paras));
        assert_eq!(rec.tags, ["Warming causes extinction", "Trade solves war"]);
        assert_eq!(rec.cites, ["Smith 24Nature", "Lee 24Nature"]);
        // Author search's extras: each card's surnames, and every heading with its card.
        assert_eq!(rec.authors.len(), 2);
        assert_eq!((rec.heads.l.clone(), rec.heads.c.clone()), (vec![4, 4], vec![0, 1]));
        let files = vec![TaglineFile::new(f("old.docx", 1), rec.clone()), TaglineFile::new(f("new.docx", 7), rec)];
        let (rows, total) = search_taglines(&files, "extinction warming", 50);
        assert_eq!(total, 1);
        assert_eq!((rows[0].name.as_str(), rows[0].also_in, rows[0].ord), ("new", 1, 0));
        // The cite is the weaker field.
        assert_eq!(search_taglines(&files, "lee", 50).0[0].text, "Trade solves war");
        assert!(search_taglines(&files, "", 50).0.is_empty());
    }

    #[test]
    fn folder_priority_floats_matches_up_and_the_deepest_folder_wins() {
        let hi = vec!["/w/hot".to_string()];
        let pre = vec!["/w/hot/meh".to_string(), "/w/mid/".to_string()];
        assert_eq!(folder_priority("/w/hot/a.docx", &hi, &pre), 2);
        assert_eq!(folder_priority("/w/hot/meh/a.docx", &hi, &pre), 1);
        assert_eq!(folder_priority("/w/mid/a.docx", &hi, &pre), 1);
        assert_eq!(folder_priority("/w/other/a.docx", &hi, &pre), 0);
        assert_eq!(folder_priority("/w/hotel/a.docx", &hi, &pre), 0);
        let files: Vec<FileEntry> = [("/w/other/aff.docx", 9), ("/w/mid/aff.docx", 5), ("/w/hot/aff.docx", 1)].iter().map(|(p, t)| FileEntry::new(PathBuf::from(p), p.to_string(), *t)).collect();
        let got: Vec<String> = search_files_by_priority(&files, "aff", false, &hi, &pre).into_iter().map(|e| e.rel_path).collect();
        assert_eq!(got, ["/w/hot/aff.docx", "/w/mid/aff.docx", "/w/other/aff.docx"]);
        // No lists: the plain order (newest first).
        assert_eq!(search_files_by_priority(&files, "aff", false, &[], &[])[0].rel_path, "/w/other/aff.docx");
    }

    #[test]
    fn lists_files_in_scope() {
        let d = std::env::temp_dir().join(format!("cm-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for p in ["a.docx", "b.cmir", "~$a.docx", "c.txt", "old/d.docx", "sub/e.docx"] {
            let full = d.join(p);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"x").unwrap();
        }
        let scope = Scope { roots: vec![d.to_string_lossy().into()], exclusions: vec![d.join("old").to_string_lossy().into()], formats: String::new() };
        let mut names: Vec<String> = list_files(&scope).into_iter().map(|e| e.rel_path.replace('\\', "/")).collect();
        names.sort();
        assert_eq!(names, ["a.docx", "b.cmir", "sub/e.docx"]);
        let docx = Scope { formats: "docx".into(), ..scope };
        assert_eq!(list_files(&docx).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
