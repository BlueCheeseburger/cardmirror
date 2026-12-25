//! What moves between the Electron app and this one besides settings and the
//! shared card files: the recent lists, pins, dictionary, save folders,
//! per-document choices and the flow. Each switch sends the whole set, in the
//! Electron app's own shapes; whoever receives it merges it into its own.
//!
//! Merging needs to tell "removed there" from "never had it", because either
//! app can also be opened on its own between switches. So the receiver also
//! keeps each app's set as it was after the last switch (`last-switch.json`):
//! what differs from an app's own is what changed in that app since. The
//! other half is `src/editor/native-carry.ts`; the two have to agree.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cardmirror_core::flowdoc::{new_id, FlowDoc};
use cardmirror_core::home::{self as hm, RecentFile, RecentWorkspace, RecentWorkspaceDoc, Snapshot, WorkspaceDoc, WorkspaceWindow};
use serde_json::{json, Map, Value};

use super::App;
use crate::save_as::SaveLocation;

const BASE: &str = "last-switch.json";
const MAX_PRESETS: usize = 8;
const MAX_UNPINNED: usize = 5;

/// Lists of entries: the field, what tells two entries apart (none: the entry
/// itself), when an entry last changed, and how many are kept.
const LISTS: [(&str, Option<&str>, &[&str], usize); 8] = [
    ("recents", Some("handle"), &["lastOpenedAt"], 10),
    ("exports", Some("handle"), &["lastOpenedAt"], hm::MAX_RECENT_EXPORTS),
    ("workspaces", Some("id"), &["closedAt"], 5),
    ("saveLocations", Some("dir"), &["lastSavedAt", "pinnedAt"], usize::MAX),
    ("flowRecents", Some("path"), &["at"], 12),
    ("pins", None, &[], usize::MAX),
    ("dictionary", None, &[], usize::MAX),
    ("autosaveOff", None, &[], usize::MAX),
];

/// Same content, whatever order the keys are in and however a number is written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

