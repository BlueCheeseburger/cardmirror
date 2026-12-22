//! Undo / redo for co-editing sessions (`undo-guard.ts`, container-safe).
//!
//! A CRDT undo of a step that CREATED a container (Enter in the middle of a
//! tag, inserting a card) deletes that container, and a container delete
//! takes every concurrent edit inside it: a partner typing in the half you
//! just split off would lose their text. So the undo works after the fact:
//!
//!  - a ledger marks a container (by its heading id) PARTNER-TOUCHED when a
//!    remote import creates or changes it, and clears the mark when one of
//!    OUR edits creates or deletes it (the intent covers whatever the partner
//!    did by then);
//!  - after an undo lands, any heading id that vanished and was
//!    partner-touched blocks the step: the document is put back with a write
//!    the manager doesn't record (`SKIP_ORIGIN`) and the undo carries on with
//!    the step before it (a skip), up to [`MAX_SKIPS`];
//!  - a blocked REDO is reversed (an undo of the redo) and explained;
//!  - container-creating and -deleting edits get an undo step of their own,
//!    so a skipped step doesn't drag along the typing that shared its second.
//!
//!  - a container that first came from a partner was made by no step of ours,
//!    so an undo that takes one away took it as collateral: it is written
//!    back where it stood and the rest of the undo stays.
//!
//! Text-only steps never remove a container and are never touched.

use crate::collab::{move_child, purge_hollow, read_doc, reorder_moves, update_doc};
use loro::{undo::UndoItemMeta, LoroDoc, LoroValue, UndoManager};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

pub const SKIP_ORIGIN: &str = "cm-undo-skip";
pub const MAX_SKIPS: usize = 25;
const MERGE_INTERVAL_MS: i64 = 1000;
/// Undo steps a session keeps (`SESSION_MAX_UNDO_STEPS`).
const MAX_STEPS: usize = 400;
/// The most moves one reorder may make and still be undoable.
pub const MAX_REORDER_MOVES: usize = 300;

pub fn reorder_too_large(moves: usize) -> String {
    format!("That reorder moved {moves} items, more than a session can undo at once ({MAX_REORDER_MOVES}). It was applied, but Undo won\u{2019}t reverse it.")
}

pub const UNDO_BLOCKED: &str = "Can't undo that here \u{2014} a partner has edited the card it would remove.";
pub const REDO_BLOCKED: &str = "Can't redo that here \u{2014} a partner has edited the card it would remove.";

