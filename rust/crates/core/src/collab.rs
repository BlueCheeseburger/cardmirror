//! Collaboration document mapping: the ProseMirror ↔ Loro layout of
//! `loro-prosemirror` 0.4.3 as patched by CardMirror
//! (`patches/loro-prosemirror+0.4.3.patch`), on ProseMirror node JSON.
//!
//! Layout: root map `doc`; every node is a map
//! `{nodeName, attributes: map (non-null attrs), children: list}`; each run
//! of text nodes inside a node is one `LoroText` whose rich-text attributes
//! are `{markName: markAttrs}`. Children lists are movable lists when the
//! room's root uses one (every room made by a 1.0+ build), plain lists
//! otherwise; new containers follow the root.

#![allow(deprecated)] // getOrCreateContainer: the same call loro-prosemirror makes, for identical structure
use loro::{
    Container, ContainerTrait, ExpandType, LoroDoc, LoroList, LoroMap, LoroMovableList, LoroText, LoroValue, StyleConfig,
    StyleConfigMap, TextDelta, ValueOrContainer,
};
use serde_json::{json, Map, Value};

use crate::model::Doc;

pub const ROOT_DOC_KEY: &str = "doc";

/// Mark expand behaviour from ProseMirror `inclusive` (`configTextStyle`).
pub fn config_text_style(doc: &LoroDoc) {
    let mut m = StyleConfigMap::new();
    for name in [
        "font_size", "cite_mark", "underline_mark", "underline_direct", "emphasis_mark", "undertag_mark", "analytic_mark",
        "pilcrow_marker", "bold", "bold_off", "italic", "strikethrough", "superscript", "subscript", "link", "shading",
        "highlight", "font_color", "font_family", "comment_range",
    ] {
        let expand = if matches!(name, "pilcrow_marker" | "link" | "comment_range") { ExpandType::None } else { ExpandType::After };
        m.insert(name.into(), StyleConfig { expand });
    }
    doc.config_text_style(m);
}

/// The document as ProseMirror JSON with every attribute (what PM's
/// `toJSON` gives), ready to reconcile into Loro.
pub fn pm_doc_json(doc: &Doc) -> Value {
    let mut v = crate::native::doc_json(doc);
    crate::native::fill_defaults_pub(&mut v);
    v
}

/// ProseMirror doc JSON back to a [`Doc`] (threads and zones aren't part of it).
pub fn doc_from_pm_json(v: &Value) -> Doc {
    let paras = crate::native::paras_from_slice_json(v);
    Doc::new(paras)
}

// ---------- children list: plain or movable ----------

#[derive(Clone)]
enum Kids {
    List(LoroList),
    Mov(LoroMovableList),
}

impl Kids {
    fn len(&self) -> usize {
        match self {
            Kids::List(l) => l.len(),
            Kids::Mov(l) => l.len(),
        }
    }
    fn get(&self, i: usize) -> Option<ValueOrContainer> {
        match self {
            Kids::List(l) => l.get(i),
            Kids::Mov(l) => l.get(i),
        }
    }
    fn delete(&self, i: usize, n: usize) {
        let _ = match self {
            Kids::List(l) => l.delete(i, n),
            Kids::Mov(l) => l.delete(i, n),
        };
    }
    fn insert_container<C: ContainerTrait>(&self, i: usize, c: C) -> C {
        match self {
            Kids::List(l) => l.insert_container(i, c).expect("insert"),
            Kids::Mov(l) => l.insert_container(i, c).expect("insert"),
        }
    }
    fn container(&self, i: usize) -> Option<Container> {
        match self.get(i)? {
            ValueOrContainer::Container(c) => Some(c),
            _ => None,
        }
    }
}

fn kids_of(map: &LoroMap, movable: bool) -> Kids {
    match map.get("children") {
        Some(ValueOrContainer::Container(Container::MovableList(l))) => Kids::Mov(l),
        Some(ValueOrContainer::Container(Container::List(l))) => Kids::List(l),
        _ => {
            if movable {
                Kids::Mov(map.get_or_create_container("children", LoroMovableList::new()).expect("children"))
            } else {
                Kids::List(map.get_or_create_container("children", LoroList::new()).expect("children"))
            }
        }
    }
}

fn attrs_of(map: &LoroMap) -> LoroMap {
    map.get_or_create_container("attributes", LoroMap::new()).expect("attributes")
}

/// Whether the room uses movable lists (decided by the root's children).
fn room_movable(doc: &LoroDoc, default: bool) -> bool {
    match doc.get_map(ROOT_DOC_KEY).get("children") {
        Some(ValueOrContainer::Container(Container::MovableList(_))) => true,
        Some(ValueOrContainer::Container(Container::List(_))) => false,
        _ => default,
    }
}

// ---------- JSON ↔ LoroValue ----------

fn to_loro(v: &Value) -> LoroValue {
    match v {
        Value::Null => LoroValue::Null,
        Value::Bool(b) => LoroValue::Bool(*b),
        // JavaScript numbers are doubles; write them the way loro-wasm does.
        Value::Number(n) => LoroValue::Double(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => LoroValue::String(s.clone().into()),
        Value::Array(a) => LoroValue::List(a.iter().map(to_loro).collect::<Vec<_>>().into()),
        Value::Object(o) => LoroValue::Map(o.iter().map(|(k, v)| (k.clone(), to_loro(v))).collect::<std::collections::HashMap<_, _>>().into()),
    }
}

fn from_loro(v: &LoroValue) -> Value {
    match v {
        LoroValue::Null => Value::Null,
        LoroValue::Bool(b) => Value::Bool(*b),
        LoroValue::Double(d) => {
            // Integral doubles come back as integers (PM attrs like halfPoints).
            if d.fract() == 0.0 && d.abs() < 9.0e15 { json!(*d as i64) } else { json!(*d) }
        }
        LoroValue::I64(i) => json!(*i),
        LoroValue::String(s) => Value::String(s.to_string()),
        LoroValue::List(l) => Value::Array(l.iter().map(from_loro).collect()),
        LoroValue::Map(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), from_loro(v))).collect()),
        LoroValue::Binary(_) | LoroValue::Container(_) => Value::Null,
    }
}

