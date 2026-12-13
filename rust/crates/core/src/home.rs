//! What the Home screen is built from: recent files, recently closed
//! workspaces, the last workspace (every window's documents when the app
//! last ended), the layout saved on purpose, and the live record that the
//! first becomes (`recents-store.ts`, `recent-workspaces-store.ts`,
//! `workspace-store.ts`). Everything takes `now` (epoch milliseconds), so
//! it is testable and one process owns it; the desktop kept each window's
//! record under its own key because windows were separate renderers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const MAX_RECENTS: usize = 10;
const MAX_WORKSPACES: usize = 5;
/// Documents kept in one snapshot.
pub const MAX_DOCS: usize = 120;
/// A window that closed this long (ms) or less before the session ended still
/// belongs to its last workspace.
pub const CLOSE_GRACE_MS: u64 = 3 * 60 * 1000;
pub const MAX_RECENT_EXPORTS: usize = 5;
/// How often an autosave may move its file back to the top.
const AUTOSAVE_RECENT_MS: u64 = 5 * 60 * 1000;

/// A live entry not updated for this long is stale.
const LIVE_MAX_AGE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    pub path: String,
    pub filename: String,
    pub format: Option<String>,
    pub last_opened_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentWorkspaceDoc {
    pub path: String,
    pub filename: String,
    pub format: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentWorkspace {
    pub id: String,
    pub docs: Vec<RecentWorkspaceDoc>,
    pub closed_at: u64,
}

/// A document in a workspace: where it is, and the pane it sat in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDoc {
    pub path: String,
    pub filename: String,
    pub format: Option<String>,
    /// 0, 1 or 2 when it was in a pane of the three-pane workspace.
    pub slot: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceWindow {
    pub name: Option<String>,
    /// Saved with the three-pane workspace on (slots mean something).
    pub panes: bool,
    pub docs: Vec<WorkspaceDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub saved_at: u64,
    pub windows: Vec<WorkspaceWindow>,
    pub docs: Vec<WorkspaceDoc>,
    /// Saved on purpose (Save Workspace / Save Current Layout): a session that
    /// ends with nothing open keeps it.
    pub pinned: bool,
}

/// One window's record of what it has open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEntry {
    pub opened_at: u64,
    pub updated_at: u64,
    pub panes: bool,
    pub name: Option<String>,
    pub docs: Vec<WorkspaceDoc>,
    pub closed_at: Option<u64>,
}

/// The whole Home screen record (one file).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HomeData {
    pub recents: Vec<RecentFile>,
    /// Send, read, marked and custom copies: their own short list.
    pub recent_exports: Vec<RecentFile>,
    pub recent_workspaces: Vec<RecentWorkspace>,
    pub live: BTreeMap<String, LiveEntry>,
    pub quit_at: Option<u64>,
    pub session_had_docs: bool,
    pub last: Option<Snapshot>,
    pub layout: Option<Snapshot>,
}

