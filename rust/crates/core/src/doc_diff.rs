//! Compare documents and Merge into new file: ports of
//! `src/editor/doc-diff.ts` (text-only line diff, side-by-side rows with
//! word-level changes, outline colors) and `src/editor/doc-merge.ts` (the
//! union of two documents with conflicts picked per line).
//!
//! The TS walks ProseMirror containers (cards, analytic units, linked
//! copies, tables); here the document is a flat paragraph list, so a card
//! is a Tag / Analytic paragraph plus the body paragraphs after it
//! ([`Doc::card_range`]) and a linked copy is a run of paragraphs sharing a
//! zone id. Lines carry the paragraph they came from, so the UI can jump
//! straight to a heading's row instead of matching by text.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::model::{Doc, Kind, Para};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineType {
    Equal,
    Add,
    Remove,
}

/// One line of a document's text: its paragraph (None for the blank line
/// put before each card after the first).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub para: Option<usize>,
}

/// A diff entry; `a` / `b` index the two line lists (set for the sides the
/// line is on).
#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    pub ty: LineType,
    pub text: String,
    pub a: Option<usize>,
    pub b: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub text: String,
    pub changed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellType {
    Equal,
    Add,
    Remove,
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub ty: CellType,
    pub text: String,
    /// Word-level runs, on an edited line paired with its other version.
    pub segments: Option<Vec<Segment>>,
    /// Index into this side's line list (None for a blank cell).
    pub line: Option<usize>,
}

impl Cell {
    fn blank() -> Cell {
        Cell { ty: CellType::Blank, text: String::new(), segments: None, line: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub left: Cell,
    pub right: Cell,
}

/// The text a paragraph contributes: inline atoms (pictures, note
/// references) have no text, as in ProseMirror's `textContent`.
pub fn para_text(p: &Para) -> String {
    let t: String = p.text().chars().filter(|&c| c != '\u{FFFC}').collect();
    js_trim(&t).to_string()
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// `extractDiffLines`: one line per non-empty paragraph, a blank line
/// before each card (Tag / Analytic) after the first. A table's cells
/// each give a line.
pub fn extract_lines(doc: &Doc) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut saw_card = false;
    for (i, p) in doc.paras.iter().enumerate() {
        if matches!(p.kind, Kind::Tag | Kind::Analytic) {
            if saw_card {
                lines.push(Line { text: String::new(), para: None });
            }
            saw_card = true;
        }
        if p.kind == Kind::Raw {
            for cell in p.table.iter().flatten().flat_map(|c| c.split('\n')) {
                let t = js_trim(cell);
                if !t.is_empty() {
                    lines.push(Line { text: t.to_string(), para: Some(i) });
                }
            }
            continue;
        }
        let t = para_text(p);
        if !t.is_empty() {
            lines.push(Line { text: t, para: Some(i) });
        }
    }
    lines
}

/// `diffLines`: Myers' linear-space line diff. Within a changed stretch the
/// removes come first, then the adds.
pub fn diff_lines(a: &[&str], b: &[&str]) -> Vec<DiffLine> {
    let (al, bl) = (a.len(), b.len());
    let min = al.min(bl);
    let mut start = 0;
    while start < min && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0;
    while end < min - start && a[al - 1 - end] == b[bl - 1 - end] {
        end += 1;
    }
    let mut out = Vec::with_capacity(al.max(bl));
    for k in 0..start {
        out.push(DiffLine { ty: LineType::Equal, text: a[k].to_string(), a: Some(k), b: Some(k) });
    }
    diff_middle(&a[start..al - end], &b[start..bl - end], start, start, &mut out);
    for k in 0..end {
        out.push(DiffLine { ty: LineType::Equal, text: a[al - end + k].to_string(), a: Some(al - end + k), b: Some(bl - end + k) });
    }
    out
}

fn diff_middle<'s>(a: &[&'s str], b: &[&'s str], oa: usize, ob: usize, out: &mut Vec<DiffLine>) {
    let mut ids: HashMap<&'s str, i32> = HashMap::new();
    let mut id_of = |t: &'s str| -> i32 {
        let n = ids.len() as i32;
        *ids.entry(t).or_insert(n)
    };
    let ida: Vec<i32> = a.iter().map(|t| id_of(t)).collect();
    let idb: Vec<i32> = b.iter().map(|t| id_of(t)).collect();
    let n_ids = ids.len();
    let mut in_a = vec![false; n_ids];
    let mut in_b = vec![false; n_ids];
    for &i in &ida {
        in_a[i as usize] = true;
    }
    for &i in &idb {
        in_b[i as usize] = true;
    }
    let keep_a: Vec<usize> = (0..ida.len()).filter(|&i| in_b[ida[i] as usize]).collect();
    let keep_b: Vec<usize> = (0..idb.len()).filter(|&j| in_a[idb[j] as usize]).collect();
    let fa: Vec<i32> = keep_a.iter().map(|&i| ida[i]).collect();
    let fb: Vec<i32> = keep_b.iter().map(|&j| idb[j]).collect();
    let mut ma = Vec::new();
    let mut mb = Vec::new();
    myers_matches(&fa, &fb, &mut ma, &mut mb);