// ---------- Loro → PM JSON (createNodeFromLoroObj) ----------

/// Read the whole document from Loro as ProseMirror doc JSON. None until
/// the root has been seeded.
pub fn read_doc(doc: &LoroDoc) -> Option<Value> {
    let root = doc.get_map(ROOT_DOC_KEY);
    root.get("nodeName")?;
    map_to_json(&root).into_iter().next()
}

/// What tells a top-level node apart across an edit: its heading's id, else
/// what it holds.
fn node_key(n: &Value) -> String {
    let head = |n: &Value| n["attrs"]["id"].as_str().filter(|i| !i.is_empty()).map(str::to_string);
    let first = n["content"].as_array().and_then(|c| c.first());
    match n["type"].as_str() {
        Some("pocket" | "hat" | "block" | "tag" | "analytic") => head(n),
        Some("card" | "analytic_unit") => first.and_then(head),
        _ => None,
    }
    .unwrap_or_else(|| n.to_string())
}

/// When `pm` only puts the document's top-level nodes in another order: the
/// list moves that do it (from, to), as few as possible. Written as anything
/// else, a reorder changes which text each shared container holds, and
/// undoing it after a partner deletes a card loses a different one.
pub fn reorder_moves(doc: &LoroDoc, pm: &Value) -> Vec<(usize, usize)> {
    let Some(now) = read_doc(doc) else { return Vec::new() };
    let keys = |v: &Value| v["content"].as_array().into_iter().flatten().map(node_key).collect::<Vec<_>>();
    let (a, b) = (keys(&now), keys(pm));
    let Kids::Mov(list) = kids_of(&doc.get_map(ROOT_DOC_KEY), true) else { return Vec::new() };
    if a.len() != b.len() || a == b || list.len() != a.len() {
        return Vec::new();
    }
    // Each wanted node's place now (equal ones keep their order).
    let mut at: std::collections::HashMap<&str, std::collections::VecDeque<usize>> = Default::default();
    for (i, k) in a.iter().enumerate() {
        at.entry(k).or_default().push_back(i);
    }
    let mut order = Vec::with_capacity(b.len());
    for k in &b {
        let Some(i) = at.get_mut(k.as_str()).and_then(|q| q.pop_front()) else { return Vec::new() };
        order.push(i);
    }
    // The longest run already in order stays put.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; order.len()];
    for j in 0..order.len() {
        let t = tails.partition_point(|&x| order[x] < order[j]);
        prev[j] = if t > 0 { tails[t - 1] } else { usize::MAX };
        if t == tails.len() { tails.push(j) } else { tails[t] = j }
    }
    let mut keep = vec![false; order.len()];
    let mut j = tails.last().copied().unwrap_or(usize::MAX);
    while j != usize::MAX {
        keep[j] = true;
        j = prev[j];
    }
    let mut cur: Vec<usize> = (0..order.len()).collect();
    let mut out = Vec::new();
    for j in 0..order.len() {
        if keep[j] {
            continue;
        }
        let from = cur.iter().position(|x| *x == order[j]).unwrap();
        let after = if j == 0 { None } else { cur.iter().position(|x| *x == order[j - 1]) };
        let to = match after {
            None => 0,
            Some(p) if from < p => p,
            Some(p) => p + 1,
        };
        let it = cur.remove(from);
        cur.insert(to, it);
        if from != to {
            out.push((from, to));
        }
    }
    out
}

/// Make one of [`reorder_moves`]' moves.
pub fn move_child(doc: &LoroDoc, from: usize, to: usize) {
    if let Kids::Mov(l) = kids_of(&doc.get_map(ROOT_DOC_KEY), true) {
        let _ = l.mov(from, to);
    }
}

/// Delete list entries that are no node at all (`purgeHollowEntries`): undoing
/// a move puts one back where a partner has deleted the moved card. Returns
/// how many there were.
pub fn purge_hollow(doc: &LoroDoc, origin: &str) -> usize {
    fn sweep(map: &LoroMap, remove: bool) -> usize {
        let kids = match map.get("children") {
            Some(ValueOrContainer::Container(Container::MovableList(l))) => Kids::Mov(l),
            Some(ValueOrContainer::Container(Container::List(l))) => Kids::List(l),
            _ => return 0,
        };
        let mut n = 0;
        for i in (0..kids.len()).rev() {
            let Some(Container::Map(m)) = kids.container(i) else { continue };
            if matches!(m.get("nodeName"), Some(ValueOrContainer::Value(LoroValue::String(_)))) {
                n += sweep(&m, remove);
            } else {
                n += 1;
                if remove {
                    kids.delete(i, 1);
                }
            }
        }
        n
    }
    let root = doc.get_map(ROOT_DOC_KEY);
    if sweep(&root, false) == 0 {
        return 0;
    }
    doc.commit();
    let n = sweep(&root, true);
    doc.set_next_commit_origin(origin);
    doc.commit();
    n
}

/// Whether a room's text never reached the document read from it
/// (`roomUnreadable`): joining would then write that loss back to everyone.
/// Only a sample of the first text is looked for; a room with none passes.
pub fn unreadable(doc: &LoroDoc, read: &Doc) -> bool {
    fn first_text(map: &LoroMap) -> Option<String> {
        let kids = match map.get("children") {
            Some(ValueOrContainer::Container(Container::MovableList(l))) => Kids::Mov(l),
            Some(ValueOrContainer::Container(Container::List(l))) => Kids::List(l),
            _ => return None,
        };
        (0..kids.len()).find_map(|i| match kids.container(i) {
            Some(Container::Map(m)) => first_text(&m),
            Some(Container::Text(t)) => Some(t.to_string()).filter(|t| !t.trim().is_empty()),
            _ => None,
        })
    }
    let Some(t) = first_text(&doc.get_map(ROOT_DOC_KEY)) else { return false };
    let sample: String = t.trim().chars().take(40).collect();
    !read.paras.iter().any(|p| p.text().contains(&sample) || p.raw_label.contains(&sample) || p.table.iter().flatten().any(|c| c.contains(&sample)))
}

