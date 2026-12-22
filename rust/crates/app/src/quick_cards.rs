//! Quick Cards: a persistent library of reusable snippets
//! (`src/editor/quick-cards-store.ts`, `quick-cards-match.ts`).
//!
//! The library is the Electron app's own `quick-cards.json` in its user
//! data folder (`{version: 1, cards: [...]}`, content as ProseMirror slice
//! JSON), so both apps share one library. Fields this app doesn't use
//! (a card's file link, for one) are kept as-is when it writes.

use std::time::SystemTime;

use cardmirror_core::native::{paras_from_slice_json, slice_json};
use cardmirror_core::Para;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::shared::Library;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCard {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub content_json: Value,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default)]
    pub name_lower: String,
    #[serde(default)]
    pub tags_lower: Vec<String>,
    #[serde(default)]
    pub text_lower: String,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub created_at: f64,
    #[serde(default)]
    pub updated_at: f64,
    /// Anything else on the record (e.g. `link`), written back untouched.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl QuickCard {
    pub fn new(name: &str, tags: Vec<String>, paras: &[Para], source_name: &str, note: &str) -> Self {
        let now = now_ms();
        let mut c = QuickCard {
            id: cardmirror_core::new_heading_id(),
            name: name.trim().to_string(),
            tags,
            content_json: slice_json(paras),
            note: note.trim_end().chars().take(4000).collect(),
            name_lower: String::new(),
            tags_lower: Vec::new(),
            text_lower: String::new(),
            source_name: source_name.to_string(),
            created_at: now,
            updated_at: now,
            extra: Map::new(),
        };
        c.reindex();
        c
    }

    /// Rebuild the denormalized search keys.
    pub fn reindex(&mut self) {
        self.name_lower = self.name.to_lowercase();
        self.tags_lower = self.tags.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect();
        self.text_lower = self.paras().iter().map(|p| p.text()).collect::<Vec<_>>().join("\n").to_lowercase();
    }

    pub fn paras(&self) -> Vec<Para> {
        paras_from_slice_json(&self.content_json)
    }

    /// A card from a file: inserts what's under a header in that file.
    /// This app inserts its last stored copy.
    pub fn link_file(&self) -> Option<String> {
        self.extra.get("link").and_then(|l| l.get("fileName")).and_then(Value::as_str).map(str::to_string)
    }
}

pub struct SearchResult {
    pub index: usize,
    pub matched_name: bool,
    pub snippet: Option<String>,
}

/// `isInScope`: no active tags = everything; untagged cards always match.
pub fn in_scope(c: &QuickCard, active: &[String]) -> bool {
    active.is_empty() || c.tags_lower.is_empty() || c.tags_lower.iter().any(|t| active.contains(t))
}

/// `searchQuickCards`: multi-token AND substring match, name tier first
/// (earliest first-token position, then newest), then content tier with a
/// snippet. Empty query lists everything newest first.
pub fn search(cards: &[QuickCard], query: &str, active: &[String]) -> Vec<SearchResult> {
    let scoped: Vec<usize> = (0..cards.len()).filter(|&i| in_scope(&cards[i], active)).collect();
    let q = query.to_lowercase();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.is_empty() {
        let mut v = scoped;
        v.sort_by(|&a, &b| cards[b].updated_at.total_cmp(&cards[a].updated_at));
        return v.into_iter().map(|index| SearchResult { index, matched_name: true, snippet: None }).collect();
    }
    let (mut names, mut content) = (Vec::new(), Vec::new());
    for i in scoped {
        let c = &cards[i];
        if tokens.iter().all(|t| c.name_lower.contains(t)) {
            names.push(i);
        } else if tokens.iter().all(|t| c.text_lower.contains(t)) {
            content.push(i);
        }
    }
    let t0 = tokens[0];
    names.sort_by(|&a, &b| {
        let pa = cards[a].name_lower.find(t0).unwrap_or(usize::MAX);
        let pb = cards[b].name_lower.find(t0).unwrap_or(usize::MAX);
        pa.cmp(&pb).then(cards[b].updated_at.total_cmp(&cards[a].updated_at))
    });
    content.sort_by(|&a, &b| cards[b].updated_at.total_cmp(&cards[a].updated_at));
    let mut out: Vec<SearchResult> = names.into_iter().map(|index| SearchResult { index, matched_name: true, snippet: None }).collect();
    out.extend(content.into_iter().map(|index| SearchResult { index, matched_name: false, snippet: Some(snippet(&cards[index].text_lower, t0)) }));
    out
}