    let (mut i, mut j) = (0, 0);
    let flush = |to_i: usize, to_j: usize, i: &mut usize, j: &mut usize, out: &mut Vec<DiffLine>| {
        while *i < to_i {
            out.push(DiffLine { ty: LineType::Remove, text: a[*i].to_string(), a: Some(oa + *i), b: None });
            *i += 1;
        }
        while *j < to_j {
            out.push(DiffLine { ty: LineType::Add, text: b[*j].to_string(), a: None, b: Some(ob + *j) });
            *j += 1;
        }
    };
    for m in 0..ma.len() {
        let mi = keep_a[ma[m]];
        let mj = keep_b[mb[m]];
        flush(mi, mj, &mut i, &mut j, out);
        out.push(DiffLine { ty: LineType::Equal, text: a[i].to_string(), a: Some(oa + i), b: Some(ob + j) });
        i += 1;
        j += 1;
    }
    flush(a.len(), b.len(), &mut i, &mut j, out);
}

/// One longest common subsequence of `a` and `b`, as index pairs in order.
fn myers_matches(a: &[i32], b: &[i32], ma: &mut Vec<usize>, mb: &mut Vec<usize>) {
    if a.is_empty() || b.is_empty() {
        return;
    }
    let size = a.len() + b.len() + 3;
    let mut st = Snake { a, b, vf: vec![0; size], vb: vec![0; size], off: ((size - 1) >> 1) as i64 };
    st.solve(0, a.len(), 0, b.len(), ma, mb);
}

struct Snake<'a> {
    a: &'a [i32],
    b: &'a [i32],
    vf: Vec<i64>,
    vb: Vec<i64>,
    off: i64,
}

impl Snake<'_> {
    fn solve(&mut self, mut alo: usize, mut ahi: usize, mut blo: usize, mut bhi: usize, ma: &mut Vec<usize>, mb: &mut Vec<usize>) {
        let (a, b) = (self.a, self.b);
        let mut suffix = 0;
        while alo < ahi && blo < bhi && a[alo] == b[blo] {
            ma.push(alo);
            mb.push(blo);
            alo += 1;
            blo += 1;
        }
        while alo < ahi && blo < bhi && a[ahi - 1] == b[bhi - 1] {
            ahi -= 1;
            bhi -= 1;
            suffix += 1;
        }
        if alo < ahi && blo < bhi {
            let (n, m) = (ahi - alo, bhi - blo);
            let (x, y, u, v) = self.middle_snake(alo, n, blo, m);
            self.solve(alo, alo + x, blo, blo + y, ma, mb);
            for t in 0..u - x {
                ma.push(alo + x + t);
                mb.push(blo + y + t);
            }
            self.solve(alo + u, ahi, blo + v, bhi, ma, mb);
        }
        for t in 0..suffix {
            ma.push(ahi + t);
            mb.push(bhi + t);
        }
    }

    fn middle_snake(&mut self, alo: usize, n: usize, blo: usize, m: usize) -> (usize, usize, usize, usize) {
        let (a, b, off) = (self.a, self.b, self.off);
        let (ni, mi) = (n as i64, m as i64);
        let delta = ni - mi;
        let odd = delta & 1 != 0;
        let max_d = (ni + mi + 1) >> 1;
        let ix = |k: i64| (off + k) as usize;
        self.vf[ix(1)] = 0;
        self.vb[ix(1)] = 0;
        for d in 0..=max_d {
            let mut k = -d;
            while k <= d {
                let mut x = if k == -d || (k != d && self.vf[ix(k - 1)] < self.vf[ix(k + 1)]) {
                    self.vf[ix(k + 1)]
                } else {
                    self.vf[ix(k - 1)] + 1
                };
                let mut y = x - k;
                let (sx, sy) = (x, y);
                while x < ni && y < mi && a[alo + x as usize] == b[blo + y as usize] {
                    x += 1;
                    y += 1;
                }
                self.vf[ix(k)] = x;
                let kr = delta - k;
                if odd && kr >= -(d - 1) && kr <= d - 1 && x + self.vb[ix(kr)] >= ni {
                    return (sx as usize, sy as usize, x as usize, y as usize);
                }
                k += 2;
            }
            let mut k = -d;
            while k <= d {
                let mut x = if k == -d || (k != d && self.vb[ix(k - 1)] < self.vb[ix(k + 1)]) {
                    self.vb[ix(k + 1)]
                } else {
                    self.vb[ix(k - 1)] + 1
                };
                let mut y = x - k;
                let (sx, sy) = (x, y);
                while x < ni && y < mi && a[alo + (ni - 1 - x) as usize] == b[blo + (mi - 1 - y) as usize] {
                    x += 1;
                    y += 1;
                }
                self.vb[ix(k)] = x;
                let kf = delta - k;
                if !odd && kf >= -d && kf <= d && x + self.vf[ix(kf)] >= ni {
                    return ((ni - x) as usize, (mi - y) as usize, (ni - sx) as usize, (mi - sy) as usize);
                }
                k += 2;
            }
        }
        (0, 0, 0, 0)
    }
}