fn map_to_json(map: &LoroMap) -> Vec<Value> {
    let name = match map.get("nodeName") {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
        _ => return vec![],
    };
    let attrs = match map.get("attributes") {
        Some(ValueOrContainer::Container(Container::Map(m))) => from_loro(&m.get_deep_value()),
        _ => json!({}),
    };
    let mut content = Vec::new();
    if let Some(kids) = match map.get("children") {
        Some(ValueOrContainer::Container(Container::MovableList(l))) => Some(Kids::Mov(l)),
        Some(ValueOrContainer::Container(Container::List(l))) => Some(Kids::List(l)),
        _ => None,
    } {
        for i in 0..kids.len() {
            match kids.container(i) {
                Some(Container::Map(m)) => content.extend(map_to_json(&m)),
                Some(Container::Text(t)) => content.extend(text_to_json(&t)),
                _ => {}
            }
        }
    }
    let mut node = Map::new();
    node.insert("type".into(), json!(name));
    if attrs.as_object().is_some_and(|o| !o.is_empty()) {
        node.insert("attrs".into(), attrs);
    }
    // CardMirror's heal: a card / analytic unit that lost its head keeps its
    // bodies under a synthesized head instead of being dropped.
    let head = match name.as_str() {
        "card" => Some("tag"),
        "analytic_unit" => Some("analytic"),
        _ => None,
    };
    if let Some(h) = head {
        if content.is_empty() {
            return vec![];
        }
        if content[0]["type"] != h {
            content.insert(0, json!({ "type": h, "attrs": { "id": format!("crdt-heal-{}", map.id()) } }));
        }
    }
    if !content.is_empty() {
        node.insert("content".into(), Value::Array(content));
    }
    vec![Value::Object(node)]
}

fn text_to_json(t: &LoroText) -> Vec<Value> {
    let mut out = Vec::new();
    for d in t.to_delta() {
        if let TextDelta::Insert { insert, attributes } = d {
            if insert.is_empty() {
                continue;
            }
            let mut marks: Vec<Value> = Vec::new();
            for (name, val) in attributes.unwrap_or_default() {
                if val == LoroValue::Null {
                    continue;
                }
                let attrs = match from_loro(&val) {
                    Value::Object(o) if !o.is_empty() => Some(Value::Object(o)),
                    _ => None,
                };
                marks.push(match attrs {
                    Some(a) => json!({ "type": name, "attrs": a }),
                    None => json!({ "type": name }),
                });
            }
            let mut node = json!({ "type": "text", "text": insert });
            if !marks.is_empty() {
                node["marks"] = Value::Array(marks);
            }
            out.push(node);
        }
    }
    out
}

// ---------- PM JSON → Loro (updateLoroToPmState / updateLoroMap) ----------

/// A node's children grouped as loro-prosemirror does: consecutive text
/// nodes form one group (one LoroText), every other node stands alone.
enum Child<'a> {
    Text(Vec<&'a Value>),
    Node(&'a Value),
}

fn normalize(node: &Value) -> Vec<Child<'_>> {
    let mut out: Vec<Child> = Vec::new();
    for c in node.get("content").and_then(Value::as_array).into_iter().flatten() {
        if c["type"] == "text" {
            match out.last_mut() {
                Some(Child::Text(v)) => v.push(c),
                _ => out.push(Child::Text(vec![c])),
            }
        } else {
            out.push(Child::Node(c));
        }
    }
    out
}

fn node_attrs(node: &Value) -> Map<String, Value> {
    node.get("attrs").and_then(Value::as_object).cloned().unwrap_or_default()
}

fn marks_to_attrs(n: &Value) -> Vec<(String, LoroValue)> {
    n.get("marks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| {
            let name = m["type"].as_str().unwrap_or("").to_string();
            let attrs = m.get("attrs").cloned().unwrap_or_else(|| json!({}));
            (name, to_loro(&attrs))
        })
        .collect()
}

/// Bring the Loro document in line with `pm` (a full-attribute PM doc JSON),
/// creating the root on first use. Commits.
pub fn update_doc(doc: &LoroDoc, pm: &Value) {
    let root = doc.get_map(ROOT_DOC_KEY);
    let movable = room_movable(doc, true);
    if root.get("nodeName").is_none() {
        let _ = root.insert("nodeName", pm["type"].as_str().unwrap_or("doc"));
    }
    update_map(&root, pm, movable);
    doc.commit();
}

fn eq_attrs(a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    let ka: Vec<&String> = a.iter().filter(|(_, v)| !v.is_null()).map(|(k, _)| k).collect();
    let kb = b.iter().filter(|(_, v)| !v.is_null()).count();
    ka.len() == kb && ka.iter().all(|k| a.get(*k) == b.get(*k) || num_eq(a.get(*k), b.get(*k)))
}

fn num_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a.and_then(Value::as_f64), b.and_then(Value::as_f64)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn eq_text(t: &LoroText, nodes: &[&Value]) -> bool {
    let delta: Vec<(String, Vec<(String, Value)>)> = t
        .to_delta()
        .into_iter()
        .filter_map(|d| match d {
            TextDelta::Insert { insert, attributes } => Some((
                insert,
                attributes.unwrap_or_default().into_iter().filter(|(_, v)| *v != LoroValue::Null).map(|(k, v)| (k, from_loro(&v))).collect(),
            )),
            _ => None,
        })
        .collect();
    delta.len() == nodes.len()
        && delta.iter().zip(nodes).all(|((ins, attrs), n)| {
            let marks = n.get("marks").and_then(Value::as_array).cloned().unwrap_or_default();
            ins == n["text"].as_str().unwrap_or("")
                && attrs.len() == marks.len()
                && marks.iter().all(|m| {
                    let name = m["type"].as_str().unwrap_or("");
                    let want = m.get("attrs").and_then(Value::as_object).cloned().unwrap_or_default();
                    attrs.iter().find(|(k, _)| k == name).and_then(|(_, v)| v.as_object()).is_some_and(|have| eq_attrs(have, &want))
                })
        })
}

