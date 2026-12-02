//! Saved co-editing sessions (`collab-persist.ts`, `collab-store.ts`,
//! `rejoin-picker.ts`). While a session is live its worker keeps a record
//! on disk: the room, key and codes, and the Loro document including edits
//! the relay hasn't confirmed yet. Closing a tab with "Keep session", or
//! quitting, leaves the record; rejoining resumes from it and sends the
//! offline edits. Leaving or ending deletes it; a left session is
//! remembered for a week so it can be rejoined while it still runs.

use std::path::PathBuf;

use base64::Engine;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionRecord {
    pub room: String,
    /// The room key, base64url.
    pub key: String,
    pub share_code: String,
    pub join_link: String,
    pub host: bool,
    pub spectator: bool,
    /// The credential the session used when it isn't the settings token
    /// (a spectator's view pass, a guest pass); None = the settings token.
    pub pass: Option<String>,
    pub view_pass: Option<String>,
    pub title: String,
    /// The relay seq the document is caught up to.
    pub seq: u64,
    /// What the relay has confirmed: an encoded version vector, base64.
    pub posted_vv: String,
    /// Unix ms.
    pub saved_at: u64,
}

impl SessionRecord {
    pub fn key_bytes(&self) -> Option<[u8; 32]> {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&self.key).ok()?.try_into().ok()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LeftSession {
    pub share_code: String,
    pub join_link: String,
    pub title: String,
    pub host: bool,
    /// Unix ms.
    pub left_at: u64,
}

pub const LEFT_KEEP_MS: u64 = 7 * 24 * 3600 * 1000;

fn dir() -> Option<PathBuf> {
    // Tests point this elsewhere.
    if let Some(d) = std::env::var_os("CARDMIRROR_SESSIONS_DIR") {
        return Some(PathBuf::from(d));
    }
    eframe::storage_dir("CardMirror").map(|d| d.join("sessions"))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn safe(room: &str) -> bool {
    !room.is_empty() && room.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Write a record and its document (temp file + rename, document first).
pub fn save(rec: &SessionRecord, snapshot: &[u8]) -> std::io::Result<()> {
    let Some(d) = dir() else { return Ok(()) };
    if !safe(&rec.room) {
        return Ok(());
    }
    std::fs::create_dir_all(&d)?;
    let write = |name: String, bytes: &[u8]| -> std::io::Result<()> {
        let tmp = d.join(format!("{name}.tmp"));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, d.join(name))
    };
    write(format!("{}.loro", rec.room), snapshot)?;
    write(format!("{}.json", rec.room), serde_json::to_string_pretty(rec).unwrap_or_default().as_bytes())
}

pub fn delete(room: &str) {
    if let (Some(d), true) = (dir(), safe(room)) {
        let _ = std::fs::remove_file(d.join(format!("{room}.json")));
        let _ = std::fs::remove_file(d.join(format!("{room}.loro")));
    }
}

/// Saved sessions, newest first.
pub fn list() -> Vec<SessionRecord> {
    let Some(d) = dir() else { return Vec::new() };
    let mut out: Vec<SessionRecord> = std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json") && e.file_name() != "left.json")
        .filter_map(|e| serde_json::from_slice::<SessionRecord>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|r| safe(&r.room))
        .collect();
    out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
    out
}

pub fn snapshot(room: &str) -> Option<Vec<u8>> {
    safe(room).then(|| std::fs::read(dir()?.join(format!("{room}.loro"))).ok()).flatten()
}

/// Sessions left in the last week, newest first.
pub fn left() -> Vec<LeftSession> {
    let all: Vec<LeftSession> = dir().and_then(|d| std::fs::read(d.join("left.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let now = now_ms();
    let mut v: Vec<LeftSession> = all.into_iter().filter(|l| now.saturating_sub(l.left_at) < LEFT_KEEP_MS).collect();
    v.sort_by(|a, b| b.left_at.cmp(&a.left_at));
    v
}

pub fn save_left(v: &[LeftSession]) {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(d.join("left.json"), serde_json::to_string_pretty(v).unwrap_or_default());
    }
}

pub fn remember_left(l: LeftSession) {
    let mut v = left();
    v.retain(|x| x.share_code != l.share_code);
    v.insert(0, l);
    save_left(&v);
}

pub fn forget_left(code: &str) {
    let mut v = left();
    v.retain(|x| x.share_code != code);
    save_left(&v);
}