/// The words around a match, for a row that wouldn't otherwise show why.
pub fn around(text: &str, q: &str) -> String {
    // Letter by letter, so the lowered text lines up with the one shown.
    let flat: String = text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    cut(text, &flat, q)
}

/// An export's cards as new ones (an import never overwrites), and how many
/// records couldn't be read. None = not an export.
pub fn from_export(v: &Value) -> Option<(Vec<QuickCard>, usize)> {
    let list = v.as_array().or_else(|| v.get("cards")?.as_array())?;
    let (mut out, mut bad) = (Vec::new(), 0);
    for r in list {
        let (Some(name), Some(content)) = (r["name"].as_str(), r.get("contentJson")) else { continue };
        let paras = paras_from_slice_json(content);
        if paras.is_empty() {
            bad += 1;
            continue;
        }
        let tags = r["tags"].as_array().map(|t| t.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let mut c = QuickCard::new(name, tags, &paras, r["sourceName"].as_str().unwrap_or(""), r["note"].as_str().unwrap_or(""));
        c.content_json = content.clone();
        out.push(c);
    }
    Some((out, bad))
}

fn snippet(text: &str, token: &str) -> String {
    cut(text, text, token)
}

/// The same piece of `shown` as the match's in `text` (equally long).
fn cut(shown: &str, text: &str, token: &str) -> String {
    const R: usize = 18;
    let chars: Vec<char> = text.chars().collect();
    let shown: Vec<char> = shown.chars().collect();
    let tl: Vec<char> = token.chars().collect();
    let Some(i) = (0..chars.len().saturating_sub(tl.len() - 1)).find(|&i| chars[i..].starts_with(&tl)) else {
        return String::new();
    };
    let start = i.saturating_sub(R);
    let end = (i + tl.len() + R).min(chars.len());
    let mut s: String = shown[start..end].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// Distinct tags (display casing from first use), sorted.
pub fn distinct_tags(cards: &[QuickCard]) -> Vec<String> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for c in cards {
        for t in &c.tags {
            let n = t.trim().to_lowercase();
            if !n.is_empty() && !seen.iter().any(|(k, _)| *k == n) {
                seen.push((n, t.trim().to_string()));
            }
        }
    }
    seen.sort_by(|a, b| a.0.cmp(&b.0));
    seen.into_iter().map(|(_, d)| d).collect()
}

pub fn parse_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

#[derive(Default)]
pub struct Store {
    pub cards: Vec<QuickCard>,
    lib: Option<Library>,
    pub error: Option<String>,
}

impl Store {
    pub fn load() -> Self {
        let mut s = Store { lib: Library::shared("quick-cards.json"), ..Default::default() };
        s.refresh();
        s
    }

    /// Re-read the file if another app (or window) changed it.
    pub fn refresh(&mut self) {
        let Some(l) = &mut self.lib else { return };
        if l.refresh() {
            self.cards = l.view().get("cards").and_then(Value::as_array).map(|a| a.iter().filter_map(|c| serde_json::from_value(c.clone()).ok()).collect()).unwrap_or_default();
        }
        self.error.clone_from(&l.error);
    }

    /// Cards changed here are waiting for the Electron app to close.
    pub fn waiting(&self) -> bool {
        self.lib.as_ref().is_some_and(Library::waiting)
    }

    /// Apply a change and save it to the library.
    pub fn update(&mut self, f: impl FnOnce(&mut Vec<QuickCard>)) {
        self.refresh();
        let json = |c: &[QuickCard]| serde_json::json!({ "version": 1, "cards": c });
        let before = json(&self.cards);
        f(&mut self.cards);
        let Some(l) = &mut self.lib else { return };
        l.change(&before, &json(&self.cards));
        self.error.clone_from(&l.error);
    }

    /// A name may repeat only with a different set of tags.
    pub fn is_duplicate(&self, name: &str, tags: &[String], except: Option<&str>) -> bool {
        let key = |t: &[String]| {
            let mut v: Vec<String> = t.iter().map(|x| x.trim().to_lowercase()).collect();
            v.sort();
            v.dedup();
            v
        };
        let k = key(tags);
        let n = name.trim().to_lowercase();
        self.cards.iter().any(|c| Some(c.id.as_str()) != except && c.name_lower == n && key(&c.tags) == k)
    }
}

// ---------------------------------------------------------------------------
// Quick cards from a file (`quick-card-link.ts`)
// ---------------------------------------------------------------------------

/// Where a quick card from a file gets its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub path: String,
    pub file_name: String,
    /// The header's stable id (.cmir; a raw Word file's change on every read).
    pub heading_id: String,
    pub heading_text: String,
    /// pocket / hat / block / tag / analytic.
    pub heading_type: String,
    /// The file as `content_json` last read it: `(mtimeMs, size, readAt)`.
    pub stamp: Option<(f64, f64, f64)>,
}

