//! The data folder shared with the Electron app, and safe writes to the two
//! libraries in it (`quick-cards.json`, `learn-store.json`).
//!
//! The Electron app reads each library once, keeps it in memory and writes
//! the whole of it back on every change, so anything written to the file
//! while it runs is lost at its next write. This app therefore never writes
//! a library while the Electron app is open: its changes are kept as edits
//! to single records in a file in its own folder, shown as if saved, and
//! merged into the library once the Electron app has closed.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{json, Map, Value};

/// Shown while edits wait.
pub const WAITING: &str = "The Electron app is open. Changes made here are kept, and will show there after you close it and open it again.";

/// Where each system keeps app data (Electron's `appData`).
pub fn app_data() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    }
}

/// The Electron app's data folder (`app.getPath('userData')`). Electron names
/// it after `productName`, else `name`, in the packaged package.json. Ours
/// sets `productName` only for the installer, so it is `name` on every
/// system: `@cardmirror/desktop`, a folder in a folder.
pub fn electron_dir() -> Option<PathBuf> {
    app_data().map(|d| d.join("@cardmirror").join("desktop"))
}

/// This app's own folder for what isn't shared.
pub fn own_dir() -> Option<PathBuf> {
    app_data().map(|d| d.join("CardMirror"))
}

/// The Electron app has `dir` open (`holderAlive`). Chromium keeps a
/// `SingletonLock` link naming its process there, or on Windows a `lockfile`
/// that goes away with the process.
pub fn electron_running(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        let Ok(to) = std::fs::read_link(dir.join("SingletonLock")) else { return false };
        let to = to.to_string_lossy().into_owned();
        to.rsplit('-').next().and_then(|p| p.parse().ok()).is_some_and(pid_alive)
    }
    #[cfg(not(unix))]
    {
        dir.join("lockfile").exists()
    }
}

/// Whether a process is still there. Windows has no cheap way to ask, so the
/// answer there is yes and callers check something else as well.
pub fn pid_alive(pid: i64) -> bool {
    #[cfg(unix)]
    {
        let Some(pid) = i32::try_from(pid).ok().filter(|p| *p > 0) else { return false };
        // SAFETY: signal 0 sends nothing; it only asks whether the process is there.
        unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(not(unix))]
    {
        pid > 0
    }
}

/// Earlier versions looked for the shared plugins and models in this app's
/// own folder. Move what is there over, leaving anything the shared folder
/// already has.
pub fn adopt_folders() {
    if let (Some(from), Some(to)) = (own_dir(), electron_dir()) {
        adopt_folders_in(&from, &to);
    }
}

fn adopt_folders_in(from: &Path, to: &Path) {
    for name in ["plugins", "voice-models", "text-models", "cite-adapter", "cite-engine"] {
        let Ok(rd) = std::fs::read_dir(from.join(name)) else { continue };
        let dest = to.join(name);
        if std::fs::create_dir_all(&dest).is_err() {
            continue;
        }
        for e in rd.flatten() {
            let target = dest.join(e.file_name());
            if !target.exists() {
                let _ = std::fs::rename(e.path(), target);
            }
        }
        // Only goes if it is empty now.
        let _ = std::fs::remove_dir(from.join(name));
    }
}

// ---------- edits to single records ----------

/// What identifies a record in each list of the two libraries.
fn record_key(section: &str, v: &Value) -> String {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    match section {
        "cards" => s("id"),
        "schedules" => s("cardId"),
        "anchors" => format!("{}\n{}", s("cardId"), s("docId")),
        "aiThreads" => s("threadId"),
        "notes" => s("noteId"),
        "decks" => s("deckId"),
        "docs" => s("docId"),
        // The review log only grows: an entry is its own key.
        _ => v.to_string(),
    }
}

fn list<'a>(lib: &'a Value, section: &str) -> &'a [Value] {
    lib.get(section).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn find<'a>(lib: &'a Value, section: &str, key: &str) -> Option<&'a Value> {
    list(lib, section).iter().find(|r| record_key(section, r) == key)
}

