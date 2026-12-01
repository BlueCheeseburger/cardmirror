//! Port of `src/ooxml/style-clean/ooxml-doc.ts`: the python-docx-like slice
//! of `document.xml` + `styles.xml` the cleaner needs. Fidelity notes from
//! the TS apply: `run.bold` / `run.underline` are the direct rPr toggles as a
//! tri-state; `style.name` is the UI name (builtin `heading 1` reads as
//! `Heading 1`); a run with no rStyle has the default character style and a
//! paragraph with no pStyle the default paragraph style (never "no style").
//!
//! Runs and paragraphs are plain `&Elem` / `&mut Elem` (the `w:r` / `w:p`
//! element); styles are [`StyleRef`]s into [`Styles`].

use std::collections::HashMap;

use super::xml::{Elem, XDoc, XNode};

/// CT_OnOff value → bool. Absent attr means "on".
fn on_off(val: Option<&str>) -> bool {
    match val {
        None => true,
        Some(v) => !matches!(v.to_lowercase().as_str(), "0" | "false" | "off"),
    }
}

/// JS `parseInt(v, 10)`: leading whitespace, sign, digits; else None.
pub fn parse_int(v: &str) -> Option<i64> {
    let t = v.trim_start();
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let n: i64 = digits[..end].parse().ok()?;
    Some(if neg { -n } else { n })
}

const STYLE_ALIASES: [(&str, &str); 12] = [
    ("Caption", "caption"),
    ("Footer", "footer"),
    ("Header", "header"),
    ("Heading 1", "heading 1"),
    ("Heading 2", "heading 2"),
    ("Heading 3", "heading 3"),
    ("Heading 4", "heading 4"),
    ("Heading 5", "heading 5"),
    ("Heading 6", "heading 6"),
    ("Heading 7", "heading 7"),
    ("Heading 8", "heading 8"),
    ("Heading 9", "heading 9"),
];

fn internal_to_ui(s: &str) -> &str {
    STYLE_ALIASES.iter().find(|(_, i)| *i == s).map(|(u, _)| *u).unwrap_or(s)
}
fn ui_to_internal(s: &str) -> &str {
    STYLE_ALIASES.iter().find(|(u, _)| *u == s).map(|(_, i)| *i).unwrap_or(s)
}