pub fn kind_name(k: cardmirror_core::Kind) -> &'static str {
    use cardmirror_core::Kind::*;
    match k {
        Pocket => "pocket",
        Hat => "hat",
        Block => "block",
        Tag => "tag",
        Analytic => "analytic",
        Undertag => "undertag",
        Normal => "normal",
        Raw => "raw",
    }
}

impl QuickCard {
    pub fn link(&self) -> Option<Link> {
        let l = self.extra.get("link")?;
        let s = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let stamp = l.get("fileStamp").and_then(|f| Some((f.get("mtimeMs")?.as_f64()?, f.get("size")?.as_f64()?, f.get("readAt")?.as_f64()?)));
        Some(Link { path: s("path"), file_name: s("fileName"), heading_id: s("headingId"), heading_text: s("headingText"), heading_type: s("headingType"), stamp })
    }

    pub fn set_link(&mut self, l: &Link) {
        let mut v = serde_json::json!({
            "path": l.path, "fileName": l.file_name, "headingId": l.heading_id,
            "headingText": l.heading_text, "headingType": l.heading_type,
        });
        if let Some((m, s, r)) = l.stamp {
            v["fileStamp"] = serde_json::json!({ "mtimeMs": m, "size": s, "readAt": r });
        }
        self.extra.insert("link".into(), v);
    }
}

/// The header a link points at: by id, else by text and kind, else by text.
pub fn find_linked_heading(doc: &cardmirror_core::Doc, l: &Link) -> Option<usize> {
    let heads: Vec<usize> = (0..doc.paras.len()).filter(|&i| doc.paras[i].kind.is_heading()).collect();
    let wanted = l.heading_text.trim();
    let text = |i: usize| doc.paras[i].text();
    (!l.heading_id.is_empty())
        .then(|| heads.iter().copied().find(|&i| doc.paras[i].id.as_deref() == Some(l.heading_id.as_str())))
        .flatten()
        .or_else(|| heads.iter().copied().find(|&i| kind_name(doc.paras[i].kind) == l.heading_type && text(i).trim() == wanted))
        .or_else(|| heads.iter().copied().find(|&i| text(i).trim() == wanted))
}

/// The header with its section, as a quick card holds it (live views in it
/// are copies: they point into the other file).
pub fn section_with_heading(doc: &cardmirror_core::Doc, h: usize) -> Vec<Para> {
    doc.paras[doc.section_range(h)].iter().cloned().map(|mut p| {
        p.zone = None;
        p
    }).collect()
}

/// A read made within this long of the file's own last edit is not trusted
/// as a cache (a second edit in the same clock tick would share its time).
pub const RACY_WINDOW_MS: f64 = 2000.0;

