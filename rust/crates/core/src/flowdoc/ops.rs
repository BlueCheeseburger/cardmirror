//! Co-flowing, the pure part (`flow-sync-ops.ts`): edits as small stamped
//! operations, merging other people's, and undoing only your own change. The
//! JSON is the Electron app's, so both editions can share a flow.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use serde_json::Value;

use super::{cell_key, clean_columns, own_columns, pf_first_side, parse_cell_key, Arrow, Cell, FlowDoc, Sheet, Side, MAX_ROWS};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Stamp {
    pub c: u64,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Head {
    pub id: String,
    pub name: String,
    pub side: Side,
    pub rows: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Op {
    Add { sheet: Head, st: Stamp },
    Del { s: String, st: Stamp },
    Sheet { s: String, name: String, side: Side, st: Stamp },
    Rows { s: String, n: usize, st: Stamp },
    Order { ids: Vec<String>, st: Stamp },
    /// The flow's speech columns (None: policy's).
    Cols { names: Option<Vec<String>>, st: Stamp },
    Cell { s: String, k: String, v: Option<Cell>, st: Stamp },
    Arrow { s: String, id: String, v: Option<Arrow>, st: Stamp },
}

fn clamp_rows(n: f64) -> usize {
    if n.is_finite() { (n.floor() as i64).clamp(1, MAX_ROWS as i64) as usize } else { 1 }
}

impl Op {
    /// One operation from someone else; None when it isn't one we know.
    pub fn from_json(v: &Value) -> Option<Op> {
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let side = |v: &Value| if v.get("side").and_then(Value::as_str) == Some("neg") { Side::Neg } else { Side::Aff };
        let rows = |v: Option<&Value>| clamp_rows(v.and_then(Value::as_f64).unwrap_or(f64::NAN));
        let st = v.get("st").and_then(|s| Some(Stamp { c: s.get("c")?.as_u64()?, id: text(s, "id")? }))?;
        Some(match v.get("t")?.as_str()? {
            "add" => {
                let h = v.get("sheet")?;
                Op::Add { sheet: Head { id: text(h, "id")?, name: text(h, "name")?, side: side(h), rows: rows(h.get("rows")) }, st }
            }
            "del" => Op::Del { s: text(v, "s")?, st },
            "sheet" => Op::Sheet { s: text(v, "s")?, name: text(v, "name")?, side: side(v), st },
            "rows" => Op::Rows { s: text(v, "s")?, n: rows(v.get("n")), st },
            "order" => Op::Order { ids: v.get("ids")?.as_array()?.iter().filter_map(|i| i.as_str().map(str::to_string)).collect(), st },
            "cols" => Op::Cols { names: v.get("names").and_then(Value::as_array).map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()), st },
            "cell" => Op::Cell { s: text(v, "s")?, k: text(v, "k")?, v: v.get("v").and_then(Cell::from_json), st },
            "arrow" => Op::Arrow { s: text(v, "s")?, id: text(v, "id")?, v: v.get("v").and_then(Arrow::from_json), st },
            _ => return None,
        })
    }

    fn stamp(&self) -> &Stamp {
        match self {
            Op::Add { st, .. } | Op::Del { st, .. } | Op::Sheet { st, .. } | Op::Rows { st, .. } | Op::Order { st, .. } | Op::Cols { st, .. } | Op::Cell { st, .. } | Op::Arrow { st, .. } => st,
        }
    }

    /// The one thing this operation sets.
    fn key(&self) -> String {
        match self {
            Op::Add { sheet, .. } => format!("a|{}", sheet.id),
            Op::Del { s, .. } => format!("d|{s}"),
            Op::Sheet { s, .. } => format!("p|{s}"),
            Op::Rows { s, .. } => format!("r|{s}"),
            Op::Order { .. } => "o".into(),
            Op::Cols { .. } => "k".into(),
            Op::Cell { s, k, .. } => format!("c|{s}|{k}"),
            Op::Arrow { s, id, .. } => format!("w|{s}|{id}"),
        }
    }

    /// The tab a non-delete operation is on.
    fn tab(&self) -> Option<&str> {
        match self {
            Op::Add { sheet, .. } => Some(&sheet.id),
            Op::Sheet { s, .. } | Op::Rows { s, .. } | Op::Cell { s, .. } | Op::Arrow { s, .. } => Some(s),
            Op::Del { .. } | Op::Order { .. } | Op::Cols { .. } => None,
        }
    }
}

/// A Lamport counter and the writer's id.
#[derive(Clone, Debug)]
pub struct Clock {
    pub id: String,
    pub c: u64,
}

impl Clock {
    fn next(&mut self) -> Stamp {
        self.c += 1;
        Stamp { c: self.c, id: self.id.clone() }
    }
}

pub type Stamps = HashMap<String, Stamp>;

/// The operations that turn `prev` into `next` (the active tab is each
/// person's own).
pub fn diff_docs(prev: &FlowDoc, next: &FlowDoc, clock: &mut Clock) -> Vec<Op> {
    let mut ops = Vec::new();
    for s in prev.sheets.iter().filter(|s| next.sheet(&s.id).is_none()) {
        ops.push(Op::Del { s: s.id.clone(), st: clock.next() });
    }
    for s in &next.sheets {
        let id = &s.id;
        let blank;
        let was = match prev.sheet(id) {
            Some(w) => {
                if w.name != s.name || w.side != s.side {
                    ops.push(Op::Sheet { s: id.clone(), name: s.name.clone(), side: s.side, st: clock.next() });
                }
                if w.rows != s.rows {
                    ops.push(Op::Rows { s: id.clone(), n: s.rows, st: clock.next() });
                }
                w
            }
            None => {
                ops.push(Op::Add { sheet: Head { id: id.clone(), name: s.name.clone(), side: s.side, rows: s.rows }, st: clock.next() });
                blank = Sheet { cells: Default::default(), arrows: Vec::new(), ..s.clone() };
                &blank
            }
        };
        for k in changed_cells(was, s) {
            ops.push(Op::Cell { s: id.clone(), k: cell_key(k.0, k.1), v: s.cells.get(&k).cloned(), st: clock.next() });
        }
        for a in changed_arrows(was, s) {
            let v = s.arrows.iter().find(|x| x.id == a).cloned();
            ops.push(Op::Arrow { s: id.clone(), id: a, v, st: clock.next() });
        }
    }
    if prev.columns != next.columns {
        ops.push(Op::Cols { names: next.columns.clone(), st: clock.next() });
    }
    let kept: Vec<&String> = prev.sheets.iter().filter(|s| next.sheet(&s.id).is_some()).map(|s| &s.id).collect();
    let ids: Vec<&String> = next.sheets.iter().map(|s| &s.id).collect();
    if kept != ids {
        let ids = ids.into_iter().cloned().collect();
        ops.push(Op::Order { ids, st: clock.next() });
    }
    ops
}

fn changed_cells(a: &Sheet, b: &Sheet) -> Vec<(usize, usize)> {
    let keys: BTreeSet<_> = a.cells.keys().chain(b.cells.keys()).copied().collect();
    keys.into_iter().filter(|k| a.cells.get(k) != b.cells.get(k)).collect()
}

fn changed_arrows(a: &Sheet, b: &Sheet) -> Vec<String> {
    let ids: BTreeSet<&String> = a.arrows.iter().chain(&b.arrows).map(|x| &x.id).collect();
    let get = |s: &Sheet, id: &String| s.arrows.iter().find(|x| x.id == *id).cloned();
    ids.into_iter().filter(|id| get(a, id) != get(b, id)).cloned().collect()
}

/// Note the stamps of `ops` and return the ones that win.
pub fn accept_ops(stamps: &mut Stamps, clock: &mut Clock, ops: Vec<Op>) -> Vec<Op> {
    ops.into_iter()
        .filter(|op| {
            let st = op.stamp();
            clock.c = clock.c.max(st.c);
            // A deleted tab stays deleted.
            if op.tab().is_some_and(|t| stamps.contains_key(&format!("d|{t}"))) {
                return false;
            }
            let key = op.key();
            if stamps.get(&key).is_some_and(|was| st <= was) {
                return false;
            }
            stamps.insert(key, st.clone());
            true
        })
        .collect()
}

/// Apply operations `accept_ops` let through.
pub fn apply_ops(doc: &mut FlowDoc, ops: &[Op]) {
    for op in ops {
        let find = |doc: &mut FlowDoc, id: &str| doc.sheets.iter().position(|s| s.id == id);
        match op {
            Op::Add { sheet: h, .. } => {
                if find(doc, &h.id).is_none() {
                    doc.sheets.push(Sheet { id: h.id.clone(), name: h.name.clone(), side: h.side, rows: h.rows.clamp(1, MAX_ROWS), cells: Default::default(), arrows: Vec::new() });
                }
            }
            Op::Del { s, .. } => {
                if let Some(i) = find(doc, s).filter(|_| doc.sheets.len() > 1) {
                    doc.sheets.remove(i);
                }
            }
            Op::Sheet { s, name, side, .. } => {
                if let Some(i) = find(doc, s) {
                    (doc.sheets[i].name, doc.sheets[i].side) = (name.clone(), *side);
                }
            }
            Op::Rows { s, n, .. } => {
                if let Some(i) = find(doc, s) {
                    doc.sheets[i].rows = *n;
                }
            }
            Op::Order { ids, .. } => reorder(doc, ids),
            Op::Cols { names, .. } => doc.columns = own_columns(names.as_ref().and_then(|n| clean_columns(n.iter().map(String::as_str)))),
            Op::Cell { s, k, v, .. } => {
                if let (Some(i), Some(k)) = (find(doc, s), parse_cell_key(k)) {
                    match v {
                        Some(c) => doc.sheets[i].cells.insert(k, c.clone()),
                        None => doc.sheets[i].cells.remove(&k),
                    };
                }
            }
            Op::Arrow { s, id, v, .. } => {
                if let Some(i) = find(doc, s) {
                    doc.sheets[i].arrows.retain(|a| a.id != *id);
                    doc.sheets[i].arrows.extend(v.clone());
                }
            }
        }
    }
    fix_active(doc);
}

/// `ids` first, in that order, then the rest as they were.
fn reorder(doc: &mut FlowDoc, ids: &[String]) {
    doc.sheets.sort_by_key(|s| ids.iter().position(|i| *i == s.id).unwrap_or(usize::MAX));
}

fn fix_active(doc: &mut FlowDoc) {
    if doc.sheet(&doc.active_sheet).is_none() {
        if let Some(s) = doc.sheets.first() {
            doc.active_sheet = s.id.clone();
        }
    }
}

/// Take back one change (`before` → `after`) on top of `current`, which may
/// have other people's edits since. Redo is the same with the two swapped.
/// `gutter`: see [`FlowDoc::swap_pf_order`].
pub fn revert_change(current: &FlowDoc, before: &FlowDoc, after: &FlowDoc, gutter: f64) -> FlowDoc {
    let mut out = current.clone();
    let order = pf_first_side(after.columns.as_deref());
    if order.is_some() && before.pf_first().is_some() && before.columns != after.columns {
        // The change switched a PF flow's speaking order, and nothing else.
        if out.pf_first() == order {
            out.swap_pf_order(gutter);
        }
        return out;
    }
    let (mut b2, mut a2);
    let (mut before, mut after) = (before, after);
    if order.is_some() && out.pf_first().is_some() && out.columns != after.columns {
        // Someone else has switched it since: look at the change in today's order.
        (b2, a2) = (before.clone(), after.clone());
        b2.swap_pf_order(gutter);
        a2.swap_pf_order(gutter);
        (before, after) = (&b2, &a2);
    }
    for (n, b) in before.sheets.iter().enumerate() {
        let at = out.sheets.iter().position(|s| s.id == b.id);
        let Some(a) = after.sheet(&b.id) else {
            // The change deleted this tab: bring it back where it was.
            if at.is_none() {
                out.sheets.insert(n.min(out.sheets.len()), b.clone());
            }
            continue;
        };
        let Some(s) = at.map(|i| &mut out.sheets[i]) else { continue };
        if b.name != a.name {
            s.name = b.name.clone();
        }
        if b.side != a.side {
            s.side = b.side;
        }
        for k in changed_cells(b, a) {
            match b.cells.get(&k) {
                Some(c) => s.cells.insert(k, c.clone()),
                None => s.cells.remove(&k),
            };
        }
        for id in changed_arrows(b, a) {
            s.arrows.retain(|x| x.id != id);
            s.arrows.extend(b.arrows.iter().find(|x| x.id == id).cloned());
        }
        if b.rows != a.rows {
            let used = s.cells.keys().map(|k| k.0 + 1).max().unwrap_or(0);
            s.rows = b.rows.max(used).min(MAX_ROWS);
        }
    }
    // The change added this tab: take it away again.
    for a in after.sheets.iter().filter(|a| before.sheet(&a.id).is_none()) {
        if let Some(i) = out.sheets.iter().position(|s| s.id == a.id).filter(|_| out.sheets.len() > 1) {
            out.sheets.remove(i);
        }
    }
    let common = |x: &FlowDoc, y: &FlowDoc| x.sheets.iter().filter(|s| y.sheet(&s.id).is_some()).map(|s| s.id.clone()).collect::<Vec<_>>();
    let old = common(before, after);
    if old != common(after, before) {
        reorder(&mut out, &old);
    }
    fix_active(&mut out);
    out
}

// ---- The code you share (`encodeFlowCode`) ----

const CODE_PREFIX: &str = "cmflow1";

/// `cmflow1.<room>.<key>`.
pub fn encode_code(room: &str, key: &[u8; 32]) -> String {
    use base64::Engine;
    format!("{CODE_PREFIX}.{room}.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key))
}

/// Whether text pasted as a share code is meant for a flow (it may still be
/// cut short; [`decode_code`] says).
pub fn is_flow_code(text: &str) -> bool {
    text.trim().starts_with("cmflow1.")
}

pub fn decode_code(code: &str) -> Option<(String, [u8; 32])> {
    use base64::Engine;
    let parts: Vec<&str> = code.trim().split('.').collect();
    let [CODE_PREFIX, room, key] = parts[..] else { return None };
    if !(16..=64).contains(&room.len()) || !room.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(key.trim_end_matches('=')).ok()?;
    Some((room.to_string(), key.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(id: &str) -> Clock {
        Clock { id: id.into(), c: 0 }
    }

    fn over_the_wire(ops: &[Op]) -> Vec<Op> {
        let v: Value = serde_json::from_str(&serde_json::to_string(ops).unwrap()).unwrap();
        v.as_array().unwrap().iter().map(|o| Op::from_json(o).unwrap()).collect()
    }

    #[test]
    fn a_whole_flow_travels_as_ops() {
        let mut d = FlowDoc::new(false);
        d.sheets[2].set_cell(4, 3, Some(Cell { text: "hi".into(), dunder: true, indent: 2, src: Some("t".into()), ..Default::default() }));
        d.sheets[1].arrows.push(Arrow { id: "w".into(), fx1: 0.0, fy1: 0.25, fx2: 0.5, fy2: 1.0 });
        d.sheets[0].rows = 200;
        let ops = over_the_wire(&diff_docs(&FlowDoc::empty(), &d, &mut clock("a")));
        let (mut got, mut st) = (FlowDoc::empty(), Stamps::new());
        let won = accept_ops(&mut st, &mut clock("b"), ops);
        apply_ops(&mut got, &won);
        assert_eq!(got, d);
    }

    #[test]
    fn switching_who_speaks_first_syncs_and_undoes() {
        let base = FlowDoc::with_columns(false, super::super::columns_for_format("pf", ""));
        let mut typed = base.clone();
        typed.sheets[0].set_text(0, 0, "case");
        let mut switched = typed.clone();
        switched.swap_pf_order(0.0);
        let ops = over_the_wire(&diff_docs(&typed, &switched, &mut clock("a")));
        let mut got = typed.clone();
        apply_ops(&mut got, &ops);
        assert_eq!(got, switched);
        assert_eq!(revert_change(&switched, &typed, &switched, 0.0), typed);
        // Undoing the typing after the switch takes it out of its new place.
        let undone = revert_change(&switched, &base, &typed, 0.0);
        assert!(!undone.sheets[0].written() && undone.columns == switched.columns);
    }

    #[test]
    fn everyone_ends_up_the_same() {
        let base = FlowDoc::new(false);
        let (mut a, mut b) = (base.clone(), base.clone());
        a.sheets[0].set_text(0, 0, "mine");
        a.sheets.swap(0, 1);
        a.sheets[3].name = "Cap K".into();
        b.sheets[0].set_text(0, 0, "theirs");
        b.sheets[0].set_text(1, 0, "more");
        let gone = b.sheets[6].id.clone();
        b.delete_sheet(&gone);
        let (mut ca, mut cb) = (clock("a"), clock("b"));
        let (oa, ob) = (diff_docs(&base, &a, &mut ca), diff_docs(&base, &b, &mut cb));
        let run = |first: &[Op], second: &[Op]| {
            let (mut d, mut st, mut c) = (base.clone(), Stamps::new(), clock("z"));
            for ops in [first, second] {
                let won = accept_ops(&mut st, &mut c, over_the_wire(ops));
                apply_ops(&mut d, &won);
            }
            d
        };
        let (x, y) = (run(&oa, &ob), run(&ob, &oa));
        assert_eq!(x, y);
        assert_eq!(x.sheets.len(), 6);
        assert!(x.sheets.iter().any(|s| s.name == "Cap K"));
    }

    #[test]
    fn undo_takes_back_only_your_change() {
        let before = FlowDoc::new(false);
        let mut after = before.clone();
        after.sheets[0].set_text(0, 0, "me");
        after.add_sheet(Side::Neg);
        let mut now = after.clone();
        now.sheets[0].set_text(5, 2, "partner");
        let back = revert_change(&now, &before, &after, 0.0);
        assert!(back.sheets[0].cell(0, 0).is_none());
        assert_eq!(back.sheets[0].cell(5, 2).unwrap().text, "partner");
        assert_eq!(back.sheets.len(), 7);
        assert_eq!(revert_change(&back, &after, &before, 0.0), now_but_active(&now, &back));
        assert_eq!(revert_change(&after, &before, &after, 0.0).sheets, before.sheets);
    }

    fn now_but_active(now: &FlowDoc, back: &FlowDoc) -> FlowDoc {
        FlowDoc { active_sheet: back.active_sheet.clone(), ..now.clone() }
    }

    #[test]
    fn codes() {
        let key = [7u8; 32];
        let code = encode_code("0123456789abcdef", &key);
        assert_eq!(decode_code(&format!(" {code}\n")), Some(("0123456789abcdef".into(), key)));
        assert_eq!(decode_code(&code.replace("cmflow1", "cmshare1")), None);
        assert_eq!(decode_code("cmflow1.XYZ.aa"), None);
    }
}