/// `toDiffRows`: equal lines share a row; a changed region is aligned by
/// `alignRegion`.
pub fn to_rows(lines: &[DiffLine]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        if l.ty == LineType::Equal {
            rows.push(Row {
                left: Cell { ty: CellType::Equal, text: l.text.clone(), segments: None, line: l.a },
                right: Cell { ty: CellType::Equal, text: l.text.clone(), segments: None, line: l.b },
            });
            i += 1;
            continue;
        }
        let mut removes: Vec<(&str, Option<usize>)> = Vec::new();
        let mut adds: Vec<(&str, Option<usize>)> = Vec::new();
        while i < lines.len() && lines[i].ty != LineType::Equal {
            let l = &lines[i];
            if l.ty == LineType::Remove {
                removes.push((&l.text, l.a));
            } else {
                adds.push((&l.text, l.b));
            }
            i += 1;
        }
        rows.extend(align_region(&removes, &adds));
    }
    rows
}

const PAIR_SIMILARITY: f64 = 0.5;
const MAX_REGION_PAIRS: usize = 10_000;
const MAX_WORD_CELLS: usize = 250_000;

fn token_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"[\s\x{FEFF}]+|[\p{L}\p{N}_]+(?:['\x{2019}][\p{L}\p{N}_]+)*|[^\s\x{FEFF}\p{L}\p{N}_]").unwrap())
}

fn tokenize(text: &str) -> Vec<&str> {
    token_re().find_iter(text).map(|m| m.as_str()).collect()
}

fn is_space_tok(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_whitespace() || c == '\u{FEFF}')
}

fn word_bag(text: &str) -> (HashMap<String, usize>, usize) {
    let mut bag = HashMap::new();
    let mut n = 0;
    for t in tokenize(text) {
        if is_space_tok(t) {
            continue;
        }
        *bag.entry(t.to_lowercase()).or_insert(0) += 1;
        n += 1;
    }
    (bag, n)
}

fn similarity(a: &(HashMap<String, usize>, usize), b: &(HashMap<String, usize>, usize)) -> f64 {
    if a.1 == 0 || b.1 == 0 {
        return 0.0;
    }
    let shared: usize = a.0.iter().map(|(w, c)| b.0.get(w).map_or(0, |o| (*c).min(*o))).sum();
    (2 * shared) as f64 / (a.1 + b.1) as f64
}

