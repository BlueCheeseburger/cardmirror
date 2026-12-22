//! Background writes: autosave to the document's own file, and crash
//! recovery copies of unsaved documents.
//!
//! Serializing and zipping a big file takes ~100 ms, so both run on a
//! worker thread with a snapshot of the document; results come back over
//! a channel and are applied only if the document hasn't changed since.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use cardmirror_core::{export_docx, serialize_native, Doc, ExportOptions};

use crate::app::{Format, APP_VERSION};

pub enum JobKind {
    Autosave,
    Recovery,
}

pub struct JobResult {
    pub tab_uid: u64,
    pub kind: JobKind,
    /// The editor's change counter when the snapshot was taken.
    pub changes: u64,
    pub result: Result<(), String>,
    /// Autosave: where it wrote, the new baseline, and whether that was a
    /// conflicted copy (the file had changed on disk).
    pub saved: Option<(PathBuf, Option<crate::disk::Baseline>, bool)>,
}

pub struct Jobs {
    tx: Sender<JobResult>,
    pub rx: Receiver<JobResult>,
}

impl Default for Jobs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Jobs { tx, rx }
    }
}

impl Jobs {
    /// Write `doc` to `path` in `format` on a worker thread.
    /// Never overwrites someone else's version: a file that changed on disk
    /// gets a conflicted copy beside it, and a moved or deleted file isn't
    /// recreated (the save fails with a message).
    #[allow(clippy::too_many_arguments)]
    pub fn autosave(
        &self,
        tab_uid: u64,
        changes: u64,
        doc: Doc,
        path: PathBuf,
        format: Format,
        font: String,
        base: Option<crate::disk::Baseline>,
        user: String,
        ctx: eframe::egui::Context,
    ) {
        use crate::disk::{self, OnDisk};
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let bytes = match format {
                Format::Docx => export_docx(&doc, &ExportOptions { default_font: font }),
                Format::Cmir => serialize_native(&doc, APP_VERSION),
            };
            let (target, copy) = match disk::check(&path, base.as_ref()) {
                OnDisk::Same => (Some(path.clone()), false),
                OnDisk::Changed => (Some(disk::conflicted_copy_path(&path, &user, &disk::today())), true),
                OnDisk::Missing => (None, false),
            };
            let (result, saved) = match target {
                None => (Err(format!("{} was moved or deleted; use Save As to put it somewhere new", path.display())), None),
                Some(t) => match write_atomic(&t, &bytes) {
                    Ok(()) => {
                        let b = disk::baseline_of(&t, &bytes);
                        (Ok(()), Some((t, b, copy)))
                    }
                    Err(e) => (Err(e.to_string()), None),
                },
            };
            let _ = tx.send(JobResult { tab_uid, kind: JobKind::Autosave, changes, result, saved });
            ctx.request_repaint();
        });
    }

    /// Write a recovery copy (`.cmir`, lossless) plus a sidecar naming the
    /// original file.
    pub fn recovery(&self, tab_uid: u64, changes: u64, doc: Doc, original: Option<PathBuf>, title: String) {
        let Some(dir) = recovery_dir() else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> std::io::Result<()> {
                std::fs::create_dir_all(&dir)?;
                let base = dir.join(format!("{tab_uid}-{}", std::process::id()));
                write_atomic(&base.with_extension("cmir"), &serialize_native(&doc, APP_VERSION))?;
                let meta = serde_json::json!({
                    "title": title,
                    "original": original.map(|p| p.to_string_lossy().into_owned()),
                    "pid": std::process::id(),
                });
                write_atomic(&base.with_extension("json"), meta.to_string().as_bytes())
            })()
            .map_err(|e| e.to_string());
            let _ = tx.send(JobResult { tab_uid, kind: JobKind::Recovery, changes, result, saved: None });
        });
    }
}

/// Remove this tab's recovery copy (after a save or a deliberate close).
pub fn clear_recovery(tab_uid: u64) {
    if let Some(dir) = recovery_dir() {
        let base = dir.join(format!("{tab_uid}-{}", std::process::id()));
        let _ = std::fs::remove_file(base.with_extension("cmir"));
        let _ = std::fs::remove_file(base.with_extension("json"));
    }
}

/// A recovery copy left by a session that didn't exit cleanly.
#[derive(Clone)]
pub struct Recovered {
    pub cmir: PathBuf,
    pub title: String,
    pub original: Option<PathBuf>,
}

/// Recovery copies from other (crashed) runs.
pub fn find_recoverable() -> Vec<Recovered> {
    let Some(dir) = recovery_dir() else { return vec![] };
    let Ok(entries) = std::fs::read_dir(&dir) else { return vec![] };
    let me = std::process::id();
    let mut out = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        if v.get("pid").and_then(|x| x.as_u64()) == Some(me as u64) {
            continue;
        }
        let cmir = p.with_extension("cmir");
        if !cmir.exists() {
            continue;
        }
        out.push(Recovered {
            cmir,
            title: v.get("title").and_then(|x| x.as_str()).unwrap_or("Recovered document").to_string(),
            original: v.get("original").and_then(|x| x.as_str()).map(PathBuf::from),
        });
    }
    out
}

pub fn discard_recovered(r: &Recovered) {
    let _ = std::fs::remove_file(&r.cmir);
    let _ = std::fs::remove_file(r.cmir.with_extension("json"));
}

pub fn recovery_dir() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("recovery"))
}

/// Write to a temp file and rename over the target, so a crash mid-write
/// never leaves a truncated document.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("save");
    let tmp = path.with_extension(format!("{ext}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