fn eq_obj(c: &Container, child: &Child) -> bool {
    match (c, child) {
        (Container::Map(m), Child::Node(n)) => {
            if !name_eq(m, n) {
                return false;
            }
            let have = match m.get("attributes") {
                Some(ValueOrContainer::Container(Container::Map(a))) => from_loro(&a.get_deep_value()).as_object().cloned().unwrap_or_default(),
                _ => Map::new(),
            };
            if !eq_attrs(&have, &node_attrs(n)) {
                return false;
            }
            let kids = kids_of_ro(m);
            let want = normalize(n);
            kids.as_ref().map_or(0, Kids::len) == want.len()
                && want.iter().enumerate().all(|(i, w)| kids.as_ref().and_then(|k| k.container(i)).is_some_and(|c| eq_obj(&c, w)))
        }
        (Container::Text(t), Child::Text(nodes)) => eq_text(t, nodes),
        _ => false,
    }
}

fn kids_of_ro(map: &LoroMap) -> Option<Kids> {
    match map.get("children") {
        Some(ValueOrContainer::Container(Container::MovableList(l))) => Some(Kids::Mov(l)),
        Some(ValueOrContainer::Container(Container::List(l))) => Some(Kids::List(l)),
        _ => None,
    }
}

fn name_eq(m: &LoroMap, n: &Value) -> bool {
    matches!(m.get("nodeName"), Some(ValueOrContainer::Value(LoroValue::String(s))) if Some(s.as_str()) == n["type"].as_str())
}

fn update_map(map: &LoroMap, node: &Value, movable: bool) {
    // Attributes: set changed non-null values, delete the rest.
    let attrs = attrs_of(map);
    let want = node_attrs(node);
    let mut stale: Vec<String> = attrs.keys().map(|k| k.to_string()).collect();
    for (k, v) in &want {
        stale.retain(|s| s != k);
        if v.is_null() {
            let _ = attrs.delete(k);
            continue;
        }
        let cur = attrs.get(k).and_then(|c| match c {
            ValueOrContainer::Value(v) => Some(from_loro(&v)),
            _ => None,
        });
        if cur.as_ref() != Some(v) && !num_eq(cur.as_ref(), Some(v)) {
            let _ = attrs.insert(k, to_loro(v));
        }
    }
    for k in stale {
        let _ = attrs.delete(&k);
    }
    update_children(map, node, movable);
}

fn update_children(map: &LoroMap, node: &Value, movable: bool) {
    let kids = kids_of(map, movable);
    let want = normalize(node);
    let (ll, nl) = (kids.len(), want.len());
    let min = ll.min(nl);
    let (mut left, mut right) = (0usize, 0usize);
    while left < min {
        match kids.container(left) {
            Some(c) if eq_obj(&c, &want[left]) => left += 1,
            _ => break,
        }
    }
    while left + right < min {
        match kids.container(ll - right - 1) {
            Some(c) if eq_obj(&c, &want[nl - right - 1]) => right += 1,
            _ => break,
        }
    }
    while ll - left - right > 0 && nl - left - right > 0 {
        let lc = kids.container(left);
        let rc = kids.container(ll - right - 1);
        match (&lc, &want[left]) {
            (Some(Container::Text(t)), Child::Text(nodes)) => {
                if !eq_text(t, nodes) {
                    update_text(t, nodes);
                }
                left += 1;
            }
            _ => {
                let update_left = matches!((&lc, &want[left]), (Some(Container::Map(m)), Child::Node(n)) if name_eq(m, n));
                let mut update_right = matches!((&rc, &want[nl - right - 1]), (Some(Container::Map(m)), Child::Node(n)) if name_eq(m, n));
                let mut update_left = update_left;
                if update_left && update_right {
                    let lf = equality_factor(lc.as_ref().unwrap(), &want[left]);
                    let rf = equality_factor(rc.as_ref().unwrap(), &want[nl - right - 1]);
                    if lf < rf {
                        update_left = false;
                    } else {
                        update_right = false;
                    }
                }
                if update_left {
                    if let (Some(Container::Map(m)), Child::Node(n)) = (&lc, &want[left]) {
                        update_map(m, n, movable);
                    }
                    left += 1;
                } else if update_right {
                    if let (Some(Container::Map(m)), Child::Node(n)) = (&rc, &want[nl - right - 1]) {
                        update_map(m, n, movable);
                    }
                    right += 1;
                } else {
                    kids.delete(left, 1);
                    create_child(&kids, left, &want[left], movable);
                    left += 1;
                }
            }
        }
    }
    let del = ll.saturating_sub(left + right);
    if ll == 1 && nl == 0 {
        if let Some(Container::Text(t)) = kids.container(0) {
            let n = t.len_unicode();
            let _ = t.delete(0, n);
            return;
        }
    }
    if del > 0 {
        kids.delete(left, del);
    }
    if left + right < nl {
        for (i, w) in want[left..nl - right].iter().enumerate() {
            create_child(&kids, left + i, w, movable);
        }
    }
}

/// `computeChildEqualityFactor` (without the PM-node cache).
fn equality_factor(c: &Container, child: &Child) -> usize {
    let (Container::Map(m), Child::Node(n)) = (c, child) else { return 0 };
    let Some(kids) = kids_of_ro(m) else { return 0 };
    let want = normalize(n);
    let (ll, nl) = (kids.len(), want.len());
    let min = ll.min(nl);
    let (mut l, mut r) = (0, 0);
    while l < min && kids.container(l).is_some_and(|c| eq_obj(&c, &want[l])) {
        l += 1;
    }
    while l + r < min && kids.container(ll - r - 1).is_some_and(|c| eq_obj(&c, &want[nl - r - 1])) {
        r += 1;
    }
    l + r
}