const CLEAR_TAGS: [&str; 17] = [
    "b", "i", "u", "strike", "caps", "cs", "vanish", "kern", "rFonts", "noProof", "outline", "shadow", "smallCaps",
    "snapToGrid", "specVanish", "vertAlign", "webHidden",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SizeMode {
    Conditional,
    Always,
    Skip,
}

// ── Run ──────────────────────────────────────────────────────────────

pub mod run {
    use super::*;

    fn rpr(r: &Elem) -> Option<&Elem> {
        r.child("rPr")
    }

    pub fn text(r: &Elem) -> String {
        let mut s = String::new();
        r.descendant_text("t", &mut s);
        s
    }

    /// Direct rPr size in points.
    pub fn size_pt(r: &Elem) -> Option<f64> {
        let v = rpr(r)?.child("sz")?.w_attr("val")?;
        parse_int(v).map(|n| n as f64 / 2.0)
    }

    pub fn highlight(r: &Elem) -> Option<String> {
        let v = rpr(r)?.child("highlight")?.w_attr("val")?;
        (!v.is_empty() && v != "none").then(|| v.to_string())
    }

    pub fn bold(r: &Elem) -> Option<bool> {
        let b = rpr(r)?.child("b")?;
        Some(on_off(b.w_attr("val")))
    }

    pub fn underline(r: &Elem) -> Option<bool> {
        let u = rpr(r)?.child("u")?;
        Some(u.w_attr("val") != Some("none"))
    }

    pub fn style(r: &Elem, styles: &Styles) -> StyleRef {
        let id = rpr(r).and_then(|p| p.child("rStyle")).and_then(|s| s.w_attr("val"));
        if let Some(id) = id.filter(|i| !i.is_empty()) {
            if let Some(s) = styles.by_id(id) {
                return s;
            }
        }
        styles.default_character_style()
    }

    pub fn set_style(r: &mut Elem, wp: &str, style: Option<&str>) {
        match style {
            None => {
                if let Some(p) = r.child_mut("rPr") {
                    p.remove_children("rStyle");
                }
            }
            Some(id) => {
                let p = r.ensure_first_child(wp, "rPr");
                p.ensure_first_child(wp, "rStyle").set_w_attr(wp, "val", id);
            }
        }
    }

    /// `_has_bold_in_xml` (adds an empty rPr like python-docx's get_or_add).
    fn bold_in_xml(r: &mut Elem, wp: &str, styles: &Styles) -> bool {
        let p = r.ensure_first_child(wp, "rPr");
        if let Some(b) = p.child("b") {
            return b.w_attr("val") != Some("0");
        }
        styles.has_bold(style(r, styles))
    }

    fn underline_in_xml(r: &mut Elem, wp: &str, styles: &Styles) -> bool {
        let p = r.ensure_first_child(wp, "rPr");
        if let Some(u) = p.child("u") {
            return u.w_attr("val") != Some("none");
        }
        styles.has_underline(style(r, styles))
    }

    pub fn real_bold(r: &mut Elem, wp: &str, styles: &Styles) -> bool {
        bold_in_xml(r, wp, styles) || bold(r) == Some(true)
    }

    pub fn real_underline(r: &mut Elem, wp: &str, styles: &Styles) -> bool {
        underline_in_xml(r, wp, styles) || underline(r) == Some(true)
    }

    pub fn is_bold_off(r: &mut Elem, wp: &str) -> bool {
        let p = r.ensure_first_child(wp, "rPr");
        p.child("b").is_some_and(|b| b.w_attr("val") == Some("0"))
    }

    pub fn clear_formatting(r: &mut Elem, mode: SizeMode) {
        let sz = size_pt(r);
        let Some(p) = r.child_mut("rPr") else { return };
        for t in CLEAR_TAGS {
            p.remove_children(t);
        }
        match mode {
            SizeMode::Always => p.remove_children("sz"),
            SizeMode::Conditional => {
                if sz.is_none_or(|s| s > 8.0) {
                    p.remove_children("sz");
                }
            }
            SizeMode::Skip => {}
        }
    }

    pub fn clear_name(r: &mut Elem) {
        if let Some(p) = r.child_mut("rPr") {
            p.remove_children("rFonts");
        }
    }

    pub fn clear_size(r: &mut Elem) {
        if let Some(p) = r.child_mut("rPr") {
            p.remove_children("sz");
        }
    }

    pub fn remove_borders(r: &mut Elem) {
        if let Some(p) = r.child_mut("rPr") {
            p.remove_children("bdr");
            p.remove_children("shd");
        }
    }

    pub fn has_border(r: &Elem) -> bool {
        rpr(r).is_some_and(|p| p.child("bdr").is_some()) || r.has_descendant("bdr")
    }
}

// ── Paragraph ────────────────────────────────────────────────────────

pub mod para {
    use super::*;

    /// Indexes of the direct `w:r` children.
    pub fn run_indexes(p: &Elem) -> Vec<usize> {
        run_indexes_named(p, "r")
    }

    pub fn run_indexes_named(p: &Elem, local: &str) -> Vec<usize> {
        p.children.iter().enumerate().filter(|(_, c)| matches!(c, XNode::Elem(e) if e.is_w(local))).map(|(i, _)| i).collect()
    }

    pub fn run(p: &Elem, i: usize) -> &Elem {
        match &p.children[i] {
            XNode::Elem(e) => e,
            _ => unreachable!(),
        }
    }

    pub fn run_mut(p: &mut Elem, i: usize) -> &mut Elem {
        match &mut p.children[i] {
            XNode::Elem(e) => e,
            _ => unreachable!(),
        }
    }

    pub fn runs(p: &Elem) -> impl Iterator<Item = &Elem> {
        p.children.iter().filter_map(|c| match c {
            XNode::Elem(e) if e.is_w("r") => Some(e),
            _ => None,
        })
    }

    pub fn text(p: &Elem) -> String {
        runs(p).map(run::text).collect()
    }

    pub fn outline_level(p: &Elem) -> Option<i64> {
        parse_int(p.child("pPr")?.child("outlineLvl")?.w_attr("val")?)
    }

    pub fn effective_outline_level(p: &Elem, styles: &Styles) -> Option<i64> {
        outline_level(p).or_else(|| styles.effective(styles.style_id(style(p, styles)).as_deref()).0)
    }

    pub fn effectively_bold(p: &Elem, styles: &Styles) -> bool {
        let p_bold = styles.effective(styles.style_id(style(p, styles)).as_deref()).1;
        for r in runs(p) {
            match run::bold(r) {
                Some(true) => return true,
                Some(false) => continue,
                None => {}
            }
            let char_bold = styles.effective(styles.style_id(run::style(r, styles)).as_deref()).1;
            if char_bold || p_bold {
                return true;
            }
        }
        false
    }

    pub fn style(p: &Elem, styles: &Styles) -> StyleRef {
        let id = p.child("pPr").and_then(|x| x.child("pStyle")).and_then(|s| s.w_attr("val"));
        if let Some(id) = id.filter(|i| !i.is_empty()) {
            if let Some(s) = styles.by_id(id) {
                return s;
            }
        }
        styles.default_paragraph_style()
    }

    pub fn set_style(p: &mut Elem, wp: &str, id: &str) {
        let ppr = p.ensure_first_child(wp, "pPr");
        ppr.ensure_first_child(wp, "pStyle").set_w_attr(wp, "val", id);
    }

    pub fn remove_paragraph_formatting(p: &mut Elem) {
        if let Some(ppr) = p.child_mut("pPr") {
            for t in ["spacing", "ind", "jc"] {
                ppr.remove_children(t);
            }
        }
    }
}

// ── Styles ───────────────────────────────────────────────────────────

/// A style: a `w:style` child of the styles root (by child index), or a
/// synthetic default that only has a name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StyleRef {
    Real(usize),
    Synthetic(&'static str),
}

pub struct Styles {
    pub xml: XDoc,
    all: Vec<usize>,
    by_id: HashMap<String, usize>,
    by_name: HashMap<String, usize>,
}

impl Styles {
    pub fn new(xml: XDoc) -> Styles {
        let mut s = Styles { xml, all: Vec::new(), by_id: HashMap::new(), by_name: HashMap::new() };
        s.invalidate();
        s
    }

    /// Rebuild the indexes after a structural change.
    pub fn invalidate(&mut self) {
        self.all.clear();
        self.by_id.clear();
        self.by_name.clear();
        for (i, c) in self.xml.root.children.iter().enumerate() {
            let XNode::Elem(e) = c else { continue };
            if !e.is_w("style") {
                continue;
            }
            self.all.push(i);
            if let Some(id) = e.w_attr("styleId") {
                self.by_id.entry(id.to_string()).or_insert(i);
            }
            if let Some(n) = name_of(e) {
                self.by_name.entry(n).or_insert(i);
            }
        }
    }

    pub fn all(&self) -> Vec<StyleRef> {
        self.all.iter().map(|&i| StyleRef::Real(i)).collect()
    }

    pub fn el(&self, s: StyleRef) -> Option<&Elem> {
        match s {
            StyleRef::Real(i) => match &self.xml.root.children[i] {
                XNode::Elem(e) => Some(e),
                _ => None,
            },
            StyleRef::Synthetic(_) => None,
        }
    }

    fn el_mut(&mut self, s: StyleRef) -> Option<&mut Elem> {
        match s {
            StyleRef::Real(i) => match &mut self.xml.root.children[i] {
                XNode::Elem(e) => Some(e),
                _ => None,
            },
            StyleRef::Synthetic(_) => None,
        }
    }

    pub fn by_id(&self, id: &str) -> Option<StyleRef> {
        self.by_id.get(id).map(|&i| StyleRef::Real(i))
    }

    /// python-docx `styles[key]`: by styleId, then UI name.
    pub fn get(&self, key: &str) -> Option<StyleRef> {
        self.by_id.get(key).or_else(|| self.by_name.get(key)).map(|&i| StyleRef::Real(i))
    }

    /// The styleId `get(key)` resolves to (what a run/paragraph is set to).
    pub fn get_id(&self, key: &str) -> Option<String> {
        self.get(key).map(|s| self.style_id(s).unwrap_or_default())
    }

    /// python-docx `key in styles`: by UI name only.
    pub fn has(&self, key: &str) -> bool {
        self.by_name.contains_key(key)
    }

    pub fn style_id(&self, s: StyleRef) -> Option<String> {
        self.el(s)?.w_attr("styleId").map(str::to_string)
    }

    pub fn name(&self, s: StyleRef) -> Option<String> {
        match s {
            StyleRef::Synthetic(n) => Some(n.to_string()),
            StyleRef::Real(_) => name_of(self.el(s)?),
        }
    }

    pub fn set_name(&mut self, s: StyleRef, ui: &str) {
        let wp = self.xml.wp.clone();
        let Some(e) = self.el_mut(s) else { return };
        let internal = ui_to_internal(ui).to_string();
        if e.child("name").is_none() {
            e.children.insert(0, XNode::Elem(Elem::new_w(&wp, "name")));
        }
        e.child_mut("name").unwrap().set_w_attr(&wp, "val", &internal);
        self.invalidate();
    }

    /// paragraph=1, character=2, table=3, numbering=4.
    pub fn type_int(&self, s: StyleRef) -> Option<u8> {
        match self.el(s)?.w_attr("type")? {
            "paragraph" => Some(1),
            "character" => Some(2),
            "table" => Some(3),
            "numbering" => Some(4),
            _ => None,
        }
    }

    fn is_default(&self, s: StyleRef) -> bool {
        self.el(s).and_then(|e| e.w_attr("default")) == Some("1")
    }

    pub fn has_underline(&self, s: StyleRef) -> bool {
        self.el(s).and_then(|e| e.child("rPr")).and_then(|p| p.child("u")).is_some_and(|u| u.w_attr("val") != Some("none"))
    }

    pub fn has_bold(&self, s: StyleRef) -> bool {
        self.el(s).and_then(|e| e.child("rPr")).and_then(|p| p.child("b")).is_some_and(|b| b.w_attr("val") != Some("0"))
    }

    pub fn has_border(&self, s: StyleRef) -> bool {
        self.el(s).and_then(|e| e.child("rPr")).is_some_and(|p| p.child("bdr").is_some())
    }

    pub fn based_on_id(&self, s: StyleRef) -> Option<String> {
        self.el(s)?.child("basedOn")?.w_attr("val").map(str::to_string)
    }

    pub fn link_id(&self, s: StyleRef) -> Option<String> {
        self.el(s)?.child("link")?.w_attr("val").map(str::to_string)
    }

    fn own_outline_level(&self, s: StyleRef) -> Option<i64> {
        parse_int(self.el(s)?.child("pPr")?.child("outlineLvl")?.w_attr("val")?)
    }

    fn own_bold_state(&self, s: StyleRef) -> Option<bool> {
        let b = self.el(s)?.child("rPr")?.child("b")?;
        Some(on_off(b.w_attr("val")))
    }

    pub fn alias(&self, s: StyleRef) -> Option<String> {
        self.el(s)?.child("aliases")?.w_attr("val").map(str::to_string)
    }

    pub fn set_alias(&mut self, s: StyleRef, val: &str) {
        let wp = self.xml.wp.clone();
        let Some(e) = self.el_mut(s) else { return };
        if e.child("aliases").is_none() {
            e.children.push(XNode::Elem(Elem::new_w(&wp, "aliases")));
        }
        e.child_mut("aliases").unwrap().set_w_attr(&wp, "val", val);
    }

    pub fn remove_alias(&mut self, s: StyleRef) {
        if let Some(e) = self.el_mut(s) {
            e.remove_children("aliases");
        }
    }

    /// Remove several styles at once (indexes stay valid until the end).
    pub fn remove(&mut self, list: &[StyleRef]) {
        let mut idx: Vec<usize> = list.iter().filter_map(|s| if let StyleRef::Real(i) = s { Some(*i) } else { None }).collect();
        idx.sort_unstable();
        idx.dedup();
        for i in idx.into_iter().rev() {
            self.xml.root.children.remove(i);
        }
        self.invalidate();
    }

    /// Effective (outline level, bold) through the basedOn chain.
    pub fn effective(&self, style_id: Option<&str>) -> (Option<i64>, bool) {
        let Some(id) = style_id else { return (None, false) };
        let mut seen = Vec::new();
        self.resolve(id, &mut seen)
    }

    fn resolve(&self, id: &str, seen: &mut Vec<String>) -> (Option<i64>, bool) {
        let Some(s) = self.by_id(id) else { return (None, false) };
        if seen.iter().any(|x| x == id) {
            return (None, false);
        }
        seen.push(id.to_string());
        let parent = match self.based_on_id(s) {
            Some(b) => self.resolve(&b, seen),
            None => (None, false),
        };
        (self.own_outline_level(s).or(parent.0), self.own_bold_state(s).unwrap_or(parent.1))
    }

    pub fn default_paragraph_style(&self) -> StyleRef {
        self.all().into_iter().find(|&s| self.type_int(s) == Some(1) && self.is_default(s)).unwrap_or(StyleRef::Synthetic("Normal"))
    }

    pub fn default_character_style(&self) -> StyleRef {
        let all = self.all();
        all.iter()
            .copied()
            .find(|&s| self.type_int(s) == Some(2) && self.is_default(s))
            .or_else(|| all.iter().copied().find(|&s| self.name(s).as_deref() == Some("Default Paragraph Font")))
            .unwrap_or(StyleRef::Synthetic("Default Paragraph Font"))
    }

    /// Import every canonical `w:style` whose styleId isn't defined yet.
    pub fn inject_missing(&mut self, canonical_xml: &str) -> Vec<String> {
        let Ok(canon) = XDoc::parse(canonical_xml) else { return Vec::new() };
        let wp = self.xml.wp.clone();
        let mut added = Vec::new();
        for c in canon.root.children {
            let XNode::Elem(mut e) = c else { continue };
            if !e.is_w("style") {
                continue;
            }
            let Some(sid) = e.w_attr("styleId").map(str::to_string) else { continue };
            if self.by_id.contains_key(&sid) || added.contains(&sid) {
                continue;
            }
            e.reprefix_w(&wp);
            self.xml.root.children.push(XNode::Elem(e));
            added.push(sid);
        }
        if !added.is_empty() {
            self.invalidate();
        }
        added
    }
}

fn name_of(e: &Elem) -> Option<String> {
    e.child("name")?.w_attr("val").map(|v| internal_to_ui(v).to_string())
}

// ── Document ─────────────────────────────────────────────────────────

pub struct OoxmlDoc {
    pub document: XDoc,
    pub styles: Styles,
}

impl OoxmlDoc {
    pub fn wp(&self) -> String {
        self.document.wp.clone()
    }

    fn body_index(&self) -> Option<usize> {
        self.document.root.child_index("body")
    }

    /// Indexes (in the body) of the body-level paragraphs.
    pub fn paragraph_indexes(&self) -> Vec<usize> {
        let Some(b) = self.body_index() else { return Vec::new() };
        let XNode::Elem(body) = &self.document.root.children[b] else { return Vec::new() };
        para::run_indexes_named(body, "p")
    }

    pub fn body(&self) -> &Elem {
        let b = self.body_index().expect("body");
        match &self.document.root.children[b] {
            XNode::Elem(e) => e,
            _ => unreachable!(),
        }
    }

    pub fn body_mut(&mut self) -> &mut Elem {
        let b = self.body_index().expect("body");
        match &mut self.document.root.children[b] {
            XNode::Elem(e) => e,
            _ => unreachable!(),
        }
    }

    pub fn para(&self, i: usize) -> &Elem {
        para::run(self.body(), i)
    }

    /// The paragraph and the styles, borrowed together.
    pub fn para_mut(&mut self, i: usize) -> (&mut Elem, &Styles) {
        let b = self.document.root.child_index("body").expect("body");
        let XNode::Elem(body) = &mut self.document.root.children[b] else { unreachable!() };
        let XNode::Elem(p) = &mut body.children[i] else { unreachable!() };
        (p, &self.styles)
    }

    /// Unwrap every `w:hyperlink` in document.xml, keeping its children.
    pub fn unwrap_hyperlinks(&mut self) {
        fn walk(e: &mut Elem) {
            let old = std::mem::take(&mut e.children);
            for c in old {
                match c {
                    XNode::Elem(mut ch) if ch.is_w("hyperlink") => {
                        walk(&mut ch);
                        e.children.extend(ch.children);
                    }
                    XNode::Elem(mut ch) => {
                        walk(&mut ch);
                        e.children.push(XNode::Elem(ch));
                    }
                    other => e.children.push(other),
                }
            }
        }
        walk(&mut self.document.root);
    }
}