fn align_region(removes: &[(&str, Option<usize>)], adds: &[(&str, Option<usize>)]) -> Vec<Row> {
    let (r, a) = (removes.len(), adds.len());
    if r == 0 || a == 0 || r * a > MAX_REGION_PAIRS {
        return zip_unpaired(removes, adds);
    }
    let bags_r: Vec<_> = removes.iter().map(|(t, _)| word_bag(t)).collect();
    let bags_a: Vec<_> = adds.iter().map(|(t, _)| word_bag(t)).collect();
    let mut sim = vec![0f64; r * a];
    for x in 0..r {
        for y in 0..a {
            sim[x * a + y] = similarity(&bags_r[x], &bags_a[y]);
        }
    }
    let w = a + 1;
    let mut best = vec![0f64; (r + 1) * w];
    for x in (0..r).rev() {
        for y in (0..a).rev() {
            let mut v = best[(x + 1) * w + y].max(best[x * w + y + 1]);
            let s = sim[x * a + y];
            if s >= PAIR_SIMILARITY {
                v = v.max(s + best[(x + 1) * w + y + 1]);
            }
            best[x * w + y] = v;
        }
    }
    let mut rows = Vec::new();
    let (mut x, mut y, mut fx, mut fy) = (0, 0, 0, 0);
    while x < r && y < a {
        let s = sim[x * a + y];
        if s >= PAIR_SIMILARITY && best[x * w + y] == s + best[(x + 1) * w + y + 1] {
            rows.extend(zip_unpaired(&removes[fx..x], &adds[fy..y]));
            let (l, rr) = word_diff(removes[x].0, adds[y].0);
            rows.push(Row {
                left: Cell { ty: CellType::Remove, text: removes[x].0.to_string(), segments: Some(l), line: removes[x].1 },
                right: Cell { ty: CellType::Add, text: adds[y].0.to_string(), segments: Some(rr), line: adds[y].1 },
            });
            x += 1;
            y += 1;
            fx = x;
            fy = y;
        } else if best[x * w + y] == best[(x + 1) * w + y] {
            x += 1;
        } else {
            y += 1;
        }
    }
    rows.extend(zip_unpaired(&removes[fx..], &adds[fy..]));
    rows
}

fn zip_unpaired(removes: &[(&str, Option<usize>)], adds: &[(&str, Option<usize>)]) -> Vec<Row> {
    (0..removes.len().max(adds.len()))
        .map(|k| Row {
            left: removes.get(k).map_or_else(Cell::blank, |(t, l)| Cell { ty: CellType::Remove, text: t.to_string(), segments: None, line: *l }),
            right: adds.get(k).map_or_else(Cell::blank, |(t, l)| Cell { ty: CellType::Add, text: t.to_string(), segments: None, line: *l }),
        })
        .collect()
}