impl HomeData {
    pub fn from_json(s: &str) -> HomeData {
        serde_json::from_str(s).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    // ---------- recents ----------

    /// `recordRecent`: to the top, replacing an entry for the same path.
    pub fn record_recent(&mut self, path: &str, filename: &str, format: Option<&str>, now: u64) {
        if filename.is_empty() || path.is_empty() {
            return;
        }
        self.recents.retain(|r| r.path != path);
        self.recents.insert(0, RecentFile { path: path.into(), filename: filename.into(), format: format.map(str::to_string), last_opened_at: now });
        self.recents.truncate(MAX_RECENTS);
    }

    /// `recordClosedDocs`: each goes to the top, the first of `docs` ending up
    /// highest (they are added in reverse).
    pub fn record_closed_docs(&mut self, docs: &[RecentWorkspaceDoc], now: u64) {
        for d in docs.iter().rev() {
            self.record_recent(&d.path, &d.filename, d.format.as_deref(), now);
        }
    }

    /// A file was saved in place: to the top. An autosave moves it at most
    /// once every five minutes (`recordRecentSave`). False when nothing moved.
    pub fn record_save(&mut self, path: &str, filename: &str, format: Option<&str>, auto: bool, now: u64) -> bool {
        if auto {
            match self.recents.iter().position(|r| r.path == path) {
                Some(0) => return false,
                Some(i) if now.saturating_sub(self.recents[i].last_opened_at) < AUTOSAVE_RECENT_MS => return false,
                _ => {}
            }
        }
        self.record_recent(path, filename, format, now);
        true
    }

    /// `recordRecentExport`: a copy written from the working document.
    pub fn record_export(&mut self, path: &str, filename: &str, format: Option<&str>, now: u64) {
        self.recent_exports.retain(|r| r.path != path);
        self.recent_exports.insert(0, RecentFile { path: path.into(), filename: filename.into(), format: format.map(str::to_string), last_opened_at: now });
        self.recent_exports.truncate(MAX_RECENT_EXPORTS);
    }

    pub fn remove_recent(&mut self, path: &str) {
        self.recent_exports.retain(|r| r.path != path);
        self.recents.retain(|r| r.path != path);
    }

    /// `recordRecentWorkspace`: two or more documents closed together, so they can be reopened together.
    pub fn record_recent_workspace(&mut self, docs: &[RecentWorkspaceDoc], now: u64) {
        if docs.len() < 2 {
            return;
        }
        let mut paths: Vec<&str> = docs.iter().map(|d| d.path.as_str()).collect();
        paths.sort();
        let id = paths.join(" ");
        self.recent_workspaces.retain(|w| w.id != id);
        self.recent_workspaces.insert(0, RecentWorkspace { id, docs: docs.to_vec(), closed_at: now });
        self.recent_workspaces.truncate(MAX_WORKSPACES);
    }

    pub fn remove_recent_workspace(&mut self, id: &str) {
        self.recent_workspaces.retain(|w| w.id != id);
    }

    pub fn clear_recents(&mut self) {
        self.recents.clear();
        self.recent_workspaces.clear();
    }

    // ---------- the live record ----------

    fn live_cutoff(now: u64) -> u64 {
        now.saturating_sub(LIVE_MAX_AGE_MS)
    }

    /// `reportWindowWorkspace`: what one window has open now. Documents with no
    /// path (unsaved) can't be reopened and are left out; a window with none
    /// drops its entry.
    pub fn report_window(&mut self, enabled: bool, id: &str, panes: bool, name: Option<&str>, docs: &[WorkspaceDoc], now: u64) {
        if !enabled {
            return;
        }
        let kept: Vec<WorkspaceDoc> = docs.iter().filter(|d| !d.path.is_empty() && !d.filename.is_empty()).cloned().collect();
        if kept.is_empty() {
            self.live.remove(id);
            return;
        }
        let opened_at = self.live.get(id).map_or(now, |e| e.opened_at);
        self.live.insert(id.into(), LiveEntry { opened_at, updated_at: now, panes, name: name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string), docs: kept, closed_at: None });
        self.session_had_docs = true;
    }

    /// A window's name changed (`setWindowWorkspaceName`).
    pub fn set_window_name(&mut self, enabled: bool, id: &str, name: Option<&str>) {
        if !enabled {
            return;
        }
        if let Some(e) = self.live.get_mut(id) {
            e.name = name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
        }
    }

    /// `forgetWindowWorkspace`: drop a window's entry outright.
    pub fn forget_window(&mut self, id: &str) {
        self.live.remove(id);
    }

    /// `markWindowClosed`: keep its entry, stamped, so the end-of-session fold can still offer it.
    pub fn mark_window_closed(&mut self, id: &str, now: u64) {
        if let Some(e) = self.live.get_mut(id) {
            e.closed_at = Some(now);
        }
    }

    /// `markAppQuitting`.
    pub fn mark_app_quitting(&mut self, now: u64) {
        self.quit_at = Some(now);
    }

    // ---------- folding ----------