/// One record before and after (`None` = not there).
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    section: String,
    key: String,
    was: Option<Value>,
    now: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Edits(Vec<Edit>);

impl Edits {
    /// What changed from `before` to `after`, both as this app writes them.
    /// `raw` is the library as it stands in the file: its records are what
    /// the edits are made to, so fields this app doesn't know stay.
    fn diff(raw: &Value, before: &Value, after: &Value) -> Edits {
        let mut out = Vec::new();
        let sections = after.as_object().into_iter().flatten().filter(|(_, v)| v.is_array()).map(|(k, _)| k);
        for section in sections {
            let old: std::collections::HashMap<String, &Value> = list(before, section).iter().map(|r| (record_key(section, r), r)).collect();
            let mut kept = std::collections::HashSet::new();
            for r in list(after, section) {
                let key = record_key(section, r);
                kept.insert(key.clone());
                let b = old.get(&key).copied();
                if b == Some(r) {
                    continue;
                }
                let was = find(raw, section, &key).cloned();
                let now = match (&was, b, r) {
                    (Some(Value::Object(w)), Some(Value::Object(b)), Value::Object(r)) => {
                        let mut m = w.clone();
                        for k in b.keys().filter(|k| !r.contains_key(*k)) {
                            m.remove(k);
                        }
                        for (k, v) in r.iter().filter(|(k, v)| b.get(*k) != Some(*v)) {
                            m.insert(k.clone(), v.clone());
                        }
                        Value::Object(m)
                    }
                    _ => r.clone(),
                };
                out.push(Edit { section: section.clone(), key, was, now: Some(now) });
            }
            for key in old.into_keys().filter(|k| !kept.contains(k)) {
                let was = find(raw, section, &key).cloned();
                out.push(Edit { section: section.clone(), key, was, now: None });
            }
        }
        Edits(out)
    }

    /// Everything in `other` (an older library of this app's), as additions.
    fn adding(other: &Value) -> Edits {
        let mut out = Vec::new();
        for (section, v) in other.as_object().into_iter().flatten() {
            for r in v.as_array().into_iter().flatten() {
                out.push(Edit { section: section.clone(), key: record_key(section, r), was: None, now: Some(r.clone()) });
            }
        }
        Edits(out)
    }

    /// Later edits on top: a record keeps its first `was` and its last `now`.
    fn then(&mut self, later: Edits) {
        for e in later.0 {
            match self.0.iter_mut().find(|x| x.section == e.section && x.key == e.key) {
                Some(x) => x.now = e.now,
                None => self.0.push(e),
            }
        }
        self.0.retain(|e| e.was != e.now);
    }

    fn apply(&self, lib: &mut Value) {
        if !lib.is_object() {
            *lib = json!({ "version": 1 });
        }
        for e in &self.0 {
            let Some(arr) = lib.as_object_mut().and_then(|o| o.entry(e.section.clone()).or_insert_with(|| json!([])).as_array_mut()) else { continue };
            let at = arr.iter().position(|r| record_key(&e.section, r) == e.key);
            match (&e.now, at) {
                (Some(now), None) => arr.push(now.clone()),
                (Some(now), Some(i)) => arr[i] = merge(&arr[i], e.was.as_ref(), now),
                (None, Some(i)) => {
                    // Deleted here but edited there since: the edit stays.
                    let written = matches!(e.section.as_str(), "cards" | "notes" | "aiThreads");
                    if !written || e.was.as_ref() == Some(&arr[i]) {
                        arr.remove(i);
                    }
                }
                (None, None) => {}
            }
        }
    }

    fn to_json(&self) -> Value {
        let one = |e: &Edit| {
            let mut m = Map::new();
            m.insert("section".into(), json!(e.section));
            m.insert("key".into(), json!(e.key));
            for (k, v) in [("was", &e.was), ("now", &e.now)] {
                if let Some(v) = v {
                    m.insert(k.into(), v.clone());
                }
            }
            Value::Object(m)
        };
        json!({ "version": 1, "edits": self.0.iter().map(one).collect::<Vec<_>>() })
    }