/// `wordDiff`: token LCS of one edited line; each side's runs marked
/// `changed` where a token is only on that side.
pub fn word_diff(a: &str, b: &str) -> (Vec<Segment>, Vec<Segment>) {
    let ta = tokenize(a);
    let tb = tokenize(b);
    let min = ta.len().min(tb.len());
    let mut start = 0;
    while start < min && ta[start] == tb[start] {
        start += 1;
    }
    let mut end = 0;
    while end < min - start && ta[ta.len() - 1 - end] == tb[tb.len() - 1 - end] {
        end += 1;
    }
    let mid_a = &ta[start..ta.len() - end];
    let mid_b = &tb[start..tb.len() - end];
    let (n, m) = (mid_a.len(), mid_b.len());
    let mut keep_a = vec![false; n];
    let mut keep_b = vec![false; m];
    if n * m <= MAX_WORD_CELLS {
        let w = m + 1;
        let mut dp = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * w + j] = if mid_a[i] == mid_b[j] { dp[(i + 1) * w + j + 1] + 1 } else { dp[(i + 1) * w + j].max(dp[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if mid_a[i] == mid_b[j] {
                keep_a[i] = true;
                keep_b[j] = true;
                i += 1;
                j += 1;
            } else if dp[(i + 1) * w + j] >= dp[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let flags = |keep: &[bool]| -> Vec<bool> {
        let mut f = vec![false; start];
        f.extend(keep.iter().map(|k| !k));
        f.extend(std::iter::repeat_n(false, end));
        f
    };
    (to_segments(&ta, flags(&keep_a)), to_segments(&tb, flags(&keep_b)))
}

fn to_segments(tokens: &[&str], mut changed: Vec<bool>) -> Vec<Segment> {
    let n = tokens.len();
    let space = |k: usize| tokens[k].chars().all(|c| c.is_whitespace() || c == '\u{FEFF}');
    let at = |c: &[bool], k: isize| k >= 0 && (k as usize) < n && c[k as usize];
    for k in 0..n {
        if changed[k] && space(k) && !(at(&changed, k as isize - 1) && at(&changed, k as isize + 1)) {
            changed[k] = false;
        }
    }
    for k in 1..n.saturating_sub(1) {
        if !changed[k] && changed[k - 1] && changed[k + 1] && space(k) {
            changed[k] = true;
        }
    }
    let mut out: Vec<Segment> = Vec::new();
    for k in 0..n {
        match out.last_mut() {
            Some(l) if l.changed == changed[k] => l.text.push_str(tokens[k]),
            _ => out.push(Segment { text: tokens[k].to_string(), changed: changed[k] }),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Summary {
    pub added: usize,
    pub removed: usize,
    pub unchanged: usize,
}

pub fn summarize(lines: &[DiffLine]) -> Summary {
    let mut s = Summary::default();
    for l in lines {
        match l.ty {
            LineType::Add => s.added += 1,
            LineType::Remove => s.removed += 1,
            LineType::Equal => s.unchanged += 1,
        }
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMark {
    Equal,
    Add,
    Remove,
    Partial,
}

/// `cellMark`: None for a blank cell; Partial for an edited line that
/// shares words with its pair.
pub fn cell_mark(c: &Cell) -> Option<LineMark> {
    match c.ty {
        CellType::Blank => None,
        CellType::Equal => Some(LineMark::Equal),
        t => {
            if let Some(s) = &c.segments {
                if s.iter().any(|x| x.changed) && s.iter().any(|x| !x.changed && !js_trim(&x.text).is_empty()) {
                    return Some(LineMark::Partial);
                }
            }
            Some(if t == CellType::Add { LineMark::Add } else { LineMark::Remove })
        }
    }
}

/// `outlineDiffStatuses`: for each outline heading (by paragraph index),
/// Add / Remove (its whole section is new / gone) or Partial; identical
/// sections are absent. `marks` gives the mark of each paragraph's line.
pub fn outline_statuses(doc: &Doc, marks: &HashMap<usize, LineMark>) -> HashMap<usize, LineMark> {
    let entries: Vec<(usize, u8)> = doc.outline().into_iter().map(|o| (o.para, o.level)).collect();
    let lines: Vec<(usize, LineMark)> =
        doc.paras.iter().enumerate().filter(|(_, p)| !para_text(p).is_empty()).map(|(i, _)| (i, *marks.get(&i).unwrap_or(&LineMark::Equal))).collect();
    let mut out = HashMap::new();
    for (k, &(pos, level)) in entries.iter().enumerate() {
        let end = entries[k + 1..].iter().find(|(_, l)| *l <= level).map_or(doc.paras.len(), |(p, _)| *p);
        let mut status: Option<LineMark> = None;
        for &(lp, m) in &lines {
            if lp < pos || lp >= end {
                continue;
            }
            status = Some(match status {
                None => m,
                Some(s) if s != m => LineMark::Partial,
                Some(s) => s,
            });
            if status == Some(LineMark::Partial) {
                break;
            }
        }
        if let Some(s) = status.filter(|s| *s != LineMark::Equal) {
            out.insert(pos, s);
        }
    }
    out
}

/// Everything the Compare view shows for two documents.
pub struct Comparison {
    pub lines_a: Vec<Line>,
    pub lines_b: Vec<Line>,
    pub diff: Vec<DiffLine>,
    pub rows: Vec<Row>,
    pub summary: Summary,
}

pub fn compare(a: &Doc, b: &Doc) -> Comparison {
    let lines_a = extract_lines(a);
    let lines_b = extract_lines(b);
    let ta: Vec<&str> = lines_a.iter().map(|l| l.text.as_str()).collect();
    let tb: Vec<&str> = lines_b.iter().map(|l| l.text.as_str()).collect();
    let diff = diff_lines(&ta, &tb);
    let rows = to_rows(&diff);
    let summary = summarize(&diff);
    Comparison { lines_a, lines_b, diff, rows, summary }
}

// ── Merge (doc-merge.ts) ─────────────────────────────────────────────

/// One mergeable line: a paragraph, or a whole linked copy (a top-level
/// container in the TS, merged as one piece).
#[derive(Clone, Debug)]
pub struct MergeUnit {
    pub text: String,
    /// Paragraph range in its own document.
    pub paras: std::ops::Range<usize>,
    /// Inside a card or analytic unit (of this heading kind).
    pub parent: Option<Kind>,
    /// The card's heading (starts a card).
    pub first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    A,
    B,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Both,
    A,
    B,
}

#[derive(Clone, Debug)]
pub enum MergeItem {
    Unit { unit: MergeUnit, from: From },
    Conflict { a: MergeUnit, b: MergeUnit, choice: Choice },
}

#[derive(Clone, Debug)]
pub struct MergePlan {
    pub items: Vec<MergeItem>,
    pub only_a: usize,
    pub only_b: usize,
    pub conflicts: usize,
}

/// `extractMergeUnits`: empty paragraphs are dropped, except a card's
/// heading.
pub fn extract_merge_units(doc: &Doc) -> Vec<MergeUnit> {
    let ps = &doc.paras;
    let mut units = Vec::new();
    let mut i = 0;
    while i < ps.len() {
        if let Some(z) = ps[i].zone {
            let mut end = i + 1;
            while end < ps.len() && ps[end].zone == Some(z) {
                end += 1;
            }
            let text: String = ps[i..end].iter().map(|p| p.text().chars().filter(|&c| c != '\u{FFFC}').collect::<String>()).collect();
            let text = js_trim(&text).to_string();
            let live = doc.zones.iter().find(|x| x.id == z).is_some_and(|x| x.live_view);
            let text = if text.is_empty() { if live { "[self_ref]".into() } else { "[transclusion_ref]".into() } } else { text };
            units.push(MergeUnit { text, paras: i..end, parent: None, first: false });
            i = end;
            continue;
        }
        let push = |units: &mut Vec<MergeUnit>, k: usize, parent: Option<Kind>, first: bool| {
            let p = &ps[k];
            let text = if p.kind == Kind::Raw {
                let t = js_trim(&p.table.iter().flatten().flat_map(|c| c.split('\n')).collect::<String>()).to_string();
                if t.is_empty() { "[table]".to_string() } else { t }
            } else {
                para_text(p)
            };
            if text.is_empty() && !first && p.kind != Kind::Raw {
                return;
            }
            units.push(MergeUnit { text, paras: k..k + 1, parent, first });
        };
        if matches!(ps[i].kind, Kind::Tag | Kind::Analytic) {
            let mut end = i + 1;
            while end < ps.len() && matches!(ps[end].kind, Kind::Normal | Kind::Undertag | Kind::Raw) && ps[end].zone.is_none() {
                end += 1;
            }
            for k in i..end {
                push(&mut units, k, Some(ps[i].kind), k == i);
            }
            i = end;
        } else {
            push(&mut units, i, None, false);
            i += 1;
        }
    }
    units
}

/// `planMerge`: the union of the two documents; conflicts default to the
/// first document's version.
pub fn plan_merge(a: &Doc, b: &Doc) -> MergePlan {
    let ua = extract_merge_units(a);
    let ub = extract_merge_units(b);
    let ta: Vec<&str> = ua.iter().map(|u| u.text.as_str()).collect();
    let tb: Vec<&str> = ub.iter().map(|u| u.text.as_str()).collect();
    let lines = diff_lines(&ta, &tb);
    let mut items = Vec::new();
    let (mut only_a, mut only_b, mut conflicts) = (0, 0, 0);
    let (mut i, mut j, mut k) = (0, 0, 0);
    while k < lines.len() {
        if lines[k].ty == LineType::Equal {
            items.push(MergeItem::Unit { unit: ua[i].clone(), from: From::Both });
            i += 1;
            j += 1;
            k += 1;
            continue;
        }
        let mut end = k;
        while end < lines.len() && lines[end].ty != LineType::Equal {
            end += 1;
        }
        for row in to_rows(&lines[k..end]) {
            let left = row.left.ty != CellType::Blank;
            let right = row.right.ty != CellType::Blank;
            if left && right {
                items.push(MergeItem::Conflict { a: ua[i].clone(), b: ub[j].clone(), choice: Choice::A });
                i += 1;
                j += 1;
                conflicts += 1;
            } else if left {
                items.push(MergeItem::Unit { unit: ua[i].clone(), from: From::A });
                i += 1;
                only_a += 1;
            } else if right {
                items.push(MergeItem::Unit { unit: ub[j].clone(), from: From::B });
                j += 1;
                only_b += 1;
            }
        }
        k = end;
    }
    MergePlan { items, only_a, only_b, conflicts }
}

/// `buildMerged`: the chosen paragraphs in order. A card child whose card
/// didn't make it in follows whatever comes before it, which in a flat
/// document is the same as the TS's "plain block". Comment threads and
/// linked copies come along, with the second document's ids renumbered
/// where they would clash with the first's.
pub fn build_merged(plan: &MergePlan, a: &Doc, b: &Doc) -> Doc {
    let mut picks: Vec<(&MergeUnit, bool)> = Vec::new(); // (unit, from b)
    for item in &plan.items {
        match item {
            MergeItem::Unit { unit, from } => picks.push((unit, *from == From::B)),
            MergeItem::Conflict { a, b, choice } => match choice {
                Choice::A => picks.push((a, false)),
                Choice::B => picks.push((b, true)),
                Choice::Both => {
                    picks.push((a, false));
                    picks.push((b, true));
                }
            },
        }
    }
    let mut out = Doc { paras: Vec::new(), doc_id: None, raw_namespaces: a.raw_namespaces.clone(), threads: Vec::new(), zones: Vec::new() };
    for (ns, uri) in &b.raw_namespaces {
        if !out.raw_namespaces.iter().any(|(n, _)| n == ns) {
            out.raw_namespaces.push((ns.clone(), uri.clone()));
        }
    }
    let a_threads: std::collections::HashSet<&str> = a.threads.iter().map(|t| t.id.as_str()).collect();
    let mut thread_map: HashMap<(bool, String), String> = HashMap::new();
    let mut zone_map: HashMap<(bool, u32), u32> = HashMap::new();
    for (unit, from_b) in picks {
        let src = if from_b { b } else { a };
        for p in &src.paras[unit.paras.clone()] {
            let mut p = p.clone();
            for r in &mut p.runs {
                for c in &mut r.marks.comments {
                    let key = (from_b, c.clone());
                    let id = thread_map.entry(key).or_insert_with(|| {
                        let mut suffix = String::new();
                        if from_b {
                            let mut n = 1;
                            while a_threads.contains(format!("{c}{suffix}").as_str()) {
                                suffix = format!("-b{n}");
                                n += 1;
                            }
                        }
                        if let Some(t) = src.threads.iter().find(|t| &t.id == c) {
                            let mut t = t.clone();
                            t.id = format!("{}{suffix}", t.id);
                            for cm in &mut t.comments {
                                cm.id = format!("{}{suffix}", cm.id);
                                if let Some(pid) = &mut cm.parent_id {
                                    *pid = format!("{pid}{suffix}");
                                }
                            }
                            out.threads.push(t);
                        }
                        format!("{c}{suffix}")
                    });
                    *c = id.clone();
                }
            }
            if let Some(z) = p.zone {
                let next = out.zones.iter().map(|z| z.id).max().unwrap_or(0) + 1;
                let id = *zone_map.entry((from_b, z)).or_insert_with(|| {
                    if let Some(zone) = src.zones.iter().find(|x| x.id == z) {
                        let mut zone = zone.clone();
                        zone.id = next;
                        out.zones.push(zone);
                    }
                    next
                });
                p.zone = Some(id);
            }
            out.paras.push(p);
        }
    }
    out.ensure_nonempty();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Run};

    fn para(kind: Kind, t: &str) -> Para {
        Para::new(kind, vec![Run::new(t, Marks::default())])
    }

    fn lines(d: &[DiffLine]) -> Vec<String> {
        d.iter()
            .map(|l| {
                let c = match l.ty {
                    LineType::Equal => ' ',
                    LineType::Add => '+',
                    LineType::Remove => '-',
                };
                format!("{c}{}", l.text)
            })
            .collect()
    }

    #[test]
    fn line_diff_is_a_minimal_edit_script() {
        let a = ["a", "b", "c", "d", "e"];
        let b = ["a", "x", "c", "e", "f"];
        assert_eq!(lines(&diff_lines(&a, &b)), ["  a", "-b", "+x", " c", "-d", " e", "+f"].map(|s| s.trim_start_matches(' ').to_string()).map(|s| if s == "a" || s == "c" || s == "e" { format!(" {s}") } else { s }));
    }

    #[test]
    fn diff_reconstructs_both_sides() {
        // Pseudo-random line lists: the diff must give back both.
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..200 {
            let a: Vec<String> = (0..rnd() % 40).map(|_| format!("l{}", rnd() % 8)).collect();
            let b: Vec<String> = (0..rnd() % 40).map(|_| format!("l{}", rnd() % 8)).collect();
            let ar: Vec<&str> = a.iter().map(String::as_str).collect();
            let br: Vec<&str> = b.iter().map(String::as_str).collect();
            let d = diff_lines(&ar, &br);
            let back_a: Vec<&str> = d.iter().filter(|l| l.ty != LineType::Add).map(|l| l.text.as_str()).collect();
            let back_b: Vec<&str> = d.iter().filter(|l| l.ty != LineType::Remove).map(|l| l.text.as_str()).collect();
            assert_eq!(back_a, ar);
            assert_eq!(back_b, br);
            // LCS length: equal count matches a DP LCS.
            let n = ar.len();
            let m = br.len();
            let mut dp = vec![vec![0usize; m + 1]; n + 1];
            for i in (0..n).rev() {
                for j in (0..m).rev() {
                    dp[i][j] = if ar[i] == br[j] { dp[i + 1][j + 1] + 1 } else { dp[i + 1][j].max(dp[i][j + 1]) };
                }
            }
            assert_eq!(summarize(&d).unchanged, dp[0][0]);
        }
    }

    #[test]
    fn edited_lines_pair_with_word_changes() {
        let d = diff_lines(&["the quick brown fox"], &["the slow brown fox"]);
        let rows = to_rows(&d);
        assert_eq!(rows.len(), 1);
        let l = rows[0].left.segments.as_ref().unwrap();
        assert_eq!(l, &vec![
            Segment { text: "the ".into(), changed: false },
            Segment { text: "quick".into(), changed: true },
            Segment { text: " brown fox".into(), changed: false },
        ]);
        assert_eq!(cell_mark(&rows[0].left), Some(LineMark::Partial));
    }

    #[test]
    fn extract_puts_a_blank_between_cards() {
        let doc = Doc::new(vec![para(Kind::Block, "B"), para(Kind::Tag, "T1"), para(Kind::Normal, " body "), para(Kind::Normal, ""), para(Kind::Tag, "T2")]);
        let l: Vec<String> = extract_lines(&doc).into_iter().map(|l| l.text).collect();
        assert_eq!(l, ["B", "T1", "body", "", "T2"]);
    }

    #[test]
    fn outline_marks_sections() {
        let a = Doc::new(vec![para(Kind::Block, "B"), para(Kind::Tag, "T"), para(Kind::Normal, "same"), para(Kind::Tag, "Gone"), para(Kind::Normal, "x")]);
        let b = Doc::new(vec![para(Kind::Block, "B"), para(Kind::Tag, "T"), para(Kind::Normal, "same")]);
        let c = compare(&a, &b);
        let mut marks = HashMap::new();
        for r in &c.rows {
            if let (Some(l), Some(m)) = (r.left.line, cell_mark(&r.left)) {
                if let Some(p) = c.lines_a[l].para {
                    marks.insert(p, m);
                }
            }
        }
        let s = outline_statuses(&a, &marks);
        assert_eq!(s.get(&0), Some(&LineMark::Partial));
        assert_eq!(s.get(&1), None);
        assert_eq!(s.get(&3), Some(&LineMark::Remove));
    }

    #[test]
    fn merge_takes_the_union_and_conflicts() {
        // Unrelated lines in one changed stretch zip side by side and count
        // as conflicts too (as in the TS); lone extras are kept.
        let a = Doc::new(vec![para(Kind::Tag, "Only A"), para(Kind::Tag, "Tag one"), para(Kind::Normal, "the quick brown fox")]);
        let b = Doc::new(vec![para(Kind::Tag, "Tag one"), para(Kind::Normal, "the slow brown fox"), para(Kind::Tag, "Only B")]);
        let mut plan = plan_merge(&a, &b);
        assert_eq!((plan.only_a, plan.only_b, plan.conflicts), (1, 1, 1));
        let texts = |d: &Doc| d.paras.iter().map(|p| p.text()).collect::<Vec<_>>();
        assert_eq!(texts(&build_merged(&plan, &a, &b)), ["Only A", "Tag one", "the quick brown fox", "Only B"]);
        for it in &mut plan.items {
            if let MergeItem::Conflict { choice, .. } = it {
                *choice = Choice::Both;
            }
        }
        assert_eq!(texts(&build_merged(&plan, &a, &b)), ["Only A", "Tag one", "the quick brown fox", "the slow brown fox", "Only B"]);
    }

    #[test]
    fn merge_keeps_comment_threads_without_clashes() {
        use crate::model::{Comment, Thread};
        let mut a = Doc::new(vec![para(Kind::Normal, "x")]);
        let mut b = Doc::new(vec![para(Kind::Normal, "y")]);
        a.paras[0].runs[0].marks.comments = vec!["1".into()];
        b.paras[0].runs[0].marks.comments = vec!["1".into()];
        let c = |id: &str, parent: Option<&str>| Comment {
            id: id.into(),
            author: String::new(),
            initials: String::new(),
            date: String::new(),
            text: "t".into(),
            kind: "human".into(),
            parent_id: parent.map(str::to_string),
            resolved: false,
        };
        a.threads.push(Thread { id: "1".into(), comments: vec![c("1", None)] });
        b.threads.push(Thread { id: "1".into(), comments: vec![c("1", None), c("2", Some("1"))] });
        let mut plan = plan_merge(&a, &b);
        for it in &mut plan.items {
            if let MergeItem::Conflict { choice, .. } = it {
                *choice = Choice::Both;
            }
        }
        let m = build_merged(&plan, &a, &b);
        let ids: Vec<&str> = m.threads.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["1", "1-b1"]);
        assert_eq!(m.paras[1].runs[0].marks.comments, vec!["1-b1".to_string()]);
        assert_eq!(m.threads[1].comments[1].parent_id.as_deref(), Some("1-b1"));
    }
}
