//! The file-search index behind Search Everything (`file-index-core.ts`,
//! `tagline-index-core.ts`): on a worker thread, list the files in the
//! search folders, then read the card taglines of each, newest first,
//! reusing the cached taglines of every file whose modified time hasn't
//! changed (`cmir-tagline-index.json` in the app's data folder). Searches
//! read whatever has been indexed so far.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cardmirror_core::search::{self, FileEntry, Scope, TaglineCache, TaglineFile, MAX_TAGLINES};
use eframe::egui;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub indexed: usize,
    pub files: usize,
    pub running: bool,
    pub capped: bool,
}

#[derive(Default)]
pub struct Data {
    pub scope: Scope,
    pub files: Vec<FileEntry>,
    pub taglines: Vec<TaglineFile>,
    pub status: Status,
}

#[derive(Default)]
pub struct FileIndex {
    pub data: Arc<Mutex<Data>>,
    /// Bumped by each (re)start; an older crawl stops when it sees a newer one.
    generation: Arc<AtomicU64>,
    started: Option<(Scope, f64)>,
}

fn cache_path() -> Option<std::path::PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("cmir-tagline-index.json"))
}

/// Re-list the folders this often while the palette is in use.
const REFRESH_SECS: f64 = 60.0;

impl FileIndex {
    /// Start (or restart) the crawl when the scope changed, or refresh it
    /// when it's older than a minute and `refresh` is asked for.
    pub fn ensure(&mut self, scope: &Scope, now: f64, refresh: bool, ctx: &egui::Context) {
        let stale = match &self.started {
            None => true,
            Some((s, at)) => s != scope || (refresh && now - at > REFRESH_SECS),
        };
        if !stale {
            return;
        }
        self.started = Some((scope.clone(), now));
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let (gen, data, scope, ctx) = (self.generation.clone(), self.data.clone(), scope.clone(), ctx.clone());
        std::thread::spawn(move || crawl(scope, data, gen, generation, ctx));
    }
}

fn crawl(scope: Scope, data: Arc<Mutex<Data>>, gen: Arc<AtomicU64>, mine: u64, ctx: egui::Context) {
    let current = || gen.load(Ordering::SeqCst) == mine;
    if scope.roots.is_empty() {
        if let Ok(mut d) = data.lock() {
            *d = Data { scope, ..Default::default() };
        }
        return;
    }
    let mut files = search::list_files(&scope);
    files.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms));
    if !current() {
        return;
    }
    {
        let Ok(mut d) = data.lock() else { return };
        // Keep the taglines already read for files that are still there and
        // unchanged, so a refresh doesn't empty the results.
        let keep: std::collections::HashMap<_, _> = files.iter().map(|f| (f.path.clone(), f.mtime_ms)).collect();
        d.taglines.retain(|t| keep.get(&t.file.path) == Some(&t.file.mtime_ms));
        d.status = Status { indexed: d.taglines.len(), files: files.len(), running: true, capped: false };
        d.files = files.clone();
        d.scope = scope.clone();
    }
    ctx.request_repaint();
    let cache_file = cache_path();
    let mut cache = cache_file.as_deref().map(TaglineCache::load).unwrap_or_default();
    cache.version = 1;
    let mut fresh: Vec<TaglineFile> = Vec::with_capacity(files.len());
    let mut total = 0usize;
    let mut capped = false;
    let mut since_save = 0;
    for (k, f) in files.iter().enumerate() {
        if !current() {
            return;
        }
        let key = f.path.to_string_lossy().into_owned();
        let rec = match cache.files.get(&key) {
            Some((mt, rec)) if *mt == f.mtime_ms => rec.clone(),
            _ => {
                let rec = search::parse_taglines(&f.path).unwrap_or_default();
                cache.files.insert(key, (f.mtime_ms, rec.clone()));
                since_save += 1;
                rec
            }
        };
        total += rec.tags.len();
        if total > MAX_TAGLINES {
            capped = true;
            break;
        }
        fresh.push(TaglineFile::new(f.clone(), rec));
        // Publish progress now and then (and the first files right away).
        if k < 20 || k % 50 == 0 {
            if let Ok(mut d) = data.lock() {
                d.status.indexed = k + 1;
                let have: std::collections::HashSet<_> = fresh.iter().map(|t| t.file.path.clone()).collect();
                d.taglines.retain(|t| !have.contains(&t.file.path));
                d.taglines.extend(fresh.iter().cloned());
                fresh.clear();
            }
            ctx.request_repaint();
        }
        if since_save >= 500 {
            if let Some(p) = &cache_file {
                cache.save(p);
            }
            since_save = 0;
        }
    }
    // Forget files that left the scope, and save.
    let live: std::collections::HashSet<String> = files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
    cache.files.retain(|k, _| live.contains(k));
    if let Some(p) = &cache_file {
        cache.save(p);
    }
    if let Ok(mut d) = data.lock() {
        if !current() {
            return;
        }
        let have: std::collections::HashSet<_> = fresh.iter().map(|t| t.file.path.clone()).collect();
        d.taglines.retain(|t| !have.contains(&t.file.path));
        d.taglines.extend(fresh);
        d.status = Status { indexed: d.taglines.len(), files: files.len(), running: false, capped };
    }
    ctx.request_repaint();
}
