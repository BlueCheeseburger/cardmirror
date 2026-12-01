//! Files that change on disk while open (`src/editor/disk-conflict.ts`,
//! `apps/desktop/src/disk-watch.ts`, `doc-writes.ts`).
//!
//! Each open file has a baseline: its size, modified time and a content
//! hash, taken when it was read and refreshed by this app's own writes. A
//! stat-only poll (every 4 s) notices a different size or time. A save onto
//! a file that differs from its baseline (by content, so a sync client
//! touching the time doesn't count) never overwrites it: the document is
//! written beside it as a conflicted copy, named the way Dropbox names its
//! own, and the tab moves to the copy. A document with no unsaved edits
//! simply takes the new version (Settings → Files → Show changes saved by
//! someone else). A file that was moved or deleted is never recreated at
//! its old path.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How often open files are stat-ed, and how long a change settles before
/// a clean document takes it (a sync client may still be writing).
pub const POLL_SECS: f64 = 4.0;
pub const SETTLE_SECS: f64 = 1.5;
pub const RETRY_SECS: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Baseline {
    pub len: u64,
    pub mtime: Option<SystemTime>,
    pub hash: String,
}

/// (size, modified time) of a file, or None when it's gone.
pub fn stat(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    let m = std::fs::metadata(path).ok()?;
    m.is_file().then(|| (m.len(), m.modified().ok()))
}

pub fn baseline_of(path: &Path, bytes: &[u8]) -> Option<Baseline> {
    let (len, mtime) = stat(path)?;
    Some(Baseline { len, mtime, hash: cardmirror_core::history::sha256_hex(bytes) })
}

impl Baseline {
    /// The stat no longer matches (cheap; may be a timestamp touch).
    pub fn stat_differs(&self, path: &Path) -> bool {
        match stat(path) {
            Some((len, mtime)) => len != self.len || mtime != self.mtime,
            None => true,
        }
    }
}

/// What a save onto the document's own file found there.
#[derive(Debug, PartialEq)]
pub enum OnDisk {
    /// As we last left it (or only its timestamp moved): write in place.
    Same,
    /// Someone else's version is there: keep both.
    Changed,
    /// Moved or deleted: don't recreate it.
    Missing,
}

pub fn check(path: &Path, base: Option<&Baseline>) -> OnDisk {
    let Some(b) = base else {
        // No baseline (a document that never came from this file): only
        // refuse when there is nothing there at all.
        return if path.exists() { OnDisk::Same } else { OnDisk::Missing };
    };
    if !path.exists() {
        return OnDisk::Missing;
    }
    if !b.stat_differs(path) {
        return OnDisk::Same;
    }
    match std::fs::read(path) {
        Ok(bytes) if cardmirror_core::history::sha256_hex(&bytes) == b.hash => OnDisk::Same,
        Ok(_) => OnDisk::Changed,
        Err(_) => OnDisk::Missing,
    }
}