fn same_opt(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// One entry: mine, theirs, and what each was after the last switch. `newer`
/// picks when both changed.
fn pick(mine: Option<&Value>, theirs: Option<&Value>, mine_was: Option<&Value>, theirs_was: Option<&Value>, newer: impl FnOnce(&Value, &Value) -> Value) -> Option<Value> {
    if same_opt(theirs, theirs_was) {
        return mine.cloned();
    }
    if same_opt(mine, mine_was) {
        return theirs.cloned();
    }
    // Both changed: a change beats a removal.
    match (mine, theirs) {
        (Some(m), Some(t)) => Some(newer(m, t)),
        (m, t) => m.or(t).cloned(),
    }
}

/// A list by its keys, in order, each key once.
#[derive(Default)]
struct Entries(Vec<(String, Value)>);

impl Entries {
    fn of(list: &Value, id: Option<&str>) -> Entries {
        let mut e = Entries::default();
        for v in list.as_array().into_iter().flatten() {
            let k = id.map_or(v, |k| &v[k]);
            if let Some(k) = k.as_str().filter(|k| !k.is_empty() && e.get(k).is_none()) {
                e.0.push((k.to_string(), v.clone()));
            }
        }
        e
    }

    fn get(&self, k: &str) -> Option<&Value> {
        self.0.iter().find(|(x, _)| x == k).map(|(_, v)| v)
    }

    fn merge(&self, theirs: &Entries, mine_was: &Entries, theirs_was: &Entries, mut newer: impl FnMut(&Value, &Value) -> Value) -> Entries {
        let index = |e: &'_ Entries| -> HashMap<String, Value> { e.0.iter().cloned().collect() };
        let (m, t, mw, tw) = (index(self), index(theirs), index(mine_was), index(theirs_was));
        let mut out = Entries::default();
        for (k, _) in self.0.iter().chain(theirs.0.iter().filter(|(k, _)| !m.contains_key(k))) {
            if let Some(v) = pick(m.get(k), t.get(k), mw.get(k), tw.get(k), &mut newer) {
                out.0.push((k.clone(), v));
            }
        }
        out
    }

    fn values(self) -> Vec<Value> {
        self.0.into_iter().map(|(_, v)| v).collect()
    }
}

/// Lay or flow reading speed: one choice per file, sent as two lists.
fn speeds(c: &Value) -> Entries {
    let mut e = Entries::default();
    for (field, v) in [("layPaths", "lay"), ("flowPaths", "flow")] {
        for (k, _) in Entries::of(&c[field], None).0 {
            if e.get(&k).is_none() {
                e.0.push((k, v.into()));
            }
        }
    }
    e
}

/// The part of a flow a person would call the flow, comparable.
fn flow_core(f: &Value) -> Option<Value> {
    let mut doc = FlowDoc::from_json(&f["doc"])?.to_json();
    // Which tab is showing isn't a change to the flow.
    doc.as_object_mut()?.remove("activeSheet");
    Some(json!({ "doc": doc, "handle": f["handle"], "dirty": f["dirty"] == true }))
}

/// Both apps had a flow with unsaved changes: this app's own was put with the
/// flow presets under this name, or (none) kept, with the other left there.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowClash(pub Option<String>);

/// Merge what the other app sent into this one's.
pub fn merge(mine: &Value, theirs: &Value, mine_was: &Value, theirs_was: &Value) -> (Value, Option<FlowClash>) {
    let mut out = Map::new();
    for (field, id, times, max) in LISTS {
        let at = |v: &Value| times.iter().filter_map(|t| v[*t].as_f64()).fold(0.0, f64::max);
        let of = |c: &Value| Entries::of(&c[field], id);
        let mut m = of(mine).merge(&of(theirs), &of(mine_was), &of(theirs_was), |a, b| if at(a) > at(b) { a.clone() } else { b.clone() }).values();
        if !times.is_empty() {
            m.sort_by(|a, b| at(b).total_cmp(&at(a)));
        }
        if field == "saveLocations" {
            let (mut pinned, rest): (Vec<Value>, Vec<Value>) = m.into_iter().partition(|e| e["pinnedAt"].is_number());
            pinned.extend(rest.into_iter().take(MAX_UNPINNED));
            m = pinned;
        }
        m.truncate(max);
        out.insert(field.into(), m.into());
    }

    let speed = speeds(mine).merge(&speeds(theirs), &speeds(mine_was), &speeds(theirs_was), |_, b| b.clone());
    for (field, want) in [("layPaths", "lay"), ("flowPaths", "flow")] {
        out.insert(field.into(), speed.0.iter().filter(|(_, v)| *v == want).map(|(k, _)| Value::from(k.as_str())).collect());
    }

    fn one<'a>(c: &'a Value, k: &str) -> Option<&'a Value> {
        c.get(k).filter(|v| !v.is_null())
    }
    let saved = pick(one(mine, "savedLayout"), one(theirs, "savedLayout"), one(mine_was, "savedLayout"), one(theirs_was, "savedLayout"), |a, b| {
        if a["savedAt"].as_f64() > b["savedAt"].as_f64() { a.clone() } else { b.clone() }
    });
    out.insert("savedLayout".into(), saved.unwrap_or_default());

    // A preset edited in both apps is two presets, while there is room.
    let mut extra = Vec::new();
    let of = |c: &Value| Entries::of(&c["flowPresets"], Some("id"));
    let mut presets = of(mine)
        .merge(&of(theirs), &of(mine_was), &of(theirs_was), |a, b| {
            if !same(a, b) {
                let mut b = b.clone();
                b["id"] = new_id().into();
                extra.push(b);
            }
            a.clone()
        })
        .values();
    presets.extend(extra);
    presets.truncate(MAX_PRESETS);

    // The flow.
    let (m, t) = (flow_core(&mine["flow"]), flow_core(&theirs["flow"]));
    let whole = |f: &Option<Value>| f.as_ref().is_some_and(|f| f["dirty"] != true && f["handle"].is_string());
    let mut clash = None;
    let take_theirs = if same_opt(t.as_ref(), flow_core(&theirs_was["flow"]).as_ref()) {
        false // not touched there
    } else if m.is_none() || same_opt(m.as_ref(), flow_core(&mine_was["flow"]).as_ref()) {
        true
    } else if t.is_none() || same_opt(m.as_ref(), t.as_ref()) {
        false
    } else if whole(&m) {
        true // its file has all of it
    } else if whole(&t) {
        false
    } else if presets.len() < MAX_PRESETS {
        let name = mine["flow"]["fileName"].as_str().unwrap_or("");
        let name = name.strip_suffix(".xlsx").or_else(|| name.strip_suffix(".XLSX")).unwrap_or(name);
        let name = format!("{} (kept)", if name.is_empty() { "Untitled flow" } else { name });
        presets.push(json!({ "id": new_id(), "name": name, "doc": mine["flow"]["doc"] }));
        clash = Some(FlowClash(Some(name)));
        true
    } else {
        clash = Some(FlowClash(None));
        false
    };
    out.insert("flow".into(), if take_theirs { theirs["flow"].clone() } else { mine["flow"].clone() });
    out.insert("flowPresets".into(), presets.into());
    out.insert("layout".into(), theirs["layout"].clone());
    (out.into(), clash)
}