pub fn stored_copy_is_current(l: &Link, mtime: f64, size: f64) -> bool {
    match l.stamp {
        Some((m, s, r)) => m == mtime && s == size && r - m >= RACY_WINDOW_MS,
        None => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    FileMissing,
    Unreadable,
    HeadingMissing,
}

impl Problem {
    pub fn message(&self, l: &Link) -> String {
        match self {
            Problem::FileMissing => format!("\u{201c}{}\u{201d} is no longer at its location.", l.file_name),
            Problem::Unreadable => format!("\u{201c}{}\u{201d} could not be read.", l.file_name),
            Problem::HeadingMissing => format!("\u{201c}{}\u{201d} is no longer in \u{201c}{}\u{201d}.", l.heading_text, l.file_name),
        }
    }
}

pub struct Resolved {
    pub paras: Vec<Para>,
    /// Came from the file (or its still-current copy), not a fallback.
    pub live: bool,
    pub problem: Option<Problem>,
    /// The card with its copy brought up to date, to be saved.
    pub refreshed: Option<QuickCard>,
}

/// A linked card's source file: its document, where each paragraph came from
/// (Word only) and its bytes.
pub fn read_doc_file(p: &std::path::Path) -> Result<(cardmirror_core::Doc, Vec<(usize, u32)>, Vec<u8>), String> {
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx")) {
        let (doc, rep) = cardmirror_core::docx_import::import_docx(&bytes).map_err(|e| e.to_string())?;
        return Ok((doc, rep.src_paras, bytes));
    }
    let doc = cardmirror_core::native::parse_native(&bytes).map_err(|e| e.to_string())?.doc;
    Ok((doc, Vec::new(), bytes))
}