/// `fileNameSafe`.
fn file_name_safe(name: &str) -> String {
    let s: String = name.chars().filter(|c| !"\\/:*?\"<>|".contains(*c) && (*c as u32) >= 0x20).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `conflictedCopyPath`: `<name> (<user>'s conflicted copy <YYYY-MM-DD>).<ext>`
/// beside the original, ` (2)`, ` (3)`… when taken; a copy of a copy is
/// the next numbered copy of the original.
pub fn conflicted_copy_path(original: &Path, user: &str, day: &str) -> PathBuf {
    let dir = original.parent().map(Path::to_path_buf).unwrap_or_default();
    let ext = original.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut stem = original.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let re = regex_lite_strip(&stem);
    stem = re;
    let user = match file_name_safe(user) {
        u if u.is_empty() => "user".to_string(),
        u => u,
    };
    let suffix = format!("({user}'s conflicted copy {day})");
    (1..)
        .map(|n| dir.join(format!("{stem} {suffix}{}{ext}", if n > 1 { format!(" ({n})") } else { String::new() })))
        .find(|p| !p.exists())
        .unwrap()
}

/// Strip a trailing ` (<who>'s conflicted copy YYYY-MM-DD)` and ` (n)`.
fn regex_lite_strip(stem: &str) -> String {
    let mut s = stem;
    // Optional " (n)" first.
    if let Some(i) = s.rfind(" (") {
        let tail = &s[i + 2..];
        if tail.ends_with(')') && tail[..tail.len() - 1].chars().all(|c| c.is_ascii_digit()) && tail.len() > 1 {
            let before = &s[..i];
            if before.ends_with(')') && before.contains("'s conflicted copy ") {
                s = before;
            }
        }
    }
    if let Some(i) = s.rfind(" (") {
        let tail = &s[i + 2..];
        if let Some(body) = tail.strip_suffix(')') {
            if let Some(k) = body.find("'s conflicted copy ") {
                let date = &body[k + "'s conflicted copy ".len()..];
                let ok = date.len() == 10
                    && date.chars().enumerate().all(|(j, c)| if j == 4 || j == 7 { c == '-' } else { c.is_ascii_digit() })
                    && !body[..k].contains(['(', ')']);
                if ok {
                    return s[..i].to_string();
                }
            }
        }
    }
    s.to_string()
}

/// `conflictedCopyUserName`: the comment author name unless it's empty or
/// "You", else the computer account's name.
pub fn copy_user_name(author: &str) -> String {
    let a = author.trim();
    if !a.is_empty() && !a.eq_ignore_ascii_case("you") {
        return a.to_string();
    }
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default()
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// `nearestExistingDir`: where a Save As should open after the file's
/// folder went away.
pub fn nearest_existing_dir(from: &Path) -> Option<PathBuf> {
    let mut d = from.to_path_buf();
    loop {
        if d.is_dir() {
            return Some(d);
        }
        if !d.pop() {
            return None;
        }
    }
}

/// `relativeTime`.
pub fn relative_time(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 45 {
        return "just now".into();
    }
    let m = (s as f64 / 60.0).round() as u64;
    if m < 60 {
        return format!("{m}m ago");
    }
    let h = (m as f64 / 60.0).round() as u64;
    if h < 24 {
        return format!("{h}h ago");
    }
    format!("{}d ago", (h as f64 / 24.0).round() as u64)
}

/// A tab's file state (`DiskBadgeState`, without the cloud provider).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Local,
    /// Seen changed on disk at this app time (seconds); `apply_at` is when a
    /// clean document should try to take the new version.
    Changed { since: f64, apply_at: Option<f64> },
    /// The tab is editing a conflicted copy of this file.
    KeptCopy { original: PathBuf },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cm-disk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn conflicted_copies_are_named_like_dropbox_and_never_nest() {
        let d = tmp("names");
        let orig = d.join("Aff.cmir");
        let a = conflicted_copy_path(&orig, "Anthony", "2026-09-06");
        assert_eq!(a, d.join("Aff (Anthony's conflicted copy 2026-09-06).cmir"));
        std::fs::write(&a, b"x").unwrap();
        let b = conflicted_copy_path(&orig, "Anthony", "2026-09-06");
        assert_eq!(b, d.join("Aff (Anthony's conflicted copy 2026-09-06) (2).cmir"));
        // A copy of the copy is the next copy of the original.
        std::fs::write(&b, b"x").unwrap();
        assert_eq!(conflicted_copy_path(&b, "Anthony", "2026-09-06"), d.join("Aff (Anthony's conflicted copy 2026-09-06) (3).cmir"));
        assert_eq!(conflicted_copy_path(&orig, "a/b: c", "2026-09-06").file_name().unwrap().to_string_lossy(), "Aff (ab c's conflicted copy 2026-09-06).cmir");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn check_tells_same_changed_and_missing_apart() {
        let d = tmp("check");
        let p = d.join("a.docx");
        std::fs::write(&p, b"one").unwrap();
        let b = baseline_of(&p, b"one").unwrap();
        assert_eq!(check(&p, Some(&b)), OnDisk::Same);
        // Same bytes, new timestamp: still the same file.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&p, b"one").unwrap();
        assert_eq!(check(&p, Some(&b)), OnDisk::Same);
        std::fs::write(&p, b"two!").unwrap();
        assert!(b.stat_differs(&p));
        assert_eq!(check(&p, Some(&b)), OnDisk::Changed);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(check(&p, Some(&b)), OnDisk::Missing);
        assert_eq!(nearest_existing_dir(&d.join("gone/deeper/a.docx")), Some(d.clone()));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn relative_times_and_user_names() {
        assert_eq!(relative_time(10.0), "just now");
        assert_eq!(relative_time(150.0), "3m ago");
        assert_eq!(relative_time(7200.0), "2h ago");
        assert_eq!(copy_user_name("Sam"), "Sam");
        assert_ne!(copy_user_name("You"), "You");
    }
}