fn create_child(kids: &Kids, pos: usize, child: &Child, movable: bool) {
    match child {
        Child::Text(nodes) => {
            let t = kids.insert_container(pos, LoroText::new());
            let delta: Vec<TextDelta> = nodes
                .iter()
                .map(|n| TextDelta::Insert {
                    insert: n["text"].as_str().unwrap_or("").to_string(),
                    attributes: {
                        let a = marks_to_attrs(n);
                        if a.is_empty() { None } else { Some(a.into_iter().collect()) }
                    },
                })
                .collect();
            let _ = t.apply_delta(&delta);
        }
        Child::Node(n) => {
            let m = kids.insert_container(pos, LoroMap::new());
            let _ = m.insert("nodeName", n["type"].as_str().unwrap_or(""));
            let attrs = attrs_of(&m);
            for (k, v) in node_attrs(n) {
                if !v.is_null() {
                    let _ = attrs.insert(&k, to_loro(&v));
                }
            }
            let ck = kids_of(&m, movable);
            for (i, c) in normalize(n).iter().enumerate() {
                create_child(&ck, i, c, movable);
            }
        }
    }
}

/// `updateLoroText`: a minimal text diff, then marks re-applied over the
/// whole run (old mark keys cleared with null).
fn update_text(t: &LoroText, nodes: &[&Value]) {
    let old: Vec<char> = t.to_string().chars().collect();
    let new_text: String = nodes.iter().map(|n| n["text"].as_str().unwrap_or("")).collect();
    let new: Vec<char> = new_text.chars().collect();
    let mut pre = 0;
    while pre < old.len() && pre < new.len() && old[pre] == new[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < old.len() - pre && suf < new.len() - pre && old[old.len() - 1 - suf] == new[new.len() - 1 - suf] {
        suf += 1;
    }
    let remove = old.len() - pre - suf;
    let insert: String = new[pre..new.len() - suf].iter().collect();
    if remove > 0 {
        let _ = t.delete(pre, remove);
    }
    if !insert.is_empty() {
        let _ = t.insert(pre, &insert);
    }
    let mut old_keys: Vec<String> = Vec::new();
    for d in t.to_delta() {
        if let TextDelta::Insert { attributes: Some(a), .. } = d {
            for k in a.keys() {
                if !old_keys.contains(k) {
                    old_keys.push(k.clone());
                }
            }
        }
    }
    let delta: Vec<TextDelta> = nodes
        .iter()
        .map(|n| {
            let mut attrs: std::collections::HashMap<String, LoroValue> = old_keys.iter().map(|k| (k.clone(), LoroValue::Null)).collect();
            for (k, v) in marks_to_attrs(n) {
                attrs.insert(k, v);
            }
            TextDelta::Retain { retain: n["text"].as_str().unwrap_or("").chars().count(), attributes: Some(attrs.into_iter().collect()) }
        })
        .collect();
    let _ = t.apply_delta(&delta);
}

// ---------- comment threads (collab-comments.ts) ----------

/// Root map holding thread content: thread id → map of comment id → comment.
pub const COMMENTS_ROOT_KEY: &str = "comments";

/// The room's threads (`threadsFromMap`): root first, replies by date then
/// id; a thread whose root is gone is skipped (it was deleted). Threads
/// come in id order (numerically where they're numbers).
pub fn read_threads(doc: &LoroDoc) -> Vec<crate::model::Thread> {
    let v = from_loro(&doc.get_map(COMMENTS_ROOT_KEY).get_deep_value());
    let mut out = Vec::new();
    for (tid, by_id) in v.as_object().into_iter().flatten() {
        let Some(by_id) = by_id.as_object() else { continue };
        let parse = |c: &Value| serde_json::from_value::<crate::model::Comment>(c.clone()).ok();
        let Some(root) = by_id.get(tid).and_then(parse) else { continue };
        let mut replies: Vec<crate::model::Comment> = by_id.iter().filter(|(k, _)| *k != tid).filter_map(|(_, c)| parse(c)).collect();
        replies.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.id.cmp(&b.id)));
        let mut comments = vec![root];
        comments.extend(replies);
        out.push(crate::model::Thread { id: tid.clone(), comments });
    }
    out.sort_by(|a, b| match (a.id.parse::<u64>(), b.id.parse::<u64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.id.cmp(&b.id),
    });
    out
}

fn comment_value(c: &crate::model::Comment) -> LoroValue {
    to_loro(&serde_json::to_value(c).unwrap_or(Value::Null))
}

/// Write the editor's thread changes since `base` (what it last had) into
/// the room map, per comment, as the TS mirror does per mutation: new and
/// changed comments are set, comments gone from the editor are deleted
/// (a root takes its thread), and a change to a thread the room no longer
/// has is dropped (a remote delete wins), unless the thread is new.
/// True when something was written.
pub fn write_thread_changes(doc: &LoroDoc, base: &[crate::model::Thread], local: &[crate::model::Thread]) -> bool {
    use std::collections::HashMap;
    let root = doc.get_map(COMMENTS_ROOT_KEY);
    let index = |ts: &[crate::model::Thread]| -> HashMap<String, HashMap<String, crate::model::Comment>> {
        ts.iter().map(|t| (t.id.clone(), t.comments.iter().map(|c| (c.id.clone(), c.clone())).collect())).collect()
    };
    let (b, l) = (index(base), index(local));
    let mut wrote = false;
    for t in local {
        let had = b.get(&t.id);
        let map = match root.get(&t.id) {
            Some(ValueOrContainer::Container(Container::Map(m))) => m,
            _ if had.is_some() => continue, // deleted in the room: delete wins
            _ => {
                wrote = true;
                root.insert_container(&t.id, LoroMap::new()).expect("thread map")
            }
        };
        for c in &t.comments {
            if had.and_then(|h| h.get(&c.id)) != Some(c) {
                let _ = map.insert(&c.id, comment_value(c));
                wrote = true;
            }
        }
    }
    for (tid, comments) in &b {
        match l.get(tid) {
            None => {
                if root.get(tid).is_some() {
                    let _ = root.delete(tid);
                    wrote = true;
                }
            }
            Some(now) => {
                for cid in comments.keys().filter(|c| !now.contains_key(*c)) {
                    if cid == tid {
                        let _ = root.delete(tid);
                    } else if let Some(ValueOrContainer::Container(Container::Map(m))) = root.get(tid) {
                        let _ = m.delete(cid);
                    }
                    wrote = true;
                }
            }
        }
    }
    wrote
}