pub fn skipped_message(n: usize) -> String {
    if n == 1 {
        "Skipped one undo step \u{2014} a partner has edited the card it would remove.".into()
    } else {
        format!("Skipped {n} undo steps \u{2014} a partner has edited the cards they would remove.")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing on the stack.
    Nothing,
    /// The step stood, after `skipped` blocked steps.
    Done { skipped: usize },
    /// Reversed: a partner has edited what it would remove.
    Blocked,
}

/// heading id -> fingerprint of the container that carries it.
pub type Fingerprints = HashMap<String, String>;

fn text_of(n: &Value, out: &mut String) {
    if let Some(t) = n.get("text").and_then(Value::as_str) {
        out.push_str(t);
    }
    for c in n.get("content").and_then(Value::as_array).into_iter().flatten() {
        text_of(c, out);
    }
}

const HEADINGS: [&str; 5] = ["pocket", "hat", "block", "tag", "analytic"];

fn visit(n: &Value, parent: Option<&Value>, out: &mut Fingerprints) {
    let ty = n.get("type").and_then(Value::as_str).unwrap_or("");
    if HEADINGS.contains(&ty) {
        if let Some(id) = n.get("attrs").and_then(|a| a.get("id")).and_then(Value::as_str).filter(|i| !i.is_empty()) {
            let c = if matches!(ty, "tag" | "analytic") { parent.unwrap_or(n) } else { n };
            let mut t = String::new();
            text_of(c, &mut t);
            let cty = c.get("type").and_then(Value::as_str).unwrap_or("");
            let cnt = c.get("content").and_then(Value::as_array).map_or(0, Vec::len);
            out.insert(id.to_string(), format!("{cty}|{cnt}|{t}"));
        }
    }
    for c in n.get("content").and_then(Value::as_array).into_iter().flatten() {
        visit(c, Some(n), out);
    }
}

pub fn fingerprints(pm: &Value) -> Fingerprints {
    let mut out = Fingerprints::new();
    visit(pm, None, &mut out);
    out
}

/// The heading id of a top-level node: a heading's own, a card's tag's.
fn head_id(n: &Value) -> Option<&str> {
    let heading = |n: &Value| n["type"].as_str().is_some_and(|t| HEADINGS.contains(&t));
    let head = if heading(n) { n } else { n["content"].get(0).filter(|h| heading(h))? };
    head["attrs"]["id"].as_str().filter(|i| !i.is_empty())
}

/// `after` with the top-level containers `ids` of `before` written back, each
/// after its nearest earlier sibling that is still there. None when one of
/// them wasn't at the top level.
fn rescue(before: &Value, after: &Value, ids: &HashSet<&str>) -> Option<Value> {
    let kids = before["content"].as_array()?;
    let mut out = after.clone();
    let now = out["content"].as_array_mut()?;
    let mut found = 0;
    for (i, k) in kids.iter().enumerate() {
        if !head_id(k).is_some_and(|id| ids.contains(id)) {
            continue;
        }
        found += 1;
        let at = kids[..i].iter().rev().filter_map(head_id).find_map(|id| now.iter().position(|n| head_id(n) == Some(id))).map_or(0, |p| p + 1);
        now.insert(at, k.clone());
    }
    (found == ids.len()).then_some(out)
}

pub struct CollabUndo {
    um: UndoManager,
    prev: Fingerprints,
    touched: HashSet<String>,
    /// Containers a partner made.
    created: HashSet<String>,
    /// Redo steps at the bottom of the stack that must not run: they belong to
    /// undos that didn't stand (the manager can't drop them alone).
    dead_redo: usize,
    /// The next local edit starts its own step too (it follows an isolated one).
    isolate_next: bool,
    /// The group the steps being recorded belong to; 0 = none. A reorder is one
    /// step per move (Loro can't undo a step holding two), undone together.
    group: Arc<AtomicI64>,
    groups: i64,
}

impl CollabUndo {
    pub fn new(doc: &LoroDoc) -> Self {
        let mut um = UndoManager::new(doc);
        um.set_merge_interval(MERGE_INTERVAL_MS);
        um.set_max_undo_steps(MAX_STEPS);
        um.add_exclude_origin_prefix(SKIP_ORIGIN);
        let group = Arc::new(AtomicI64::new(0));
        let g = group.clone();
        um.set_on_push(Some(Box::new(move |_, _, _| {
            let mut m = UndoItemMeta::new();
            m.set_value(LoroValue::I64(g.load(Ordering::SeqCst)));
            m
        })));
        let prev = read_doc(doc).map(|v| fingerprints(&v)).unwrap_or_default();
        CollabUndo { um, prev, touched: HashSet::new(), created: HashSet::new(), dead_redo: 0, isolate_next: false, group, groups: 0 }
    }

    pub fn can_undo(&self) -> bool {
        self.um.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.um.redo_count() > self.dead_redo
    }

    /// The document took remote operations: anything they created or changed
    /// is the partner's now.
    pub fn remote_applied(&mut self, doc: &LoroDoc) {
        let Some(pm) = read_doc(doc) else { return };
        let now = fingerprints(&pm);
        for (id, fp) in &now {
            if self.prev.get(id) != Some(fp) {
                self.touched.insert(id.clone());
            }
            if !self.prev.contains_key(id) {
                self.created.insert(id.clone());
            }
        }
        self.touched.retain(|id| now.contains_key(id));
        self.created.retain(|id| now.contains_key(id));
        self.prev = now;
    }

    /// Write one of OUR edits (`pm` is the whole new document) and record it.
    /// An edit that creates or deletes a container is its own undo step, and
    /// so is the one right after it. Says so when it was a reorder too large
    /// to undo.
    pub fn local_edit(&mut self, doc: &LoroDoc, pm: &Value) -> Option<String> {
        let moves = reorder_moves(doc, pm);
        if !moves.is_empty() {
            let big = moves.len() > MAX_REORDER_MOVES;
            self.groups += 1;
            self.group.store(self.groups, Ordering::SeqCst);
            self.um.set_merge_interval(0);
            for &(from, to) in &moves {
                if big {
                    doc.set_next_commit_origin(SKIP_ORIGIN);
                }
                move_child(doc, from, to);
                doc.commit();
            }
            self.group.store(0, Ordering::SeqCst);
            self.um.set_merge_interval(MERGE_INTERVAL_MS);
            self.isolate_next = true;
            self.write(doc, pm);
            return big.then(|| reorder_too_large(moves.len()));
        }
        self.write(doc, pm);
        None
    }

    fn write(&mut self, doc: &LoroDoc, pm: &Value) {
        let want = fingerprints(pm);
        let structural = want.len() != self.prev.len() || want.keys().any(|k| !self.prev.contains_key(k));
        let isolate = structural || self.isolate_next;
        if isolate {
            self.um.set_merge_interval(0);
        }
        update_doc(doc, pm);
        doc.commit();
        if isolate {
            self.um.set_merge_interval(MERGE_INTERVAL_MS);
        }
        self.isolate_next = structural;
        // Our own create / delete covers whatever a partner did by then.
        for id in want.keys().filter(|k| !self.prev.contains_key(*k)).chain(self.prev.keys().filter(|k| !want.contains_key(*k))) {
            self.touched.remove(id);
            self.created.remove(id);
        }
        // A new edit empties the redo stack.
        self.dead_redo = self.dead_redo.min(self.um.redo_count());
        // Text typed into a container we hold stays ours: only remote imports mark it.
        self.prev = want;
    }

    pub fn undo(&mut self, doc: &LoroDoc) -> Outcome {
        self.step(doc, false)
    }

    pub fn redo(&mut self, doc: &LoroDoc) -> Outcome {
        self.step(doc, true)
    }

    /// Undo or redo one thing the user did: a step, or every step of a reorder.
    fn pop(&mut self, doc: &LoroDoc, redo: bool) -> bool {
        let top = |um: &UndoManager| match if redo { um.top_redo_value() } else { um.top_undo_value() } {
            Some(LoroValue::I64(g)) => g,
            _ => 0,
        };
        let g = top(&self.um);
        // The steps it leaves on the other stack belong together too.
        self.group.store(g, Ordering::SeqCst);
        let mut ran = false;
        loop {
            let ok = if redo { self.um.redo() } else { self.um.undo() };
            if !matches!(ok, Ok(true)) {
                break;
            }
            ran = true;
            purge_hollow(doc, SKIP_ORIGIN);
            let more = if redo { self.can_redo() } else { self.um.can_undo() };
            if g == 0 || !more || top(&self.um) != g {
                break;
            }
        }
        self.group.store(0, Ordering::SeqCst);
        ran
    }

    fn step(&mut self, doc: &LoroDoc, redo: bool) -> Outcome {
        let mut skipped = 0usize;
        loop {
            let can = if redo { self.can_redo() } else { self.um.can_undo() };
            if !can {
                return if skipped > 0 { Outcome::Done { skipped } } else { Outcome::Nothing };
            }
            let before_pm = read_doc(doc);
            if !self.pop(doc, redo) {
                return if skipped > 0 { Outcome::Done { skipped } } else { Outcome::Nothing };
            }
            let Some(after_pm) = read_doc(doc) else { return Outcome::Nothing };
            let after = fingerprints(&after_pm);
            let vanished: Vec<&String> = self.prev.keys().filter(|k| !after.contains_key(*k)).collect();
            if !vanished.iter().any(|id| self.touched.contains(*id)) {
                for id in &vanished {
                    self.touched.remove(*id);
                }
                self.prev = after;
                return Outcome::Done { skipped };
            }
            if redo {
                // Reverse it (an undo of the redo); the step stays on the redo stack.
                self.pop(doc, false);
                self.prev = read_doc(doc).map(|v| fingerprints(&v)).unwrap_or_default();
                return Outcome::Blocked;
            }
            // Only things a partner made: put them back and keep the undo. Its
            // redo would make a second copy of them.
            let lost: HashSet<&str> = vanished.iter().filter(|id| self.touched.contains(**id)).map(|id| id.as_str()).collect();
            if lost.iter().all(|id| self.created.contains(*id)) {
                if let Some(pm) = before_pm.as_ref().and_then(|b| rescue(b, &after_pm, &lost)) {
                    doc.set_next_commit_origin(SKIP_ORIGIN);
                    update_doc(doc, &pm);
                    doc.commit();
                    self.dead_redo = self.um.redo_count();
                    self.prev = fingerprints(&pm);
                    return Outcome::Done { skipped };
                }
            }
            // Put the document back with a write the manager doesn't record,
            // drop the step and go on to the one before it.
            if let Some(b) = &before_pm {
                doc.set_next_commit_origin(SKIP_ORIGIN);
                update_doc(doc, b);
                doc.commit();
            }
            self.dead_redo = self.um.redo_count();
            self.prev = read_doc(doc).map(|v| fingerprints(&v)).unwrap_or_default();
            skipped += 1;
            if skipped >= MAX_SKIPS {
                return Outcome::Blocked;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collab::{config_text_style, doc_from_pm_json, pm_doc_json};
    use crate::model::{Kind, Para};
    use crate::{Doc, Marks, Pos};

    fn pair() -> (LoroDoc, LoroDoc, Doc) {
        let d = Doc::new(vec![Para::text_para(Kind::Tag, "Alpha tag"), Para::text_para(Kind::Normal, "body one")]);
        let a = LoroDoc::new();
        a.set_peer_id(1).unwrap();
        config_text_style(&a);
        update_doc(&a, &pm_doc_json(&d));
        a.commit();
        let b = LoroDoc::new();
        b.set_peer_id(2).unwrap();
        config_text_style(&b);
        b.import(&a.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        (a, b, d)
    }

    fn sync(a: &LoroDoc, b: &LoroDoc) {
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
    }

    fn texts(d: &LoroDoc) -> Vec<String> {
        doc_from_pm_json(&read_doc(d).unwrap()).paras.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn plain_text_undo_works_beside_a_partners_edit() {
        let (a, b, mut da) = pair();
        let mut ua = CollabUndo::new(&a);
        let mut ub = CollabUndo::new(&b);
        da.insert_text(Pos::new(1, 0), "mine ", &Marks::default());
        ua.local_edit(&a, &pm_doc_json(&da));
        // The partner edits another paragraph.
        let mut db = doc_from_pm_json(&read_doc(&b).unwrap());
        db.insert_text(Pos::new(0, 0), "B: ", &Marks::default());
        ub.local_edit(&b, &pm_doc_json(&db));
        sync(&a, &b);
        ua.remote_applied(&a);
        assert_eq!(ua.undo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(texts(&a), ["B: Alpha tag", "body one"]);
    }

    #[test]
    fn undoing_a_split_is_skipped_when_a_partner_typed_in_the_new_half() {
        let (a, b, mut da) = pair();
        let mut ua = CollabUndo::new(&a);
        let mut ub = CollabUndo::new(&b);
        // A makes a new card (a container-creating step) ...
        let mut p = Para::text_para(Kind::Tag, "New card");
        p.id = Some("new-card-id".into());
        da.paras.push(p);
        da.paras.push(Para::text_para(Kind::Normal, "new body"));
        ua.local_edit(&a, &pm_doc_json(&da));
        sync(&a, &b);
        ub.remote_applied(&b);
        // ... B types in it.
        let mut db = doc_from_pm_json(&read_doc(&b).unwrap());
        let at = db.paras.iter().position(|p| p.text() == "new body").unwrap();
        db.insert_text(Pos::new(at, 0), "B was here ", &Marks::default());
        ub.local_edit(&b, &pm_doc_json(&db));
        sync(&a, &b);
        ua.remote_applied(&a);
        // A undoes: the step would delete B's text, so it is skipped and nothing is lost.
        let out = ua.undo(&a);
        assert_eq!(out, Outcome::Done { skipped: 1 });
        assert!(texts(&a).iter().any(|t| t.contains("B was here")), "{:?}", texts(&a));
        sync(&a, &b);
        assert!(texts(&b).iter().any(|t| t.contains("B was here")));
    }

    /// A reorder is one step that undoes exactly, even when a partner has
    /// deleted one of the cards meanwhile; nobody is left an unreadable room.
    #[test]
    fn undoing_a_reorder_loses_no_cards() {
        let card = |n: &str| {
            let mut t = Para::text_para(Kind::Tag, n);
            t.id = Some(format!("id-{n}"));
            [t, Para::text_para(Kind::Normal, &format!("body {n}"))]
        };
        let order = |l: &[&str]| Doc::new(l.iter().flat_map(|n| card(n)).collect());
        let tags = |d: &LoroDoc| texts(d).into_iter().filter(|t| !t.starts_with("body")).collect::<Vec<_>>();
        let names = ["m", "c", "z", "a", "k", "b", "y"];
        let a = LoroDoc::new();
        a.set_peer_id(1).unwrap();
        config_text_style(&a);
        update_doc(&a, &pm_doc_json(&order(&names)));
        a.commit();
        let b = LoroDoc::new();
        b.set_peer_id(2).unwrap();
        config_text_style(&b);
        sync(&a, &b);
        let mut ua = CollabUndo::new(&a);
        let mut sorted = names;
        sorted.sort();
        ua.local_edit(&a, &pm_doc_json(&order(&sorted)));
        assert_eq!(tags(&a), sorted);
        assert_eq!(ua.undo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(tags(&a), names);
        assert_eq!(ua.redo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(tags(&a), sorted);
        // A partner deletes one of the moved cards, then the undo.
        sync(&a, &b);
        let left: Vec<&str> = sorted.iter().copied().filter(|n| *n != "k").collect();
        update_doc(&b, &pm_doc_json(&order(&left)));
        b.commit();
        sync(&a, &b);
        ua.remote_applied(&a);
        ua.undo(&a);
        sync(&a, &b);
        let (mut x, y) = (tags(&a), tags(&b));
        assert_eq!(x, y);
        x.sort();
        for n in left {
            assert!(x.iter().any(|t| t == n), "{n} is gone: {x:?}");
        }
    }

    #[test]
    fn a_partners_card_an_undo_took_goes_back_where_it_was() {
        let card = |id: &str| serde_json::json!({"type": "card", "content": [{"type": "tag", "attrs": {"id": id}}]});
        let doc = |ids: &[&str]| serde_json::json!({"type": "doc", "content": ids.iter().map(|i| card(i)).collect::<Vec<_>>()});
        let before = doc(&["a", "b", "theirs", "theirs2", "c"]);
        let want = HashSet::from(["theirs", "theirs2"]);
        // The undo moved `a` last and dropped `b`.
        assert_eq!(rescue(&before, &doc(&["c", "a"]), &want), Some(doc(&["c", "a", "theirs", "theirs2"])));
        assert_eq!(rescue(&before, &doc(&["c"]), &want), Some(doc(&["theirs", "theirs2", "c"])));
        assert_eq!(rescue(&before, &doc(&["c"]), &HashSet::from(["nested"])), None);
    }

    #[test]
    fn a_step_that_was_skipped_cannot_be_redone() {
        let (a, b, mut da) = pair();
        let mut ua = CollabUndo::new(&a);
        da.insert_text(Pos::new(1, 0), "first ", &Marks::default());
        ua.local_edit(&a, &pm_doc_json(&da));
        let mut p = Para::text_para(Kind::Tag, "New card");
        p.id = Some("new-card-id".into());
        da.paras.push(p);
        da.paras.push(Para::text_para(Kind::Normal, "new body"));
        ua.local_edit(&a, &pm_doc_json(&da));
        sync(&a, &b);
        let mut db = doc_from_pm_json(&read_doc(&b).unwrap());
        db.insert_text(Pos::new(3, 0), "B was here ", &Marks::default());
        update_doc(&b, &pm_doc_json(&db));
        b.commit();
        sync(&a, &b);
        ua.remote_applied(&a);
        // The new card's step is skipped, the typing before it is undone.
        assert_eq!(ua.undo(&a), Outcome::Done { skipped: 1 });
        let all = |t: &str| ["Alpha tag", t, "New card", "B was here new body"].map(String::from);
        assert_eq!(texts(&a), all("body one"));
        // Redo brings back the typing, and has nothing more to do.
        assert_eq!(ua.redo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(texts(&a), all("first body one"));
        assert_eq!(ua.redo(&a), Outcome::Nothing);
        assert_eq!(texts(&a), all("first body one"));
    }

    #[test]
    fn undoing_your_own_card_works_when_nobody_touched_it() {
        let (a, _b, mut da) = pair();
        let mut ua = CollabUndo::new(&a);
        let mut p = Para::text_para(Kind::Tag, "New card");
        p.id = Some("new-card-id".into());
        da.paras.push(p);
        da.paras.push(Para::text_para(Kind::Normal, "new body"));
        ua.local_edit(&a, &pm_doc_json(&da));
        assert_eq!(texts(&a).len(), 4);
        assert_eq!(ua.undo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(texts(&a), ["Alpha tag", "body one"]);
        assert_eq!(ua.redo(&a), Outcome::Done { skipped: 0 });
        assert_eq!(texts(&a).len(), 4);
    }
}