// ---------- the Electron app's shapes ----------

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn ms(v: &Value) -> u64 {
    v.as_f64().unwrap_or(0.0).max(0.0) as u64
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn texts(v: &Value) -> Vec<String> {
    list(v).filter_map(text).collect()
}

fn recents_out(v: &[RecentFile]) -> Value {
    v.iter().map(|r| json!({ "handle": r.path, "filename": r.filename, "format": r.format, "lastOpenedAt": r.last_opened_at })).collect()
}

fn recents_in(v: &Value) -> Vec<RecentFile> {
    list(v).filter_map(|r| Some(RecentFile { path: text(&r["handle"])?, filename: text(&r["filename"])?, format: text(&r["format"]), last_opened_at: ms(&r["lastOpenedAt"]) })).collect()
}

fn snapshot_out(s: &Snapshot) -> Value {
    let doc = |d: &WorkspaceDoc| json!({ "path": d.path, "filename": d.filename, "format": d.format, "slot": d.slot.map(|s| format!("slot{}", s + 1)) });
    let docs = |v: &[WorkspaceDoc]| v.iter().map(doc).collect::<Vec<_>>();
    let windows: Vec<Value> = s.windows.iter().map(|w| json!({ "name": w.name, "mode": if w.panes { "panes" } else { "windows" }, "docs": docs(&w.docs) })).collect();
    json!({ "savedAt": s.saved_at, "windows": windows, "docs": docs(&s.docs), "pinned": s.pinned })
}

fn snapshot_in(v: &Value) -> Option<Snapshot> {
    let doc = |d: &Value| {
        let slot = d["slot"].as_str().and_then(|s| s.strip_prefix("slot")).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=3).contains(n)).map(|n| n - 1);
        Some(WorkspaceDoc { path: text(&d["path"])?, filename: text(&d["filename"])?, format: text(&d["format"]), slot })
    };
    let windows = list(&v["windows"]).map(|w| WorkspaceWindow { name: text(&w["name"]), panes: w["mode"] == "panes", docs: list(&w["docs"]).filter_map(doc).collect() }).collect();
    hm::build_snapshot(windows, ms(&v["savedAt"]), v["pinned"] == true)
}