    fn from_json(v: &Value) -> Option<Edits> {
        let one = |e: &Value| Some(Edit { section: e.get("section")?.as_str()?.into(), key: e.get("key")?.as_str()?.into(), was: e.get("was").cloned(), now: e.get("now").cloned() });
        v.get("edits")?.as_array()?.iter().map(one).collect::<Option<Vec<_>>>().map(Edits)
    }
}

/// A record this app changed (`was` to `now`) that the file has as `cur`.
fn merge(cur: &Value, was: Option<&Value>, now: &Value) -> Value {
    if was == Some(cur) {
        return now.clone();
    }
    // Both sides changed it. One side's whole version where the record says
    // which is later: a schedule by its last review, a quick card by its time.
    let (Value::Object(c), Value::Object(n)) = (cur, now) else { return now.clone() };
    if let (Some(a), Some(b)) = (c.get("lastReviewed"), n.get("lastReviewed")) {
        return if a.as_str().unwrap_or("") > b.as_str().unwrap_or("") { cur.clone() } else { now.clone() };
    }
    if let (Some(a), Some(b)) = (c.get("updatedAt").and_then(Value::as_f64), n.get("updatedAt").and_then(Value::as_f64)) {
        return if a > b { cur.clone() } else { now.clone() };
    }
    // Otherwise field by field; lists (comments, known paths) keep both sides'.
    let mut out = c.clone();
    for (k, nv) in n {
        let wv = was.and_then(|w| w.get(k));
        if wv == Some(nv) {
            continue;
        }
        let v = match (c.get(k), nv) {
            (Some(Value::Array(ca)), Value::Array(na)) => {
                let wa = wv.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                let mut l = na.clone();
                l.extend(ca.iter().filter(|x| !wa.contains(x) && !na.contains(x)).cloned());
                if l.iter().all(|x| x.get("at").is_some_and(Value::is_string)) {
                    l.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
                }
                Value::Array(l)
            }
            _ => nv.clone(),
        };
        out.insert(k.clone(), v);
    }
    Value::Object(out)
}

// ---------- a library ----------

type Stamp = Option<SystemTime>;

fn stamp(p: &Path) -> Stamp {
    std::fs::metadata(p).ok().and_then(|m| m.modified().ok())
}

enum Read {
    Missing,
    Lib(Value),
    /// There, but not a library. `true`: its text is damaged; `false`: it couldn't be read.
    Bad(bool, String),
}

