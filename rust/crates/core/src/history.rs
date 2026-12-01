//! Version history: ports of the desktop app's snapshot store
//! (`apps/desktop/src/doc-history.ts`) and the policy and per-version
//! digests of `src/editor/version-history.ts`.
//!
//! Layout: `{root}/{docId}/{unixMs}-{hash12}[-manual|-auto|-close].cmir`,
//! one complete `.cmir` per kept version, in the app's own data folder (not
//! beside the document, so a wedged sync folder can't stop it and shared
//! folders never get a history sidecar). The hash in the name dedups an
//! unchanged save without reading anything; writes are tmp + rename;
//! retention prunes by age, then oldest-first to the per-document cap, then
//! across all documents to the total cap, never removing a document's
//! newest version.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{Doc, Kind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    pub min_interval_ms: u64,
    pub retention_days: f64,
    pub max_doc_bytes: u64,
    pub max_total_bytes: u64,
}

/// "Keep version history" (Settings → Files).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Off,
    #[default]
    Standard,
    Extended,
    Custom,
}

const MB: u64 = 1024 * 1024;

/// `currentHistoryPolicy`. Custom takes Extended's cadence and retention
/// and the user's caps in MB (0 = uncapped).
pub fn policy(tier: Tier, custom_doc_mb: u64, custom_total_mb: u64) -> Option<Policy> {
    let standard = Policy { min_interval_ms: 5 * 60 * 1000, retention_days: 30.0, max_doc_bytes: 50 * MB, max_total_bytes: 500 * MB };
    let extended = Policy { min_interval_ms: 2 * 60 * 1000, retention_days: 90.0, max_doc_bytes: 200 * MB, max_total_bytes: 2048 * MB };
    let mb = |v: u64| if v == 0 { u64::MAX / 2 } else { v * MB };
    match tier {
        Tier::Off => None,
        Tier::Standard => Some(standard),
        Tier::Extended => Some(extended),
        Tier::Custom => Some(Policy { max_doc_bytes: mb(custom_doc_mb), max_total_bytes: mb(custom_total_mb), ..extended }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Manual,
    Auto,
    Close,
}

impl Trigger {
    fn tag(self) -> &'static str {
        match self {
            Trigger::Manual => "manual",
            Trigger::Auto => "auto",
            Trigger::Close => "close",
        }
    }

    /// The chip on a version row.
    pub fn label(self) -> &'static str {
        match self {
            Trigger::Manual => "Saved",
            Trigger::Auto => "Autosave",
            Trigger::Close => "On close",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The file name; pass back to [`read`].
    pub id: String,
    pub ts: u64,
    pub size: u64,
    pub trigger: Option<Trigger>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stored {
    Stored,
    Unchanged,
    BadDocId,
}

fn doc_id_ok(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn doc_dir(root: &Path, doc_id: &str) -> Option<PathBuf> {
    doc_id_ok(doc_id).then(|| root.join(doc_id))
}

/// `SNAPSHOT_RE`: `^(\d{10,16})-([0-9a-f]{12})(?:-(manual|auto|close))?\.cmir$`.
fn parse_name(name: &str) -> Option<(u64, String, Option<Trigger>)> {
    let stem = name.strip_suffix(".cmir")?;
    let mut parts = stem.splitn(3, '-');
    let ts = parts.next()?;
    let hash = parts.next()?;
    let trig = parts.next();
    if !(10..=16).contains(&ts.len()) || !ts.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if hash.len() != 12 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let trigger = match trig {
        None => None,
        Some("manual") => Some(Trigger::Manual),
        Some("auto") => Some(Trigger::Auto),
        Some("close") => Some(Trigger::Close),
        Some(_) => return None,
    };
    Some((ts.parse().ok()?, hash.to_string(), trigger))
}

/// Oldest first.
fn list_dir(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (ts, _, trigger) = parse_name(&name)?;
            let md = e.metadata().ok().filter(|m| m.is_file())?;
            Some(Entry { id: name, ts, size: md.len(), trigger })
        })
        .collect();
    out.sort_by(|a, b| a.ts.cmp(&b.ts).then(a.id.cmp(&b.id)));
    out
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Store one snapshot (dedup against the newest, then prune).
pub fn store(root: &Path, doc_id: &str, bytes: &[u8], policy: &Policy, trigger: Option<Trigger>) -> std::io::Result<Stored> {
    store_at(root, doc_id, bytes, policy, trigger, now_ms())
}

fn store_at(root: &Path, doc_id: &str, bytes: &[u8], policy: &Policy, trigger: Option<Trigger>, now: u64) -> std::io::Result<Stored> {
    let Some(dir) = doc_dir(root, doc_id) else { return Ok(Stored::BadDocId) };
    let hash = &sha256_hex(bytes)[..12];
    if let Some(newest) = list_dir(&dir).last() {
        if parse_name(&newest.id).is_some_and(|(_, h, _)| h == hash) {
            return Ok(Stored::Unchanged);
        }
    }
    std::fs::create_dir_all(&dir)?;
    let tag = trigger.map(|t| format!("-{}", t.tag())).unwrap_or_default();
    let fin = dir.join(format!("{now}-{hash}{tag}.cmir"));
    let tmp = dir.join(format!("{now}-{hash}{tag}.cmir.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &fin)?;
    prune_doc(&dir, policy, now);
    prune_global(root, policy);
    Ok(Stored::Stored)
}

fn prune_doc(dir: &Path, policy: &Policy, now: u64) {
    let entries = list_dir(dir);
    let Some(newest) = entries.last().map(|e| e.id.clone()) else { return };
    let cutoff = now as f64 - policy.retention_days * 24.0 * 3600.0 * 1000.0;
    let mut total: u64 = entries.iter().map(|e| e.size).sum();
    for e in &entries {
        if e.id == newest {
            continue;
        }
        let expired = (e.ts as f64) < cutoff;
        if !expired && total <= policy.max_doc_bytes {
            continue;
        }
        if std::fs::remove_file(dir.join(&e.id)).is_ok() {
            total -= e.size;
        }
    }
}

fn prune_global(root: &Path, policy: &Policy) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut all: Vec<(Entry, PathBuf, bool)> = Vec::new();
    for d in rd.flatten() {
        let name = d.file_name().to_string_lossy().into_owned();
        if !doc_id_ok(&name) {
            continue;
        }
        let dir = d.path();
        let entries = list_dir(&dir);
        if entries.is_empty() {
            let _ = std::fs::remove_dir(&dir);
            continue;
        }
        let newest = entries.last().unwrap().id.clone();
        for e in entries {
            let is_newest = e.id == newest;
            all.push((e, dir.clone(), is_newest));
        }
    }
    let mut total: u64 = all.iter().map(|(e, _, _)| e.size).sum();
    if total <= policy.max_total_bytes {
        return;
    }
    all.sort_by_key(|(e, _, _)| e.ts);
    for (e, dir, newest) in &all {
        if total <= policy.max_total_bytes {
            break;
        }
        if *newest {
            continue;
        }
        if std::fs::remove_file(dir.join(&e.id)).is_ok() {
            total -= e.size;
        }
    }
}

/// One document's versions, newest first.
pub fn list(root: &Path, doc_id: &str) -> Vec<Entry> {
    let Some(dir) = doc_dir(root, doc_id) else { return Vec::new() };
    let mut v = list_dir(&dir);
    v.reverse();
    v
}

/// One version's bytes (None for an unknown or pruned id).
pub fn read(root: &Path, doc_id: &str, id: &str) -> Option<Vec<u8>> {
    let dir = doc_dir(root, doc_id)?;
    parse_name(id)?;
    std::fs::read(dir.join(id)).ok()
}

/// (total bytes, snapshot count) across every document.
pub fn usage(root: &Path) -> (u64, usize) {
    let Ok(rd) = std::fs::read_dir(root) else { return (0, 0) };
    let (mut bytes, mut n) = (0, 0);
    for d in rd.flatten() {
        if !doc_id_ok(&d.file_name().to_string_lossy()) {
            continue;
        }
        for e in list_dir(&d.path()) {
            bytes += e.size;
            n += 1;
        }
    }
    (bytes, n)
}

/// Remove every snapshot ("Clear version history").
pub fn clear(root: &Path) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for d in rd.flatten() {
        if doc_id_ok(&d.file_name().to_string_lossy()) {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

// ── Per-version digests (rows that say what changed) ─────────────────

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub words: usize,
    pub cards: usize,
    /// Tag heading id → hash of the tag's text.
    pub sig: HashMap<String, String>,
}

/// djb2 over the UTF-16 text, base 36 (`textHash`).
fn text_hash(s: &str) -> String {
    let mut h: i32 = 5381;
    for u in s.encode_utf16() {
        h = (h << 5).wrapping_add(h).wrapping_add(u as i32);
    }
    let mut n = h as u32;
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(std::char::from_digit(n % 36, 36).unwrap());
        n /= 36;
    }
    out.iter().rev().collect()
}

/// `computeSnapshotStats`.
pub fn stats(doc: &Doc) -> Stats {
    let mut sig = HashMap::new();
    let mut cards = 0;
    for p in &doc.paras {
        if p.kind == Kind::Tag {
            cards += 1;
            if let Some(id) = p.id.as_deref().filter(|i| !i.is_empty()) {
                let t: String = p.text().chars().filter(|&c| c != '\u{FFFC}').collect();
                sig.insert(id.to_string(), text_hash(&t));
            }
        }
    }
    Stats { words: crate::readtime::CountTable::new(doc).whole().total(), cards, sig }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delta {
    pub added_cards: usize,
    pub removed_cards: usize,
    pub words_delta: i64,
}

/// What `next` (newer) has relative to `prev` (older).
pub fn diff_stats(next: &Stats, prev: &Stats) -> Delta {
    Delta {
        added_cards: next.sig.keys().filter(|k| !prev.sig.contains_key(*k)).count(),
        removed_cards: prev.sig.keys().filter(|k| !next.sig.contains_key(*k)).count(),
        words_delta: next.words as i64 - prev.words as i64,
    }
}

/// Cards in a version that the current document lacks.
pub fn cards_missing_from(snap: &Stats, reference: &Stats) -> usize {
    snap.sig.keys().filter(|k| !reference.sig.contains_key(*k)).count()
}

pub fn format_delta(d: &Delta) -> String {
    let pl = |n: usize| if n == 1 { "" } else { "s" };
    let mut parts = Vec::new();
    if d.added_cards > 0 {
        parts.push(format!("+{} card{}", d.added_cards, pl(d.added_cards)));
    }
    if d.removed_cards > 0 {
        parts.push(format!("\u{2212}{} card{}", d.removed_cards, pl(d.removed_cards)));
    }
    if d.words_delta != 0 {
        let sign = if d.words_delta > 0 { "+" } else { "\u{2212}" };
        parts.push(format!("{sign}{} words", crate::readtime::format_number(d.words_delta.unsigned_abs() as usize)));
    }
    if parts.is_empty() { "No content changes vs previous".into() } else { format!("{} vs previous", parts.join(" \u{00b7} ")) }
}

pub fn format_size(bytes: u64) -> String {
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{bytes} B")
    }
}

// ── SHA-256 (for the content hash in snapshot names) ─────────────────

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
        0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
        0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
        0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
        0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-hist-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    const P: Policy = Policy { min_interval_ms: 0, retention_days: 30.0, max_doc_bytes: 1000, max_total_bytes: 10_000 };

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = vec![b'a'; 1000];
        assert_eq!(sha256_hex(&long), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }

    #[test]
    fn stores_dedups_lists_and_reads() {
        let root = tmp("store");
        assert_eq!(store_at(&root, "doc1", b"v1", &P, Some(Trigger::Manual), 1_700_000_000_000).unwrap(), Stored::Stored);
        assert_eq!(store_at(&root, "doc1", b"v1", &P, Some(Trigger::Auto), 1_700_000_001_000).unwrap(), Stored::Unchanged);
        assert_eq!(store_at(&root, "doc1", b"v2", &P, Some(Trigger::Auto), 1_700_000_002_000).unwrap(), Stored::Stored);
        assert_eq!(store_at(&root, "../x", b"v", &P, None, 1_700_000_003_000).unwrap(), Stored::BadDocId);
        let l = list(&root, "doc1");
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].trigger, Some(Trigger::Auto));
        assert_eq!(l[0].ts, 1_700_000_002_000);
        assert_eq!(read(&root, "doc1", &l[1].id).unwrap(), b"v1");
        assert_eq!(read(&root, "doc1", "../../etc/passwd"), None);
        assert_eq!(usage(&root), (4, 2));
        clear(&root);
        assert_eq!(usage(&root), (0, 0));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn prunes_by_age_and_caps_but_keeps_the_newest() {
        let root = tmp("prune");
        let day = 24 * 3600 * 1000u64;
        let t0 = 1_700_000_000_000u64;
        store_at(&root, "a", &[1; 400], &P, None, t0).unwrap();
        store_at(&root, "a", &[2; 400], &P, None, t0 + 40 * day).unwrap(); // the first expires
        assert_eq!(list(&root, "a").len(), 1);
        store_at(&root, "a", &[3; 400], &P, None, t0 + 41 * day).unwrap();
        store_at(&root, "a", &[4; 400], &P, None, t0 + 42 * day).unwrap(); // 1200 > 1000: oldest goes
        let l = list(&root, "a");
        assert_eq!(l.len(), 2);
        // A version bigger than the cap is still kept, alone.
        store_at(&root, "a", &[5; 5000], &P, None, t0 + 43 * day).unwrap();
        assert_eq!(list(&root, "a").len(), 1);
        // Global cap across documents: older docs' versions go first, newest kept.
        let g = Policy { max_doc_bytes: 100_000, max_total_bytes: 1500, ..P };
        let root2 = tmp("global");
        store_at(&root2, "x", &[1; 600], &g, None, t0).unwrap();
        store_at(&root2, "x", &[2; 600], &g, None, t0 + 1).unwrap();
        store_at(&root2, "y", &[3; 600], &g, None, t0 + 2).unwrap();
        assert_eq!((list(&root2, "x").len(), list(&root2, "y").len()), (1, 1));
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn digests_count_cards_and_deltas() {
        let tag = |id: &str, t: &str| {
            let mut p = Para::new(Kind::Tag, vec![Run::new(t, Marks::default())]);
            p.id = Some(id.into());
            p
        };
        let a = Doc::new(vec![tag("t1", "One"), tag("t2", "Two")]);
        let b = Doc::new(vec![tag("t1", "One"), tag("t3", "Three"), tag("t4", "Four")]);
        let (sa, sb) = (stats(&a), stats(&b));
        assert_eq!(sb.cards, 3);
        let d = diff_stats(&sb, &sa);
        assert_eq!((d.added_cards, d.removed_cards), (2, 1));
        assert_eq!(cards_missing_from(&sa, &sb), 1);
        assert_eq!(format_delta(&Delta { added_cards: 2, removed_cards: 1, words_delta: -1200 }), "+2 cards · −1 card · −1,200 words vs previous");
        assert_eq!(format_delta(&Delta { added_cards: 0, removed_cards: 0, words_delta: 0 }), "No content changes vs previous");
        assert_eq!(text_hash("abc"), "3772q3"); // as the TS computes it
        assert_eq!(text_hash("Warming — tipping ✓"), "10qggyk");
    }

    #[test]
    fn tiers() {
        assert!(policy(Tier::Off, 0, 0).is_none());
        assert_eq!(policy(Tier::Standard, 0, 0).unwrap().max_doc_bytes, 50 * MB);
        let c = policy(Tier::Custom, 10, 0).unwrap();
        assert_eq!((c.max_doc_bytes, c.retention_days), (10 * MB, 90.0));
        assert!(c.max_total_bytes > 1 << 60);
    }
}