    /// `entriesForSnapshot`: open windows always; closed ones only for the
    /// end-of-session fold, and only if they closed within the grace period
    /// before the session ended. Paths an open window holds are taken out of
    /// the closed ones.
    fn entries_for_snapshot(&self, include_closed: bool, now: u64) -> Vec<LiveEntry> {
        let cutoff = Self::live_cutoff(now);
        let all: Vec<&LiveEntry> = self.live.values().filter(|e| e.updated_at >= cutoff && !e.docs.is_empty()).collect();
        let open: Vec<LiveEntry> = all.iter().filter(|e| e.closed_at.is_none()).map(|e| (*e).clone()).collect();
        if !include_closed {
            return open;
        }
        let closed: Vec<&LiveEntry> = all.iter().filter(|e| e.closed_at.is_some()).cloned().collect();
        if closed.is_empty() {
            return open;
        }
        let last_close = closed.iter().filter_map(|e| e.closed_at).max().unwrap_or(0);
        // The session ended when the app began to quit; when it never did (every
        // window closed by hand), when the last window closed. While other
        // windows stay open with no quit recorded nothing is "the end".
        let ended_at = match (self.quit_at, open.is_empty()) {
            (Some(q), _) => Some(q),
            (None, true) => Some(last_close),
            (None, false) => None,
        };
        let Some(ended_at) = ended_at else { return open };
        let held: Vec<&str> = open.iter().flat_map(|e| e.docs.iter().map(|d| d.path.as_str())).collect();
        let mut out = open.clone();
        for e in closed {
            if e.closed_at.unwrap_or(0) < ended_at.saturating_sub(CLOSE_GRACE_MS) {
                continue;
            }
            let docs: Vec<WorkspaceDoc> = e.docs.iter().filter(|d| !held.contains(&d.path.as_str())).cloned().collect();
            if !docs.is_empty() {
                out.push(LiveEntry { docs, ..e.clone() });
            }
        }
        out
    }

    /// `foldLive`: one window per entry, the oldest first.
    fn fold_live(&self, include_closed: bool, now: u64) -> Option<Snapshot> {
        let mut entries = self.entries_for_snapshot(include_closed, now);
        entries.sort_by_key(|e| e.opened_at);
        build_snapshot(entries.into_iter().map(|e| WorkspaceWindow { name: e.name, panes: e.panes, docs: e.docs }).collect(), now, false)
    }

    // ---------- the last workspace and the saved layout ----------

    pub fn last_workspace(&self, enabled: bool) -> Option<&Snapshot> {
        if enabled { self.last.as_ref() } else { None }
    }

    pub fn saved_layout(&self, enabled: bool) -> Option<&Snapshot> {
        if enabled { self.layout.as_ref() } else { None }
    }

    /// `rolloverLastWorkspace`, at launch: the previous session's live record
    /// becomes the last workspace and the record starts over. A session that
    /// never held a document leaves the standing snapshot alone; one that did
    /// and ended with nothing open clears an automatic one but keeps a pinned one.
    pub fn rollover(&mut self, enabled: bool, now: u64) -> Option<Snapshot> {
        if !enabled {
            return None;
        }
        let folded = self.fold_live(true, now);
        let held = self.session_had_docs;
        self.live.clear();
        self.quit_at = None;
        self.session_had_docs = false;
        match folded {
            Some(s) => {
                self.last = Some(s.clone());
                Some(s)
            }
            None => {
                let keep = self.last.clone().filter(|s| s.pinned || !held);
                if keep.is_none() {
                    self.last = None;
                }
                keep
            }
        }
    }

    /// `saveWorkspaceNow` (never includes a closed window, and keeps the live record).
    pub fn save_workspace_now(&mut self, enabled: bool, now: u64) -> Option<Snapshot> {
        if !enabled {
            return None;
        }
        let s = Snapshot { pinned: true, ..self.fold_live(false, now)? };
        self.last = Some(s.clone());
        Some(s)
    }

    /// `saveLayoutNow` (Save Current Layout): kept apart from the last workspace.
    pub fn save_layout_now(&mut self, enabled: bool, now: u64) -> Option<Snapshot> {
        if !enabled {
            return None;
        }
        let s = Snapshot { pinned: true, ..self.fold_live(false, now)? };
        self.layout = Some(s.clone());
        Some(s)
    }

