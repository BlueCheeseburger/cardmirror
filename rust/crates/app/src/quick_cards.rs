//! Quick Cards: a persistent library of reusable snippets
//! (`src/editor/quick-cards-store.ts`, `quick-cards-match.ts`).
//!
//! The library is the Electron app's own `quick-cards.json` in its user
//! data folder (`{version: 1, cards: [...]}`, content as ProseMirror slice
//! JSON), so both apps share one library. Fields this app doesn't use
//! (a card's file link, for one) are kept as-is when it writes.

use std::path::PathBuf;
use std::time::SystemTime;

use cardmirror_core::native::{paras_from_slice_json, slice_json};
use cardmirror_core::Para;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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

fn snippet(text: &str, token: &str) -> String {
    const R: usize = 18;
    let chars: Vec<char> = text.chars().collect();
    let tl: Vec<char> = token.chars().collect();
    let Some(i) = (0..chars.len().saturating_sub(tl.len() - 1)).find(|&i| chars[i..].starts_with(&tl)) else {
        return String::new();
    };
    let start = i.saturating_sub(R);
    let end = (i + tl.len() + R).min(chars.len());
    let mut s: String = chars[start..end].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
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
    path: Option<PathBuf>,
    stamp: Option<SystemTime>,
    pub error: Option<String>,
}

impl Store {
    pub fn load() -> Self {
        let mut s = Store { path: library_path(), ..Default::default() };
        s.reload();
        s
    }

    /// Re-read the file if another app (or window) changed it.
    pub fn refresh(&mut self) {
        let m = self.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        if m != self.stamp {
            self.reload();
        }
    }

    fn reload(&mut self) {
        let Some(p) = &self.path else { return };
        self.stamp = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
        match std::fs::read_to_string(p) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(v) => {
                    self.cards = v
                        .get("cards")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(|c| serde_json::from_value(c.clone()).ok()).collect())
                        .unwrap_or_default();
                    self.error = None;
                }
                Err(e) => self.error = Some(format!("quick-cards.json is damaged: {e}")),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.cards.clear(),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Apply a change and write the library back (atomically).
    pub fn update(&mut self, f: impl FnOnce(&mut Vec<QuickCard>)) {
        self.refresh();
        f(&mut self.cards);
        let Some(p) = &self.path else { return };
        let body = serde_json::json!({ "version": 1, "cards": self.cards }).to_string();
        let res = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| crate::persist::write_atomic(p, body.as_bytes()));
        match res {
            Ok(()) => {
                self.stamp = std::fs::metadata(p).ok().and_then(|m| m.modified().ok());
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Couldn't save quick cards: {e}")),
        }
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

/// The Electron app's userData folder + quick-cards.json.
pub fn library_path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("CardMirror").join("quick-cards.json"))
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