/// Each app's set after the last switch: (this app's, the Electron app's).
fn read_base(dir: &Path) -> (Value, Value) {
    let v: Value = std::fs::read(dir.join(BASE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    (v["native"].clone(), v["electron"].clone())
}

impl App {
    /// This app's set as it is now.
    pub(super) fn carry_out(&self) -> Value {
        let h = &self.home_data;
        let s = &self.settings;
        let workspaces: Vec<Value> = h
            .recent_workspaces
            .iter()
            .map(|w| json!({ "id": w.id, "closedAt": w.closed_at, "docs": w.docs.iter().map(|d| json!({ "handle": d.path, "filename": d.filename, "format": d.format })).collect::<Vec<_>>() }))
            .collect();
        let folders: Vec<Value> = s.save_locations.items.iter().map(|l| json!({ "dir": l.dir, "lastSavedAt": l.last_saved_at, "pinnedAt": l.pinned_at })).collect();
        let paths = |m: &std::collections::BTreeMap<String, bool>, want: bool| m.iter().filter(|(_, v)| **v == want).map(|(k, _)| k.clone()).collect::<Vec<_>>();
        let mut c = json!({
            "recents": recents_out(&h.recents),
            "exports": recents_out(&h.recent_exports),
            "workspaces": workspaces,
            "savedLayout": h.layout.as_ref().map(snapshot_out),
            "pins": s.file_search_pins,
            "saveLocations": folders,
            "dictionary": s.user_dictionary,
            "autosaveOff": paths(&s.autosave_paths, false),
            "layPaths": paths(&s.lay_paths, true),
            "flowPaths": paths(&s.lay_paths, false),
            "layout": self.open_windows().as_ref().map(snapshot_out),
        });
        let flow = self.flows.json();
        for (to, from) in [("flow", "flow"), ("flowRecents", "recents"), ("flowPresets", "presets")] {
            c[to] = flow[from].clone();
        }
        c
    }

    /// Save what a switch brought, then the record of it. In this order: had
    /// the app ended with the record alone, everything it brought would look
    /// removed here, and the way back would remove it there too.
    pub(super) fn keep_carried(&mut self, frame: &mut eframe::Frame) {
        let Some((file, base)) = self.switching.base.take() else { return };
        self.flows.store();
        self.save_home();
        if let Some(storage) = frame.storage_mut() {
            eframe::App::save(self, storage);
            storage.flush();
        }
        let _ = crate::persist::write_atomic(&file, base.as_bytes());
    }

    /// Merge what the Electron app sent into this app's own. Returns the
    /// windows it had open.
    pub(super) fn carry_in(&mut self, theirs: &Value, dir: &Path) -> Option<Snapshot> {
        let mine = self.carry_out();
        let (mine_was, theirs_was) = read_base(dir);
        let (c, clash) = merge(&mine, theirs, &mine_was, &theirs_was);

        let h = &mut self.home_data;
        h.recents = recents_in(&c["recents"]);
        h.recent_exports = recents_in(&c["exports"]);
        h.recent_workspaces = list(&c["workspaces"])
            .filter_map(|w| {
                let docs = list(&w["docs"]).filter_map(|d| Some(RecentWorkspaceDoc { path: text(&d["handle"])?, filename: text(&d["filename"])?, format: text(&d["format"]) })).collect();
                Some(RecentWorkspace { id: text(&w["id"])?, docs, closed_at: ms(&w["closedAt"]) })
            })
            .collect();
        h.layout = snapshot_in(&c["savedLayout"]);
        // The File menu's list is its own: the merged one, then what else it had.
        let mut menu: Vec<PathBuf> = h.recents.iter().map(|r| PathBuf::from(&r.path)).collect();
        menu.extend(self.settings.recent.iter().filter(|p| !menu.contains(p)).cloned().collect::<Vec<_>>());
        menu.truncate(12);

        let s = &mut self.settings;
        s.recent = menu;
        s.file_search_pins = texts(&c["pins"]);
        s.save_locations.items =
            list(&c["saveLocations"]).filter_map(|l| Some(SaveLocation { dir: text(&l["dir"])?, last_saved_at: ms(&l["lastSavedAt"]), pinned_at: l["pinnedAt"].is_number().then(|| ms(&l["pinnedAt"])) })).collect();
        let words = texts(&c["dictionary"]);
        if words != s.user_dictionary {
            s.user_dictionary = words;
            self.speller = None;
        }
        s.autosave_paths.retain(|_, on| *on);
        s.autosave_paths.extend(texts(&c["autosaveOff"]).into_iter().map(|p| (p, false)));
        s.lay_paths = texts(&c["flowPaths"]).into_iter().map(|p| (p, false)).chain(texts(&c["layPaths"]).into_iter().map(|p| (p, true))).collect();
        self.flows.take_json(&json!({ "flow": c["flow"], "recents": c["flowRecents"], "presets": c["flowPresets"] }));

        let windows = snapshot_in(&theirs["layout"]);
        let mut theirs = theirs.clone();
        theirs["layout"] = Value::Null;
        // As this app holds it now, so a later look finds only real changes.
        let mut mine = self.carry_out();
        mine["layout"] = Value::Null;
        self.switching.base = Some((dir.join(BASE), json!({ "electron": theirs, "native": mine }).to_string()));

        if let Some(FlowClash(kept)) = clash {
            let body = match kept {
                Some(name) => format!("You had unsaved flows in both apps. The one from CardMirror is open; the one from here is under New flow as \u{201c}{name}\u{201d}."),
                None => "You had unsaved flows in both apps. The one from here is open; the other is still in CardMirror.".into(),
            };
            self.notice(super::notices::Level::Warning, "Two unsaved flows", &body, "flow-clash", None);
        }
        windows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recent(p: &str, at: u64) -> Value {
        json!({ "handle": p, "filename": &p[1..], "format": "docx", "lastOpenedAt": at })
    }

    fn doc(t: &str) -> Value {
        json!({ "v": 1, "sheets": [{ "id": "s1", "name": "Case", "side": "aff", "rows": 100, "cells": { "0:0": { "text": t } }, "arrows": [{ "id": "a", "fx1": 0, "fy1": 0.5, "fx2": 1, "fy2": 1 }] }], "activeSheet": "s1" })
    }

    fn flow(t: &str) -> Value {
        json!({ "doc": doc(t), "fileName": null, "handle": null, "dirty": true, "autosave": true, "foreign": false, "coflow": null })
    }

    const NONE: Value = Value::Null;

    #[test]
    fn the_first_switch_keeps_what_both_had() {
        let (c, _) = merge(
            &json!({ "dictionary": ["mine"], "recents": [recent("/a", 1)] }),
            &json!({ "dictionary": ["theirs"], "recents": [recent("/a", 5), recent("/b", 3)], "pins": ["/p"] }),
            &NONE,
            &NONE,
        );
        assert_eq!(c["dictionary"], json!(["mine", "theirs"]));
        assert_eq!(c["recents"], json!([recent("/a", 5), recent("/b", 3)]));
        assert_eq!(c["pins"], json!(["/p"]));
    }

    #[test]
    fn removals_carry_and_additions_here_stay() {
        let was = json!({ "dictionary": ["a", "b", "c"], "pins": ["/x"], "autosaveOff": ["/off"], "layPaths": ["/a"], "flowPaths": ["/b"] });
        let mut mine = was.clone();
        mine["dictionary"] = json!(["a", "b", "c", "here"]);
        let (c, _) = merge(&mine, &json!({ "dictionary": ["a", "c", "there"], "pins": [], "autosaveOff": [], "layPaths": ["/b"], "flowPaths": ["/a"] }), &was, &was);
        assert_eq!(c["dictionary"], json!(["a", "c", "here", "there"]));
        assert_eq!((&c["pins"], &c["autosaveOff"]), (&json!([]), &json!([])));
        assert_eq!((&c["layPaths"], &c["flowPaths"]), (&json!(["/b"]), &json!(["/a"])));
        // Removed here, untouched there.
        let was = json!({ "dictionary": ["a", "b"] });
        assert_eq!(merge(&json!({ "dictionary": ["a"] }), &was, &was, &was).0["dictionary"], json!(["a"]));
    }

    #[test]
    fn unsaved_flow_work_replaces_the_copy_handed_over() {
        let was = json!({ "flow": flow("old") });
        let (c, clash) = merge(&was, &json!({ "flow": flow("worked on") }), &was, &was);
        assert_eq!((&c["flow"], clash), (&flow("worked on"), None));
        assert_eq!(merge(&was, &json!({ "flow": null }), &was, &was).0["flow"], NONE, "closed there, closed here");
        // Untouched there (only another tab showing): the newer one here stays.
        let mut looked = flow("old");
        looked["doc"]["activeSheet"] = "x".into();
        let (c, clash) = merge(&json!({ "flow": flow("mine") }), &json!({ "flow": looked }), &was, &was);
        assert_eq!((&c["flow"], clash), (&flow("mine"), None));
    }

    #[test]
    fn two_unsaved_flows_are_both_kept() {
        let was = json!({ "flow": flow("old") });
        let mut mine = flow("mine");
        mine["fileName"] = "Round 1.xlsx".into();
        let (c, clash) = merge(&json!({ "flow": mine }), &json!({ "flow": flow("theirs") }), &was, &was);
        assert_eq!(c["flow"], flow("theirs"));
        assert_eq!((&c["flowPresets"][0]["name"], &c["flowPresets"][0]["doc"]), (&json!("Round 1 (kept)"), &doc("mine")));
        assert_eq!(clash, Some(FlowClash(Some("Round 1 (kept)".into()))));
        let full: Vec<Value> = (0..8).map(|i| json!({ "id": format!("p{i}"), "name": "P", "doc": doc("p") })).collect();
        let (c, clash) = merge(&json!({ "flow": flow("mine"), "flowPresets": full }), &json!({ "flow": flow("theirs") }), &was, &was);
        assert_eq!((&c["flow"], clash), (&flow("mine"), Some(FlowClash(None))));
        // One whose file has all of it gives way.
        let mut saved = flow("mine");
        (saved["dirty"], saved["handle"]) = (false.into(), "/f.xlsx".into());
        let (c, clash) = merge(&json!({ "flow": saved }), &json!({ "flow": flow("theirs") }), &NONE, &NONE);
        assert_eq!((&c["flow"], clash), (&flow("theirs"), None));
    }

    #[test]
    fn a_flow_means_the_same_in_both_apps() {
        // Whole numbers come back from this app as 1.0; that isn't a change.
        let there = flow("x");
        let here = json!({ "doc": FlowDoc::from_json(&there["doc"]).unwrap().to_json(), "handle": null, "dirty": true });
        assert!(same_opt(flow_core(&there).as_ref(), flow_core(&here).as_ref()));
        assert!(same(&json!({ "a": 1, "b": [2] }), &json!({ "b": [2.0], "a": 1.0 })) && !same(&json!({ "a": 1 }), &json!({ "a": 1, "b": null })));
    }

    #[test]
    fn windows_and_panes_round_trip() {
        let v = json!({
            "savedAt": 7,
            "windows": [
                { "name": "Round 1", "mode": "panes", "docs": [{ "path": "/a.cmir", "filename": "a.cmir", "format": "cmir", "slot": "slot3" }] },
                { "name": null, "mode": "windows", "docs": [{ "path": "/b.docx", "filename": "b.docx", "format": "docx", "slot": null }] }
            ],
            "docs": [
                { "path": "/a.cmir", "filename": "a.cmir", "format": "cmir", "slot": "slot3" },
                { "path": "/b.docx", "filename": "b.docx", "format": "docx", "slot": null }
            ],
            "pinned": true
        });
        let s = snapshot_in(&v).unwrap();
        assert_eq!((s.windows[0].panes, s.windows[0].docs[0].slot, s.windows[1].panes), (true, Some(2), false));
        assert_eq!(snapshot_out(&s), v);
        assert_eq!(recents_out(&recents_in(&json!([recent("/a", 1), { "handle": null, "filename": "web" }]))), json!([recent("/a", 1)]));
    }
}