    pub fn clear_last_workspace(&mut self) {
        self.last = None;
    }

    pub fn clear_saved_layout(&mut self) {
        self.layout = None;
    }
}

/// `buildSnapshot`: windows in order, each document in one window only (the
/// first), at most `MAX_DOCS`, a window left with nothing dropped.
pub fn build_snapshot(windows: Vec<WorkspaceWindow>, saved_at: u64, pinned: bool) -> Option<Snapshot> {
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    let mut docs = Vec::new();
    for w in windows {
        let mut own = Vec::new();
        for d in w.docs {
            if docs.len() >= MAX_DOCS {
                break;
            }
            if !seen.insert(d.path.clone()) {
                continue;
            }
            docs.push(d.clone());
            own.push(d);
        }
        if !own.is_empty() {
            kept.push(WorkspaceWindow { name: w.name, panes: w.panes, docs: own });
        }
        if docs.len() >= MAX_DOCS {
            break;
        }
    }
    if kept.is_empty() { None } else { Some(Snapshot { saved_at, windows: kept, docs, pinned }) }
}

/// "3m ago" for a row (`relativeTime`).
pub fn relative_time(now: u64, ts: u64) -> String {
    let s = now.saturating_sub(ts) / 1000;
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{}m ago", s / 60)
    } else if s < 86400 {
        format!("{}h ago", s / 3600)
    } else {
        format!("{}d ago", s / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_move_a_file_up_and_exports_have_their_own_list() {
        let mut h = HomeData::default();
        h.record_recent("/a", "a", None, 0);
        h.record_recent("/b", "b", None, 1_000);
        assert!(!h.record_save("/a", "a", None, true, 2_000), "an autosave this soon doesn't count");
        assert!(h.record_save("/a", "a", None, false, 3_000));
        assert_eq!(h.recents[0].path, "/a");
        assert!(h.record_save("/b", "b", None, true, 400_000));
        assert!(!h.record_save("/b", "b", None, true, 900_000), "already on top");
        for i in 0..7 {
            h.record_export(&format!("/x{i}"), "x", None, i);
        }
        assert_eq!((h.recent_exports.len(), h.recents.len()), (5, 2));
        h.remove_recent("/x6");
        assert_eq!(h.recent_exports[0].path, "/x5");
    }


    const NOW: u64 = 1_800_000_000_000;

    fn doc(p: &str) -> WorkspaceDoc {
        WorkspaceDoc { path: p.into(), filename: p.rsplit('/').next().unwrap().into(), format: Some("cmir".into()), slot: None }
    }

    fn rdoc(p: &str) -> RecentWorkspaceDoc {
        RecentWorkspaceDoc { path: p.into(), filename: p.rsplit('/').next().unwrap().into(), format: Some("docx".into()) }
    }

    fn report(h: &mut HomeData, id: &str, paths: &[&str], now: u64) {
        h.report_window(true, id, false, None, &paths.iter().map(|p| doc(p)).collect::<Vec<_>>(), now);
    }

    fn paths(s: &Snapshot) -> Vec<&str> {
        s.docs.iter().map(|d| d.path.as_str()).collect()
    }

    #[test]
    fn recents_keep_ten_newest_first_without_repeats() {
        let mut h = HomeData::default();
        for i in 0..12 {
            h.record_recent(&format!("/w/{i}.cmir"), &format!("{i}.cmir"), Some("cmir"), NOW + i);
        }
        assert_eq!(h.recents.len(), 10);
        assert_eq!(h.recents[0].path, "/w/11.cmir");
        // Opening one again moves it up instead of adding it twice.
        h.record_recent("/w/5.cmir", "5.cmir", Some("cmir"), NOW + 100);
        assert_eq!(h.recents[0].path, "/w/5.cmir");
        assert_eq!(h.recents.iter().filter(|r| r.path == "/w/5.cmir").count(), 1);
        // An unnamed or pathless file isn't recorded.
        h.record_recent("/w/x", "", None, NOW);
        h.record_recent("", "x", None, NOW);
        assert_eq!(h.recents.len(), 10);
        h.remove_recent("/w/5.cmir");
        assert!(!h.recents.iter().any(|r| r.path == "/w/5.cmir"));
    }

    #[test]
    fn closing_documents_lists_the_first_highest() {
        let mut h = HomeData::default();
        h.record_closed_docs(&[rdoc("/w/a.docx"), rdoc("/w/b.docx"), rdoc("/w/c.docx")], NOW);
        assert_eq!(h.recents.iter().map(|r| r.filename.as_str()).collect::<Vec<_>>(), ["a.docx", "b.docx", "c.docx"]);
    }

    #[test]
    fn recent_workspaces_need_two_documents_and_dedupe_by_set() {
        let mut h = HomeData::default();
        h.record_recent_workspace(&[rdoc("/w/a.docx")], NOW);
        assert!(h.recent_workspaces.is_empty(), "one document is no workspace");
        h.record_recent_workspace(&[rdoc("/w/b.docx"), rdoc("/w/a.docx")], NOW);
        h.record_recent_workspace(&[rdoc("/w/a.docx"), rdoc("/w/b.docx")], NOW + 5);
        assert_eq!(h.recent_workspaces.len(), 1, "the same set in another order is the same workspace");
        assert_eq!(h.recent_workspaces[0].id, "/w/a.docx /w/b.docx");
        assert_eq!(h.recent_workspaces[0].closed_at, NOW + 5);
        for i in 0..7 {
            h.record_recent_workspace(&[rdoc(&format!("/w/{i}a")), rdoc(&format!("/w/{i}b"))], NOW + 10 + i);
        }
        assert_eq!(h.recent_workspaces.len(), 5);
        h.remove_recent_workspace(&h.recent_workspaces[0].id.clone());
        assert_eq!(h.recent_workspaces.len(), 4);
        h.clear_recents();
        assert!(h.recents.is_empty() && h.recent_workspaces.is_empty());
    }

    #[test]
    fn a_fold_makes_the_last_workspace_and_empties_the_record() {
        let mut h = HomeData::default();
        report(&mut h, "w1", &["/w/a.cmir", "/w/b.cmir"], NOW);
        let s = h.rollover(true, NOW + 10).unwrap();
        assert_eq!(paths(&s), ["/w/a.cmir", "/w/b.cmir"]);
        assert!(!s.pinned);
        assert!(h.live.is_empty() && h.quit_at.is_none() && !h.session_had_docs);
        assert_eq!(h.last_workspace(true), Some(&s));
    }

    #[test]
    fn documents_without_a_path_are_not_recorded() {
        let mut h = HomeData::default();
        h.report_window(true, "w1", false, None, &[WorkspaceDoc { path: String::new(), filename: "Untitled".into(), format: None, slot: None }], NOW);
        assert!(h.live.is_empty() && !h.session_had_docs);
        assert!(h.rollover(true, NOW).is_none());
    }

    #[test]
    fn a_session_that_closed_everything_clears_an_automatic_snapshot() {
        let mut h = HomeData::default();
        report(&mut h, "w1", &["/w/a.cmir"], NOW);
        h.rollover(true, NOW + 1);
        // Next session: a document was open, and everything was closed before quitting.
        report(&mut h, "w1", &["/w/b.cmir"], NOW + 2);
        h.forget_window("w1");
        assert!(h.rollover(true, NOW + 3).is_none());
        assert!(h.last_workspace(true).is_none());
    }

    #[test]
    fn a_session_that_never_held_a_document_leaves_the_snapshot_alone() {
        let mut h = HomeData::default();
        report(&mut h, "w1", &["/w/a.cmir", "/w/b.cmir"], NOW);
        h.rollover(true, NOW + 1);
        // Launched, looked at the Home screen, quit without reopening anything.
        assert_eq!(paths(&h.rollover(true, NOW + 2).unwrap()), ["/w/a.cmir", "/w/b.cmir"]);
        assert_eq!(paths(&h.rollover(true, NOW + 3).unwrap()), ["/w/a.cmir", "/w/b.cmir"], "and again");
        // Once a session has held documents, the next fold is back to face value.
        report(&mut h, "w1", &["/w/c.cmir"], NOW + 4);
        h.forget_window("w1");
        assert!(h.rollover(true, NOW + 5).is_none());
    }

    #[test]
    fn a_pinned_snapshot_survives_an_empty_session_but_not_one_with_documents() {
        let mut h = HomeData::default();
        report(&mut h, "w1", &["/w/a.cmir"], NOW);
        assert!(h.save_workspace_now(true, NOW).unwrap().pinned);
        h.forget_window("w1"); // closed it again before quitting
        let kept = h.rollover(true, NOW + 1).unwrap();
        assert!(kept.pinned && paths(&kept) == ["/w/a.cmir"]);
        report(&mut h, "w1", &["/w/pinned.cmir"], NOW + 2);
        h.save_workspace_now(true, NOW + 2);
        report(&mut h, "w1", &["/w/later.cmir"], NOW + 3);
        let rolled = h.rollover(true, NOW + 4).unwrap();
        assert_eq!(paths(&rolled), ["/w/later.cmir"]);
        assert!(!rolled.pinned);
    }

    #[test]
    fn windows_stay_apart_oldest_first_with_their_names_and_deduped_by_path() {
        let mut h = HomeData::default();
        h.report_window(true, "new", true, Some("Speech"), &[doc("/w/b.cmir"), doc("/w/a.cmir")], NOW + 1_000);
        h.live.get_mut("new").unwrap().opened_at = NOW + 1_000;
        h.report_window(true, "old", false, None, &[doc("/w/a.cmir"), doc("/w/c.cmir")], NOW);
        h.live.get_mut("old").unwrap().opened_at = NOW;
        let s = h.save_workspace_now(true, NOW + 2_000).unwrap();
        // Oldest window first; the shared document belongs to the first window only.
        assert_eq!(s.windows.len(), 2);
        assert_eq!(s.windows[0].docs.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), ["/w/a.cmir", "/w/c.cmir"]);
        assert_eq!(s.windows[1].docs.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), ["/w/b.cmir"]);
        assert_eq!((s.windows[1].name.as_deref(), s.windows[1].panes), (Some("Speech"), true));
        // A window left with nothing after de-duplication is dropped.
        h.report_window(true, "dup", false, None, &[doc("/w/a.cmir")], NOW + 3);
        h.live.get_mut("dup").unwrap().opened_at = NOW + 5_000;
        assert_eq!(h.save_workspace_now(true, NOW + 6_000).unwrap().windows.len(), 2);
    }

    #[test]
    fn a_window_keeps_its_place_when_it_opens_another_document() {
        let mut h = HomeData::default();
        report(&mut h, "first", &["/w/a.cmir"], NOW);
        report(&mut h, "second", &["/w/b.cmir"], NOW + 10);
        report(&mut h, "first", &["/w/a.cmir", "/w/c.cmir"], NOW + 20);
        let s = h.save_workspace_now(true, NOW + 30).unwrap();
        assert_eq!(paths(&s), ["/w/a.cmir", "/w/c.cmir", "/w/b.cmir"]);
    }

    #[test]
    fn slots_and_window_names_survive_a_fold() {
        let mut h = HomeData::default();
        let mut d = doc("/w/a.cmir");
        d.slot = Some(2);
        h.report_window(true, "w", true, None, &[d], NOW);
        h.set_window_name(true, "w", Some("  Round 1 "));
        let s = h.save_workspace_now(true, NOW).unwrap();
        assert_eq!((s.windows[0].docs[0].slot, s.windows[0].name.as_deref()), (Some(2), Some("Round 1")));
        h.set_window_name(true, "w", Some(" "));
        assert_eq!(h.save_workspace_now(true, NOW).unwrap().windows[0].name, None);
    }

    #[test]
    fn closing_every_window_by_hand_still_offers_all_of_them_with_names() {
        let mut h = HomeData::default();
        h.report_window(true, "a", false, Some("Round 1"), &[doc("/w/a.cmir")], NOW - 50_000);
        h.report_window(true, "b", false, Some("Round 2"), &[doc("/w/b.cmir")], NOW - 40_000);
        h.live.get_mut("a").unwrap().opened_at = NOW - 90_000;
        h.live.get_mut("b").unwrap().opened_at = NOW - 80_000;
        h.mark_window_closed("a", NOW - 20_000);
        h.mark_window_closed("b", NOW - 10_000);
        let s = h.rollover(true, NOW).unwrap();
        assert_eq!(s.windows.iter().map(|w| w.name.as_deref()).collect::<Vec<_>>(), [Some("Round 1"), Some("Round 2")]);
    }

    #[test]
    fn a_window_closed_long_before_the_session_ended_stays_out() {
        let mut h = HomeData::default();
        report(&mut h, "gone", &["/w/gone.cmir"], NOW - 3_600_000);
        h.mark_window_closed("gone", NOW - 3_000_000);
        report(&mut h, "kept", &["/w/kept.cmir"], NOW - 1_000);
        // No quit recorded and another window open: nothing is "the end", so the closed one is out.
        assert_eq!(paths(&h.rollover(true, NOW).unwrap()), ["/w/kept.cmir"]);
    }

    #[test]
    fn windows_closed_just_before_a_quit_join_the_ones_open_at_it() {
        let mut h = HomeData::default();
        report(&mut h, "closed", &["/w/closed.cmir"], NOW - 60_000);
        h.live.get_mut("closed").unwrap().opened_at = NOW - 120_000;
        h.mark_window_closed("closed", NOW - 30_000);
        report(&mut h, "open", &["/w/open.cmir"], NOW - 5_000);
        h.mark_app_quitting(NOW - 1_000);
        assert_eq!(paths(&h.rollover(true, NOW).unwrap()), ["/w/closed.cmir", "/w/open.cmir"]);
        // One closed more than the grace period before the quit is left out.
        report(&mut h, "old", &["/w/old.cmir"], NOW);
        h.mark_window_closed("old", NOW + 10_000);
        report(&mut h, "open", &["/w/open.cmir"], NOW + 10 * 60_000);
        h.mark_app_quitting(NOW + 10 * 60_000);
        assert_eq!(paths(&h.rollover(true, NOW + 10 * 60_000).unwrap()), ["/w/open.cmir"]);
    }

    #[test]
    fn a_closed_window_whose_document_an_open_one_holds_is_not_listed_twice() {
        let mut h = HomeData::default();
        report(&mut h, "old", &["/w/a.cmir"], NOW - 60_000);
        h.mark_window_closed("old", NOW - 30_000);
        report(&mut h, "new", &["/w/a.cmir"], NOW - 5_000);
        h.mark_app_quitting(NOW);
        assert_eq!(h.rollover(true, NOW).unwrap().windows.len(), 1);
    }

    #[test]
    fn save_workspace_never_includes_a_closed_window_and_keeps_the_record() {
        let mut h = HomeData::default();
        report(&mut h, "closed", &["/w/closed.cmir"], NOW - 60_000);
        h.mark_window_closed("closed", NOW - 30_000);
        report(&mut h, "open", &["/w/open.cmir"], NOW - 5_000);
        assert_eq!(paths(&h.save_workspace_now(true, NOW).unwrap()), ["/w/open.cmir"]);
        assert_eq!(h.live.len(), 2, "an explicit save doesn't empty the live record");
        let mut empty = HomeData::default();
        assert!(empty.save_workspace_now(true, NOW).is_none());
    }

    #[test]
    fn the_saved_layout_is_separate_from_the_last_workspace() {
        let mut h = HomeData::default();
        report(&mut h, "w", &["/w/a.cmir"], NOW);
        let l = h.save_layout_now(true, NOW).unwrap();
        assert!(l.pinned);
        assert!(h.last_workspace(true).is_none(), "saving a layout leaves the last workspace alone");
        // It survives a session that ends with nothing open, and a later fold doesn't replace it.
        h.forget_window("w");
        h.rollover(true, NOW + 1);
        assert_eq!(h.saved_layout(true), Some(&l));
        report(&mut h, "w", &["/w/other.cmir"], NOW + 2);
        h.rollover(true, NOW + 3);
        assert_eq!(h.saved_layout(true), Some(&l));
        // Saving again replaces it; forgetting removes it.
        report(&mut h, "w", &["/w/new.cmir"], NOW + 4);
        assert_eq!(paths(&h.save_layout_now(true, NOW + 4).unwrap()), ["/w/new.cmir"]);
        h.clear_saved_layout();
        assert!(h.saved_layout(true).is_none());
        // Nothing saved when no saved document is open.
        let mut e = HomeData::default();
        assert!(e.save_layout_now(true, NOW).is_none());
    }

    #[test]
    fn with_the_setting_off_nothing_is_recorded_offered_or_saved() {
        let mut h = HomeData::default();
        h.report_window(false, "w", false, None, &[doc("/w/a.cmir")], NOW);
        assert!(h.live.is_empty());
        report(&mut h, "w", &["/w/a.cmir"], NOW);
        assert!(h.save_workspace_now(false, NOW).is_none() && h.save_layout_now(false, NOW).is_none());
        h.save_workspace_now(true, NOW);
        assert!(h.last_workspace(false).is_none(), "the section is hidden while it is off");
        assert!(h.rollover(false, NOW).is_none());
        assert_eq!(h.live.len(), 1, "and the record is left alone");
    }

    #[test]
    fn stale_entries_and_runaway_snapshots_are_capped() {
        let mut h = HomeData::default();
        report(&mut h, "stale", &["/w/stale.cmir"], NOW - 31 * 24 * 60 * 60 * 1000);
        report(&mut h, "fresh", &["/w/fresh.cmir"], NOW - 1_000);
        assert_eq!(paths(&h.save_workspace_now(true, NOW).unwrap()), ["/w/fresh.cmir"]);
        let many: Vec<String> = (0..200).map(|i| format!("/w/{i}.cmir")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut big = HomeData::default();
        report(&mut big, "w", &refs, NOW);
        assert_eq!(big.save_workspace_now(true, NOW).unwrap().docs.len(), MAX_DOCS);
        // 40 documents across windows are all kept.
        let mut forty = HomeData::default();
        for w in 0..4 {
            let ps: Vec<String> = (0..10).map(|i| format!("/w/{w}-{i}.cmir")).collect();
            let r: Vec<&str> = ps.iter().map(String::as_str).collect();
            report(&mut forty, &format!("w{w}"), &r, NOW + w);
        }
        assert_eq!(forty.save_workspace_now(true, NOW + 10).unwrap().docs.len(), 40);
    }

    #[test]
    fn the_record_round_trips_and_a_corrupt_one_is_empty() {
        let mut h = HomeData::default();
        h.record_recent("/w/a.cmir", "a.cmir", Some("cmir"), NOW);
        report(&mut h, "w", &["/w/a.cmir"], NOW);
        h.save_layout_now(true, NOW);
        assert_eq!(HomeData::from_json(&h.to_json()), h);
        assert_eq!(HomeData::from_json("not json"), HomeData::default());
        assert_eq!(HomeData::from_json("{}"), HomeData::default());
    }

    #[test]
    fn times_read_like_the_desktops() {
        assert_eq!(relative_time(NOW, NOW - 30_000), "just now");
        assert_eq!(relative_time(NOW, NOW - 5 * 60_000), "5m ago");
        assert_eq!(relative_time(NOW, NOW - 3 * 3_600_000), "3h ago");
        assert_eq!(relative_time(NOW, NOW - 2 * 86_400_000), "2d ago");
        assert_eq!(relative_time(NOW, NOW + 5_000), "just now", "a clock that went back");
    }
}