// ---------- presence cursors (loro-prosemirror's cursor plugin) ----------

/// Textblock node names: each is one [`Doc`] paragraph.
const TEXTBLOCKS: &[&str] = &["pocket", "hat", "block", "tag", "cite_paragraph", "card_body", "analytic", "undertag", "paragraph"];

/// One paragraph's place in the Loro tree.
#[derive(Clone)]
pub struct Block {
    /// The textblock map; None for a table (kept whole) or a head that
    /// `read_doc` synthesizes for a headless card.
    map: Option<LoroMap>,
}

/// The paragraphs of a Loro document in order, plus where each text and
/// children-list container sits (paragraph, offset of its first character).
/// Its order matches `doc_from_pm_json(read_doc(doc))`.
#[derive(Default)]
pub struct BlockIndex {
    blocks: Vec<Block>,
    at: std::collections::HashMap<loro::ContainerID, (usize, usize)>,
}

impl BlockIndex {
    pub fn build(doc: &LoroDoc) -> Self {
        let mut ix = BlockIndex::default();
        let root = doc.get_map(ROOT_DOC_KEY);
        if root.get("nodeName").is_some() {
            if let Some(k) = kids_of_ro(&root) {
                ix.walk(&k);
            }
        }
        ix
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    fn walk(&mut self, kids: &Kids) {
        for i in 0..kids.len() {
            let Some(Container::Map(m)) = kids.container(i) else { continue };
            let name = match m.get("nodeName") {
                Some(ValueOrContainer::Value(LoroValue::String(s))) => s.to_string(),
                _ => continue,
            };
            if TEXTBLOCKS.contains(&name.as_str()) {
                let para = self.blocks.len();
                if let Some(k) = kids_of_ro(&m) {
                    self.at.insert(kids_id(&k), (para, 0));
                    let mut off = 0;
                    for j in 0..k.len() {
                        match k.container(j) {
                            Some(Container::Text(t)) => {
                                self.at.insert(t.id(), (para, off));
                                off += t.len_unicode();
                            }
                            _ => off += 1,
                        }
                    }
                }
                self.blocks.push(Block { map: Some(m) });
            } else if name == "table" {
                let para = self.blocks.len();
                self.index_all(&m, para);
                self.blocks.push(Block { map: None });
            } else if let Some(k) = kids_of_ro(&m) {
                // card / analytic_unit / transclusion_ref / self_ref / ...
                let head = match name.as_str() {
                    "card" => Some("tag"),
                    "analytic_unit" => Some("analytic"),
                    _ => None,
                };
                if let Some(h) = head {
                    if k.len() == 0 {
                        continue; // read_doc drops an empty card
                    }
                    let first = match k.container(0) {
                        Some(Container::Map(f)) => matches!(f.get("nodeName"), Some(ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == h),
                        _ => false,
                    };
                    if !first {
                        self.blocks.push(Block { map: None });
                    }
                }
                self.walk(&k);
            }
        }
    }

    /// Everything inside a table points at the table's paragraph.
    fn index_all(&mut self, m: &LoroMap, para: usize) {
        if let Some(k) = kids_of_ro(m) {
            self.at.insert(kids_id(&k), (para, 0));
            for j in 0..k.len() {
                match k.container(j) {
                    Some(Container::Text(t)) => {
                        self.at.insert(t.id(), (para, 0));
                    }
                    Some(Container::Map(c)) => self.index_all(&c, para),
                    _ => {}
                }
            }
        }
    }

    /// A stable cursor for (paragraph, offset) — `absolutePositionToCursor`,
    /// quirks included, so both editions anchor a caret the same way: the
    /// cursor goes into the paragraph's first text run, at the offset less
    /// one for each atom before it; an empty paragraph anchors to its
    /// children list.
    pub fn cursor_at(&self, para: usize, offset: usize) -> Option<loro::cursor::Cursor> {
        let map = self.blocks.get(para)?.map.as_ref()?;
        let kids = kids_of_ro(map)?;
        if kids.len() == 0 {
            return match &kids {
                Kids::List(l) => l.get_cursor(0, loro::cursor::Side::Middle),
                Kids::Mov(l) => l.get_cursor(0, loro::cursor::Side::Middle),
            };
        }
        let mut index = offset as i64;
        let mut ci = 0;
        while index >= 0 && ci < kids.len() {
            let child = kids.container(ci);
            ci += 1;
            if let Some(Container::Text(t)) = child {
                return t.get_cursor(index as usize, loro::cursor::Side::Middle);
            }
            if index == 0 && ci < kids.len() {
                index += 1;
            }
            index -= 1;
        }
        None
    }

    /// Where a cursor is now: (paragraph, offset), or None when its
    /// container is gone or isn't in the document.
    pub fn locate(&self, doc: &LoroDoc, c: &loro::cursor::Cursor) -> Option<(usize, usize)> {
        let &(para, base) = self.at.get(&c.container)?;
        if matches!(c.container.container_type(), loro::ContainerType::Text) && self.blocks[para].map.is_some() {
            let pos = doc.get_cursor_pos(c).ok()?;
            Some((para, base + pos.current.pos))
        } else {
            Some((para, base))
        }
    }
}

/// Where each paragraph sits in ProseMirror's positions, which count UTF-16
/// units, one for an atom, and one for each node's opening and closing.
pub struct PmMap(Vec<PmBlock>);

struct PmBlock {
    /// Its first character's position (a table's own).
    start: usize,
    /// Units each of its characters takes.
    units: Vec<usize>,
    /// A table's size, which its paragraph stands for whole.
    table: Option<usize>,
}

impl PmMap {
    pub fn build(pm: &Value) -> PmMap {
        fn size(n: &Value) -> usize {
            match (n["type"].as_str(), n["text"].as_str()) {
                (Some("text"), Some(t)) => t.encode_utf16().count(),
                (Some("image" | "footnote"), _) => 1,
                _ => 2 + n["content"].as_array().map_or(0, |c| c.iter().map(size).sum()),
            }
        }
        fn walk(n: &Value, mut at: usize, out: &mut Vec<PmBlock>) {
            for c in n["content"].as_array().into_iter().flatten() {
                let ty = c["type"].as_str().unwrap_or("");
                if TEXTBLOCKS.contains(&ty) {
                    let kids = c["content"].as_array().into_iter().flatten();
                    let units = kids.flat_map(|k| k["text"].as_str().map_or(vec![1], |t| t.chars().map(char::len_utf16).collect())).collect();
                    out.push(PmBlock { start: at + 1, units, table: None });
                } else if ty == "table" {
                    out.push(PmBlock { start: at, units: Vec::new(), table: Some(size(c)) });
                } else {
                    walk(c, at + 1, out);
                }
                at += size(c);
            }
        }
        let mut out = Vec::new();
        walk(pm, 0, &mut out);
        PmMap(out)
    }

    /// The position of (paragraph, offset); `end` is a range's end.
    pub fn to_pm(&self, para: usize, offset: usize, end: bool) -> Option<usize> {
        let b = self.0.get(para)?;
        Some(b.start + b.table.map_or_else(|| b.units.iter().take(offset).sum(), |n| if end { n } else { 0 }))
    }

    /// The paragraph and offset at a position.
    pub fn from_pm(&self, pos: usize) -> Option<(usize, usize)> {
        let i = self.0.partition_point(|b| b.start <= pos).checked_sub(1).unwrap_or(0);
        let b = self.0.get(i)?;
        let mut left = pos.saturating_sub(b.start);
        let n = b.units.iter().take_while(|u| left >= **u && { left -= **u; true }).count();
        Some((i, n))
    }
}

fn kids_id(k: &Kids) -> loro::ContainerID {
    match k {
        Kids::List(l) => l.id(),
        Kids::Mov(l) => l.id(),
    }
}

/// The cursor store entry (`CursorEphemeralStore.setLocal`):
/// `{anchor, focus, user: {name, color}}`, cursors as encoded bytes.
pub fn presence_value(anchor: Option<&loro::cursor::Cursor>, focus: Option<&loro::cursor::Cursor>, name: &str, color: &str, focused: bool) -> LoroValue {
    let enc = |c: Option<&loro::cursor::Cursor>| c.map_or(LoroValue::Null, |c| LoroValue::Binary(c.encode().into()));
    let mut user = std::collections::HashMap::new();
    user.insert("name".to_string(), LoroValue::String(name.to_string().into()));
    user.insert("color".to_string(), LoroValue::String(color.to_string().into()));
    // Whether this document is the one being worked in; older apps ignore it.
    user.insert("focused".to_string(), LoroValue::Bool(focused));
    let mut m = std::collections::HashMap::new();
    m.insert("anchor".to_string(), enc(anchor));
    m.insert("focus".to_string(), enc(focus));
    m.insert("user".to_string(), LoroValue::Map(user.into()));
    LoroValue::Map(m.into())
}

/// Whether a partner says they are working in another document (upstream
/// clients never say, and leave the room instead).
pub fn presence_away(v: &LoroValue) -> bool {
    let LoroValue::Map(m) = v else { return false };
    matches!(m.get("user"), Some(LoroValue::Map(u)) if matches!(u.get("focused"), Some(LoroValue::Bool(false))))
}

/// A partner's entry read back: (anchor, focus, name, color).
pub fn read_presence(v: &LoroValue) -> (Option<loro::cursor::Cursor>, Option<loro::cursor::Cursor>, Option<String>, Option<String>) {
    let LoroValue::Map(m) = v else { return (None, None, None, None) };
    let cur = |k: &str| match m.get(k) {
        Some(LoroValue::Binary(b)) => loro::cursor::Cursor::decode(b).ok(),
        _ => None,
    };
    let (mut name, mut color) = (None, None);
    if let Some(LoroValue::Map(u)) = m.get("user") {
        if let Some(LoroValue::String(s)) = u.get("name") {
            name = Some(s.to_string());
        }
        if let Some(LoroValue::String(s)) = u.get("color") {
            color = Some(s.to_string());
        }
    }
    (cur("anchor"), cur("focus"), name, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_match_prosemirrors() {
        let t = |ty: &str, s: &str| serde_json::json!({"type": ty, "content": [{"type": "text", "text": s}]});
        let pm = serde_json::json!({"type": "doc", "content": [
            t("pocket", "1AC"),
            {"type": "card", "content": [t("tag", "a\u{1F600}b"), {"type": "card_body"}]},
            {"type": "table", "content": [{"type": "table_row", "content": [{"type": "table_cell", "content": [t("paragraph", "x")]}]}]},
            t("paragraph", "end"),
        ]});
        // <pocket>0..5, <card>5 <tag>6 text 7..11 </tag> <card_body>12..14 </card>15, <table>15..24, <paragraph>24
        let m = PmMap::build(&pm);
        assert_eq!([m.to_pm(0, 0, false), m.to_pm(1, 2, false), m.to_pm(2, 0, false), m.to_pm(3, 0, false), m.to_pm(3, 0, true), m.to_pm(4, 3, true)], [Some(1), Some(10), Some(13), Some(15), Some(24), Some(28)]);
        assert_eq!([m.from_pm(1), m.from_pm(10), m.from_pm(13), m.from_pm(19), m.from_pm(26)], [Some((0, 0)), Some((1, 2)), Some((2, 0)), Some((3, 0)), Some((4, 1))]);
        assert_eq!(m.to_pm(9, 0, false), None);
    }
    use crate::model::*;

    fn sample() -> Doc {
        let mut d = Doc::new(vec![
            Para::text_para(Kind::Pocket, "1AC"),
            Para::text_para(Kind::Tag, "Warming bad"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
            Para::new(Kind::Normal, vec![Run::plain("plain "), Run::new("read", Marks { highlight: Some("cyan".into()), evidence: Some(Evidence::Underline), ..Default::default() })]),
        ]);
        d.paras[1].num_role = NumRole::Number;
        d
    }

    #[test]
    fn round_trips_through_loro() {
        let d = sample();
        let ldoc = LoroDoc::new();
        config_text_style(&ldoc);
        let pm = pm_doc_json(&d);
        update_doc(&ldoc, &pm);
        let back = read_doc(&ldoc).unwrap();
        assert_eq!(doc_from_pm_json(&back).paras, d.paras);
        // A second identical update writes nothing.
        let v = ldoc.oplog_vv();
        update_doc(&ldoc, &pm);
        assert_eq!(ldoc.oplog_vv(), v);
    }

    #[test]
    fn concurrent_edits_merge() {
        let d = sample();
        let a = LoroDoc::new();
        config_text_style(&a);
        update_doc(&a, &pm_doc_json(&d));
        let b = LoroDoc::new();
        config_text_style(&b);
        b.import(&a.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        // A edits the tag, B edits the body, concurrently.
        let mut da = doc_from_pm_json(&read_doc(&a).unwrap());
        da.insert_text(crate::edit::Pos::new(1, 0), "Big ", &Marks::default());
        update_doc(&a, &pm_doc_json(&da));
        let mut db = doc_from_pm_json(&read_doc(&b).unwrap());
        db.insert_text(crate::edit::Pos::new(3, 0), "very ", &Marks::default());
        update_doc(&b, &pm_doc_json(&db));
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let ra = doc_from_pm_json(&read_doc(&a).unwrap());
        let rb = doc_from_pm_json(&read_doc(&b).unwrap());
        assert_eq!(ra.plain_text(), rb.plain_text());
        assert_eq!(ra.paras[1].text(), "Big Warming bad");
        assert_eq!(ra.paras[3].text(), "very plain read");
        assert_eq!(ra.paras[3].runs.last().unwrap().marks.highlight.as_deref(), Some("cyan"));
    }

    #[test]
    fn block_index_matches_paragraphs_and_cursors_follow_edits() {
        let mut d = sample();
        d.paras.push(Para::text_para(Kind::Normal, ""));
        d.paras.push(Para::text_para(Kind::Analytic, "An analytic"));
        d.paras.push(Para::text_para(Kind::Normal, "after it"));
        let a = LoroDoc::new();
        config_text_style(&a);
        update_doc(&a, &pm_doc_json(&d));
        let back = doc_from_pm_json(&read_doc(&a).unwrap());
        let ix = BlockIndex::build(&a);
        assert_eq!(ix.len(), back.paras.len());
        for (i, p) in back.paras.iter().enumerate() {
            let c = ix.cursor_at(i, p.len().min(3)).unwrap_or_else(|| panic!("para {i}"));
            assert_eq!(ix.locate(&a, &c), Some((i, p.len().min(3))), "para {i}");
        }
        // A caret in the body keeps its character when text goes in before it.
        let c = ix.cursor_at(3, 6).unwrap(); // before "read"
        let b = LoroDoc::new();
        config_text_style(&b);
        b.import(&a.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        let mut db = doc_from_pm_json(&read_doc(&b).unwrap());
        db.insert_text(crate::edit::Pos::new(3, 0), "very ", &Marks::default());
        db.paras.insert(0, Para::text_para(Kind::Hat, "New hat"));
        update_doc(&b, &pm_doc_json(&db));
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let ix = BlockIndex::build(&a);
        assert_eq!(ix.locate(&a, &c), Some((4, 11)));
        // The store entry round-trips.
        let v = presence_value(Some(&c), None, "Sam", "hsl(1, 70%, 45%)", false);
        let (an, fo, name, color) = read_presence(&v);
        assert_eq!(an.map(|x| x.encode()), Some(c.encode()));
        assert!(fo.is_none());
        assert_eq!((name.as_deref(), color.as_deref()), (Some("Sam"), Some("hsl(1, 70%, 45%)")));
        assert!(presence_away(&v));
    }

    #[test]
    fn threads_sync_through_the_comments_map() {
        use crate::model::{Comment, Thread};
        let c = |id: &str, parent: Option<&str>, date: &str, text: &str| Comment { id: id.into(), author: "A".into(), initials: "A".into(), date: date.into(), text: text.into(), kind: "human".into(), parent_id: parent.map(Into::into), resolved: false };
        let a = LoroDoc::new();
        let t1 = Thread { id: "1".into(), comments: vec![c("1", None, "2026-01-01", "root")] };
        assert!(write_thread_changes(&a, &[], std::slice::from_ref(&t1)));
        let b = LoroDoc::new();
        b.import(&a.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
        assert_eq!(read_threads(&b), vec![t1.clone()]);
        // Concurrent replies both survive; an edit lands; order is by date.
        let mut ta = t1.clone();
        ta.comments.push(c("2", Some("1"), "2026-01-03", "from A"));
        ta.comments[0].text = "root, edited".into();
        write_thread_changes(&a, std::slice::from_ref(&t1), std::slice::from_ref(&ta));
        let mut tb = t1.clone();
        tb.comments.push(c("3", Some("1"), "2026-01-02", "from B"));
        write_thread_changes(&b, std::slice::from_ref(&t1), std::slice::from_ref(&tb));
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let merged = read_threads(&a);
        assert_eq!(merged, read_threads(&b));
        let texts: Vec<&str> = merged[0].comments.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["root, edited", "from B", "from A"]);
        // B deletes the thread while A replies: delete wins.
        write_thread_changes(&b, &merged, &[]);
        b.import(&a.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        a.import(&b.export(loro::ExportMode::all_updates()).unwrap()).unwrap();
        let mut late = merged.clone();
        late[0].comments.push(c("4", Some("1"), "2026-01-04", "too late"));
        write_thread_changes(&a, &merged, &late);
        assert!(read_threads(&a).is_empty());
        // Deleting one reply removes just that reply.
        let t5 = Thread { id: "5".into(), comments: vec![c("5", None, "d", "r"), c("6", Some("5"), "e", "x")] };
        write_thread_changes(&a, &[], std::slice::from_ref(&t5));
        let fewer = Thread { id: "5".into(), comments: vec![t5.comments[0].clone()] };
        write_thread_changes(&a, std::slice::from_ref(&t5), std::slice::from_ref(&fewer));
        assert_eq!(read_threads(&a), vec![fewer]);
    }
}