/// What a quick card inserts. An ordinary card: its own content. A card from
/// a file: the header's section as the file has it NOW, from the stored copy
/// while the file's time and size are unchanged, else read from the file; the
/// last copy, with the reason, when the file or header can't be found.
pub fn resolve(card: &QuickCard) -> Resolved {
    let copy = card.paras();
    let Some(link) = card.link() else { return Resolved { paras: copy, live: false, problem: None, refreshed: None } };
    let fallback = |problem| Resolved { paras: copy.clone(), live: false, problem: Some(problem), refreshed: None };
    let Ok(meta) = std::fs::metadata(&link.path) else { return fallback(Problem::FileMissing) };
    let mtime = meta.modified().ok().and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64);
    let size = meta.len() as f64;
    if stored_copy_is_current(&link, mtime, size) && !copy.is_empty() {
        return Resolved { paras: copy, live: true, problem: None, refreshed: None };
    }
    let read_at = now_ms();
    let Ok((doc, _, _)) = read_doc_file(std::path::Path::new(&link.path)) else { return fallback(Problem::Unreadable) };
    let Some(h) = find_linked_heading(&doc, &link) else { return fallback(Problem::HeadingMissing) };
    let paras = section_with_heading(&doc, h);
    let mut refreshed = card.clone();
    refreshed.content_json = slice_json(&paras);
    refreshed.reindex();
    let mut nl = link.clone();
    // Follow the header: its id (stable from now on) and its current text.
    if let Some(id) = doc.paras[h].id.clone() {
        nl.heading_id = id;
    }
    nl.heading_text = doc.paras[h].text().trim().to_string();
    nl.heading_type = kind_name(doc.paras[h].kind).to_string();
    nl.stamp = Some((mtime, size, read_at));
    refreshed.set_link(&nl);
    Resolved { paras, live: true, problem: None, refreshed: Some(refreshed) }
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cardmirror_core::Kind;

    fn card(name: &str, tags: &[&str], text: &str, t: f64) -> QuickCard {
        let mut c = QuickCard::new(name, tags.iter().map(|s| s.to_string()).collect(), &[Para::text_para(Kind::Normal, text)], "", "");
        c.updated_at = t;
        c
    }

    #[test]
    fn search_ranks_like_the_ts_matcher() {
        let cards = vec![
            card("Warming bad", &["aff"], "extinction soon", 1.0),
            card("Bad warming impacts", &[], "x", 2.0),
            card("Econ", &["neg"], "warming helps growth", 3.0),
            card("Other", &["neg"], "nothing", 4.0),
        ];
        let r = search(&cards, "warming", &[]);
        let names: Vec<&str> = r.iter().map(|x| cards[x.index].name.as_str()).collect();
        assert_eq!(names, vec!["Warming bad", "Bad warming impacts", "Econ"]);
        assert!(r[2].snippet.as_deref().unwrap().contains("warming"));
        // Tag scope: untagged cards always stay in.
        let r = search(&cards, "", &["aff".into()]);
        let names: Vec<&str> = r.iter().map(|x| cards[x.index].name.as_str()).collect();
        assert_eq!(names, vec!["Bad warming impacts", "Warming bad"]);
    }

    #[test]
    fn records_keep_unknown_fields() {
        let v = serde_json::json!({"id":"1","name":"N","tags":[],"contentJson":{"content":[]},"link":{"path":"/x.cmir","fileName":"x.cmir"},"createdAt":1,"updatedAt":2});
        let c: QuickCard = serde_json::from_value(v).unwrap();
        assert_eq!(c.link_file().as_deref(), Some("x.cmir"));
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back["link"]["path"], "/x.cmir");
        assert_eq!(back["contentJson"], serde_json::json!({"content":[]}));
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;
    use cardmirror_core::{Doc, Kind};

    fn write_src(dir: &std::path::Path, body: &str) -> (std::path::PathBuf, String) {
        let mut d = Doc::new(vec![Para::text_para(Kind::Pocket, "Top"), Para::text_para(Kind::Block, "Blk"), Para::text_para(Kind::Normal, body)]);
        let id = d.paras[1].id.clone().unwrap();
        d.ensure_nonempty();
        let p = dir.join("src.cmir");
        std::fs::write(&p, cardmirror_core::native::serialize_native(&d, "t")).unwrap();
        (p, id)
    }

    #[test]
    fn a_linked_card_follows_its_header_and_falls_back_when_it_is_gone() {
        let dir = std::env::temp_dir().join(format!("cm-qclink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (path, id) = write_src(&dir, "first version");
        let mut card = QuickCard::new("Blk card", vec![], &[Para::text_para(Kind::Normal, "stale copy")], "", "");
        let link = Link { path: path.to_string_lossy().into(), file_name: "src.cmir".into(), heading_id: id, heading_text: "Blk".into(), heading_type: "block".into(), stamp: None };
        card.set_link(&link);
        // No stamp: the file is read, and the card comes back refreshed with the header.
        let r = resolve(&card);
        assert!(r.live && r.problem.is_none());
        assert_eq!(r.paras.iter().map(|p| p.text()).collect::<Vec<_>>(), ["Blk", "first version"]);
        let fresh = r.refreshed.unwrap();
        assert!(fresh.link().unwrap().stamp.is_some());
        // The header is found by text when its id no longer matches.
        let mut by_text = fresh.clone();
        let mut l = by_text.link().unwrap();
        l.heading_id = "gone".into();
        by_text.set_link(&l);
        assert!(find_linked_heading(&cardmirror_core::native::parse_native(&std::fs::read(&path).unwrap()).unwrap().doc, &l).is_some());
        // A copy read within the racy window of the file's own edit is not trusted.
        let (m, s, _) = fresh.link().unwrap().stamp.unwrap();
        let mut l2 = fresh.link().unwrap();
        l2.stamp = Some((m, s, m + 100.0));
        assert!(!stored_copy_is_current(&l2, m, s));
        l2.stamp = Some((m, s, m + 5000.0));
        assert!(stored_copy_is_current(&l2, m, s));
        assert!(!stored_copy_is_current(&l2, m + 1.0, s));
        // A missing file: the stored copy, with the reason.
        std::fs::remove_file(&path).unwrap();
        let r = resolve(&fresh);
        assert_eq!(r.problem, Some(Problem::FileMissing));
        assert!(!r.live && !r.paras.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_search_shows_the_match_as_written() {
        assert_eq!(around("Warming is Real, says Jones 23 today", "jones"), "…ing is Real, says Jones 23 today");
        assert_eq!(around("nothing here", "jones"), "");
    }
}