fn read(p: &Path) -> Read {
    match std::fs::read_to_string(p) {
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(v) if v.is_object() => Read::Lib(v),
            Ok(_) => Read::Bad(true, "not a library".into()),
            Err(e) => Read::Bad(true, e.to_string()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read::Missing,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Read::Bad(true, e.to_string()),
        Err(e) => Read::Bad(false, e.to_string()),
    }
}

#[derive(Default)]
pub struct Library {
    file: PathBuf,
    /// This app's edits not yet in `file`.
    pending: PathBuf,
    /// The library as last read, without them.
    base: Value,
    edits: Edits,
    seen: Option<(Stamp, Stamp)>,
    pub error: Option<String>,
}

impl Library {
    /// A library in the shared folder. One an earlier version kept in this
    /// app's own folder is merged in, then set aside.
    pub fn shared(name: &str) -> Option<Library> {
        Some(Library::open(&electron_dir()?, &own_dir()?, name))
    }

    fn open(shared: &Path, own: &Path, name: &str) -> Library {
        let mut l = Library::at(shared.join(name), own.join(format!("unsaved-{name}")));
        let old = own.join(name);
        if let Read::Lib(v) = read(&old) {
            l.reread();
            let mut e = Edits::adding(&v);
            e.then(std::mem::take(&mut l.edits));
            l.edits = e;
            if l.keep().is_ok() {
                let _ = std::fs::rename(&old, own.join(format!("{name}.moved")));
            }
            l.seen = None;
        }
        l
    }

    pub fn at(file: PathBuf, pending: PathBuf) -> Library {
        Library { file, pending, base: json!({ "version": 1 }), ..Default::default() }
    }

    /// Edits are waiting for the Electron app to close.
    pub fn waiting(&self) -> bool {
        !self.edits.0.is_empty()
    }

    /// The library with this app's edits in it.
    pub fn view(&self) -> Value {
        let mut v = self.base.clone();
        self.edits.apply(&mut v);
        v
    }

    fn reread(&mut self) {
        self.seen = Some((stamp(&self.file), stamp(&self.pending)));
        self.error = None;
        match read(&self.file) {
            Read::Lib(v) => self.base = v,
            Read::Missing => self.base = json!({ "version": 1 }),
            Read::Bad(_, e) => self.error = Some(format!("{} couldn\u{2019}t be read: {e}", self.name())),
        }
        match read(&self.pending) {
            Read::Lib(v) => match Edits::from_json(&v) {
                Some(e) => self.edits = e,
                None => self.error = Some(format!("{} is damaged", self.pending.display())),
            },
            Read::Missing => self.edits = Edits::default(),
            Read::Bad(_, e) => self.error = Some(format!("{}: {e}", self.pending.display())),
        }
    }

    fn name(&self) -> String {
        self.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Catch up with the files, and save waiting edits if that is possible
    /// now. True when the view may have changed.
    pub fn refresh(&mut self) -> bool {
        let changed = self.seen != Some((stamp(&self.file), stamp(&self.pending)));
        if changed {
            self.reread();
        }
        let saved = self.waiting() && self.save();
        changed || saved
    }

    /// Apply a change given as the library before and after it.
    pub fn change(&mut self, before: &Value, after: &Value) {
        let e = Edits::diff(&self.view(), before, after);
        if e.0.is_empty() {
            return;
        }
        self.edits.then(e);
        if !self.save() {
            if let Err(e) = self.keep() {
                self.error = Some(format!("Couldn\u{2019}t save to {}: {e}", self.name()));
            }
        }
    }

    /// Write the waiting edits to this app's own file.
    fn keep(&mut self) -> std::io::Result<()> {
        if let Some(d) = self.pending.parent() {
            std::fs::create_dir_all(d)?;
        }
        crate::persist::write_atomic(&self.pending, self.edits.to_json().to_string().as_bytes())?;
        self.seen = Some((self.seen.map_or_else(|| stamp(&self.file), |s| s.0), stamp(&self.pending)));
        Ok(())
    }

    /// Merge the edits into the library. False when they have to wait.
    fn save(&mut self) -> bool {
        let Some(dir) = self.file.parent().map(Path::to_path_buf) else { return false };
        if electron_running(&dir) {
            return false;
        }
        // The file as it is this moment, not as last read.
        let mut lib = match read(&self.file) {
            Read::Lib(v) => v,
            Read::Missing => json!({ "version": 1 }),
            // Never write over a file that couldn't be read.
            Read::Bad(false, e) => {
                self.error = Some(format!("{} couldn\u{2019}t be read: {e}", self.name()));
                return false;
            }
            Read::Bad(true, _) => {
                let ts = chrono::Utc::now().format("%Y%m%dT%H%M%S");
                if std::fs::rename(&self.file, dir.join(format!("{}.unreadable-{ts}", self.name()))).is_err() {
                    return false;
                }
                self.base.clone()
            }
        };
        self.edits.apply(&mut lib);
        self.back_up(&dir);
        let r = std::fs::create_dir_all(&dir).and_then(|_| crate::persist::write_atomic(&self.file, lib.to_string().as_bytes()));
        if let Err(e) = r {
            self.error = Some(format!("Couldn\u{2019}t save {}: {e}", self.name()));
            return false;
        }
        let _ = std::fs::remove_file(&self.pending);
        self.base = lib;
        self.edits = Edits::default();
        self.error = None;
        self.seen = Some((stamp(&self.file), stamp(&self.pending)));
        true
    }

    /// The library as it was before the day's first write, for 14 days
    /// (`learn-store-owner.ts`'s `backupDaily`, same folder and names).
    fn back_up(&self, dir: &Path) {
        let name = self.name();
        let stem = name.trim_end_matches(".json");
        let folder = dir.join(format!("{stem}-backups"));
        let target = folder.join(format!("{stem}-{}.json", chrono::Local::now().format("%Y-%m-%d")));
        if target.exists() || !self.file.exists() || std::fs::create_dir_all(&folder).is_err() || std::fs::copy(&self.file, &target).is_err() {
            return;
        }
        let prefix = format!("{stem}-");
        let mut names: Vec<_> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&prefix) && n.ends_with(".json") && n.len() == prefix.len() + 15).collect();
        names.sort();
        for n in names.iter().take(names.len().saturating_sub(14)) {
            let _ = std::fs::remove_file(folder.join(n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dirs(PathBuf);
    impl Dirs {
        fn new(name: &str) -> Dirs {
            let d = std::env::temp_dir().join(format!("cm-shared-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("e")).unwrap();
            std::fs::create_dir_all(d.join("own")).unwrap();
            Dirs(d)
        }
        fn lib(&self, name: &str) -> Library {
            let mut l = Library::open(&self.0.join("e"), &self.0.join("own"), name);
            l.refresh();
            l
        }
        fn put(&self, p: &str, v: &Value) {
            std::fs::write(self.0.join(p), v.to_string()).unwrap();
        }
        fn get(&self, p: &str) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.0.join(p)).unwrap()).unwrap()
        }
        #[cfg(unix)]
        fn electron(&self, on: bool) {
            let l = self.0.join("e/SingletonLock");
            let _ = std::fs::remove_file(&l);
            if on {
                // This test's own process stands in for the Electron app.
                std::os::unix::fs::symlink(format!("my-mac.local-{}", std::process::id()), l).unwrap();
            }
        }
    }
    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ids(v: &Value) -> Vec<&str> {
        list(v, "cards").iter().filter_map(|c| c["id"].as_str()).collect()
    }

    fn add(l: &mut Library, id: &str) {
        let before = l.view();
        let mut after = before.clone();
        Edits(vec![Edit { section: "cards".into(), key: id.into(), was: None, now: Some(json!({"id": id, "name": id, "updatedAt": 5})) }]).apply(&mut after);
        if before.get("cards").is_none() {
            return l.change(&json!({"version":1,"cards":[]}), &after);
        }
        l.change(&before, &after);
    }

    #[cfg(unix)]
    #[test]
    fn edits_wait_while_the_electron_app_is_open_and_survive_its_writes() {
        let d = Dirs::new("wait");
        d.put("e/quick-cards.json", &json!({"version":1,"cards":[{"id":"a","name":"A","updatedAt":1,"future":7}]}));
        d.electron(true);
        let mut l = d.lib("quick-cards.json");
        add(&mut l, "mine");
        assert_eq!(ids(&l.view()), ["a", "mine"]);
        assert!(l.waiting());
        assert_eq!(ids(&d.get("e/quick-cards.json")), ["a"]);
        // It rewrites the whole library from memory, without our card.
        d.put("e/quick-cards.json", &json!({"version":1,"cards":[{"id":"a","name":"A2","updatedAt":2,"future":7},{"id":"theirs","name":"T","updatedAt":2}]}));
        // A fresh start of this app still has the card, and theirs.
        let mut l = d.lib("quick-cards.json");
        assert_eq!(ids(&l.view()), ["a", "theirs", "mine"]);
        d.electron(false);
        l.refresh();
        assert!(!l.waiting() && !d.0.join("own/unsaved-quick-cards.json").exists());
        let f = d.get("e/quick-cards.json");
        assert_eq!(ids(&f), ["a", "theirs", "mine"]);
        assert_eq!((&f["cards"][0]["name"], &f["cards"][0]["future"]), (&json!("A2"), &json!(7)));
    }

    #[test]
    fn an_old_library_is_merged_in_once_and_kept_aside() {
        let d = Dirs::new("old");
        d.put("e/quick-cards.json", &json!({"version":1,"cards":[{"id":"a","name":"new","updatedAt":9},{"id":"b","name":"old","updatedAt":1}]}));
        d.put("own/quick-cards.json", &json!({"version":1,"cards":[{"id":"a","name":"stale","updatedAt":3},{"id":"b","name":"newer","updatedAt":4},{"id":"c","name":"C","updatedAt":1}]}));
        let l = d.lib("quick-cards.json");
        assert_eq!(ids(&l.view()), ["a", "b", "c"]);
        let f = d.get("e/quick-cards.json");
        assert_eq!((&f["cards"][0]["name"], &f["cards"][1]["name"]), (&json!("new"), &json!("newer")));
        assert!(!d.0.join("own/quick-cards.json").exists() && d.0.join("own/quick-cards.json.moved").exists());
        // The library as it was is backed up before the first write.
        assert_eq!(std::fs::read_dir(d.0.join("e/quick-cards-backups")).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_library_is_set_aside_not_overwritten() {
        let d = Dirs::new("bad");
        std::fs::write(d.0.join("e/quick-cards.json"), "{oops").unwrap();
        let mut l = d.lib("quick-cards.json");
        assert!(l.error.is_some());
        add(&mut l, "x");
        assert_eq!(ids(&d.get("e/quick-cards.json")), ["x"]);
        let aside = std::fs::read_dir(d.0.join("e")).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("unreadable")).unwrap();
        assert_eq!(std::fs::read_to_string(aside.path()).unwrap(), "{oops");
    }

    #[test]
    fn both_sides_changing_one_record_keeps_both_changes() {
        let was = json!({"threadId":"t","comments":[{"at":"1","text":"a"}],"anchor":null});
        let cur = json!({"threadId":"t","comments":[{"at":"1","text":"a"},{"at":"3","text":"theirs"}],"anchor":null});
        let now = json!({"threadId":"t","comments":[{"at":"1","text":"a"},{"at":"2","text":"mine"}],"anchor":null});
        let m = merge(&cur, Some(&was), &now);
        let t: Vec<_> = m["comments"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap()).collect();
        assert_eq!(t, ["a", "mine", "theirs"]);
        // The later review of a card wins.
        let (a, b) = (json!({"cardId":"c","lastReviewed":"2026-12-18"}), json!({"cardId":"c","lastReviewed":"2026-12-17"}));
        assert_eq!(merge(&a, None, &b), a);
        assert_eq!(merge(&b, None, &a), a);
    }

    #[test]
    fn undone_edits_vanish_and_deletes_go_through() {
        let raw = json!({"version":1,"cards":[{"id":"a","x":1,"future":2}]});
        let seen = json!({"version":1,"cards":[{"id":"a","x":1}]});
        let edited = json!({"version":1,"cards":[{"id":"a","x":5}]});
        let mut e = Edits::diff(&raw, &seen, &edited);
        assert_eq!(e.0[0].now, Some(json!({"id":"a","x":5,"future":2})));
        assert_eq!(Edits::from_json(&e.to_json()).unwrap(), e);
        let mut mid = raw.clone();
        e.apply(&mut mid);
        e.then(Edits::diff(&mid, &edited, &seen));
        assert!(e.0.is_empty());
        let mut lib = raw.clone();
        Edits::diff(&raw, &seen, &json!({"version":1,"cards":[]})).apply(&mut lib);
        assert!(ids(&lib).is_empty());
    }

    #[test]
    fn folders_move_without_replacing_the_shared_ones() {
        let d = Dirs::new("dirs");
        for p in ["own/plugins/mine", "own/plugins/both", "e/plugins/both"] {
            std::fs::create_dir_all(d.0.join(p)).unwrap();
            std::fs::write(d.0.join(p).join("f"), p).unwrap();
        }
        adopt_folders_in(&d.0.join("own"), &d.0.join("e"));
        assert!(d.0.join("e/plugins/mine/f").exists() && d.0.join("own/plugins/both/f").exists());
        assert_eq!(std::fs::read_to_string(d.0.join("e/plugins/both/f")).unwrap(), "e/plugins/both");
    }

    #[test]
    fn the_shared_folder_is_the_electron_apps() {
        let (e, o) = (electron_dir().unwrap(), own_dir().unwrap());
        assert!(e.ends_with("@cardmirror/desktop") && o.ends_with("CardMirror"));
        assert_eq!(e.parent().and_then(Path::parent), o.parent());
    }
}
