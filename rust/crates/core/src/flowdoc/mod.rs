//! The flow (`flow-model.ts`): a policy-debate flow sheet docked at the
//! bottom of the window and saved as .xlsx. The data and the pure edits on
//! it; the dock is `app/flowdock.rs` in the app crate.
//!
//! - [`xlsx`]: read and write the .xlsx files (`flow-xlsx.ts`)
//! - [`ops`]: co-flowing operations and undo (`flow-sync-ops.ts`)
//! - [`cite`], [`receive`]: turning a sent card into rows
//!   (`flow-cite.ts`, `flow-receive.ts`)
//! - [`find`]: ⌘F in the flow (`flow-find.ts`)
//! - [`lines`]: the colors of the lines between cells (`flow-lines.ts`)
//!
//! (`flow.rs` beside this folder is the unrelated Verbatim Flow bridge.)

pub mod cite;
pub mod classify;
pub mod find;
pub mod lines;
pub mod ops;
pub mod receive;
pub mod xlsx;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Policy's speech columns, left to right (`FLOW_COLUMNS`): every flow's
/// unless it carries its own ([`FlowDoc::columns`]).
pub const COLUMNS: [&str; 7] = ["1AC", "1NC", "2AC", "2NC/1NR", "1AR", "2NR", "2AR"];
/// Public Forum's speeches when aff speaks first, and when neg does.
pub const PF_COLUMNS: [&str; 8] = ["AC", "NC", "AR", "NR", "AS", "NS", "AFF", "NFF"];
pub const PF_COLUMNS_NEG_FIRST: [&str; 8] = ["NC", "AC", "NR", "AR", "NS", "AS", "NFF", "AFF"];
const SHEETS_PF: [&str; 2] = ["Pro", "Con"];
pub const MIN_COLUMNS: usize = 2;
pub const MAX_COLUMNS: usize = 12;
pub const DEFAULT_ROWS: usize = 100;
/// The most rows a tab has.
pub const MAX_ROWS: usize = 999;

const SHEETS_ADVANTAGE: [&str; 7] = ["Adv 1", "Adv 2", "Adv 3", "Off 1", "Off 2", "Off 3", "Off 4"];
const SHEETS_STOCK_ISSUES: [&str; 7] = ["Inherency", "Harms", "Solvency", "Off 1", "Off 2", "Off 3", "Off 4"];

/// Who speaks first in a Public Forum flow with these columns; None when
/// they aren't Public Forum's.
pub fn pf_first_side(columns: Option<&[String]>) -> Option<Side> {
    let c = columns?;
    if *c == PF_COLUMNS {
        Some(Side::Aff)
    } else if *c == PF_COLUMNS_NEG_FIRST {
        Some(Side::Neg)
    } else {
        None
    }
}

/// `cleanColumns`: trimmed, blanks dropped, each at most 24 characters, at
/// most [`MAX_COLUMNS`]. None when fewer than [`MIN_COLUMNS`] are left.
pub fn clean_columns<'a>(raw: impl IntoIterator<Item = &'a str>) -> Option<Vec<String>> {
    let out: Vec<String> = raw.into_iter().map(|n| n.trim().chars().take(24).collect::<String>()).filter(|n| !n.is_empty()).take(MAX_COLUMNS).collect();
    (out.len() >= MIN_COLUMNS).then_some(out)
}

/// The columns a format ("policy", "pf" or "custom") gives a new flow; None
/// means policy's. `custom` is a comma-separated list.
pub fn columns_for_format(format: &str, custom: &str) -> Option<Vec<String>> {
    match format {
        "pf" => Some(PF_COLUMNS.map(String::from).to_vec()),
        "custom" => clean_columns(custom.split(',')),
        _ => None,
    }
}

/// Columns worth storing: not policy's.
fn own_columns(c: Option<Vec<String>>) -> Option<Vec<String>> {
    c.filter(|c| *c != COLUMNS)
}

/// Where a column goes when a PF flow's speaking order is switched.
pub fn swap_pf_column(col: usize) -> usize {
    col ^ 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Dunder,
    Strike,
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// One cell: its text, whole-cell styles, indent (0–3), and the token of the
/// card it was sent from.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Cell {
    pub text: String,
    #[serde(skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub underline: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub dunder: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub indent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

impl Cell {
    pub fn text(t: impl Into<String>) -> Self {
        Cell { text: t.into(), ..Default::default() }
    }

    pub fn mark(&self, m: Mark) -> bool {
        match m {
            Mark::Bold => self.bold,
            Mark::Italic => self.italic,
            Mark::Underline => self.underline,
            Mark::Dunder => self.dunder,
            Mark::Strike => self.strike,
        }
    }

    pub fn set_mark(&mut self, m: Mark, on: bool) {
        match m {
            Mark::Bold => self.bold = on,
            Mark::Italic => self.italic = on,
            Mark::Underline => self.underline = on,
            Mark::Dunder => self.dunder = on,
            Mark::Strike => self.strike = on,
        }
    }

    fn clear_marks(&mut self) {
        (self.bold, self.italic, self.underline, self.dunder, self.strike) = (false, false, false, false, false);
    }

    /// A cell with no text and no formatting is not stored.
    fn is_blank(&self) -> bool {
        self.text.is_empty() && !self.bold && !self.italic && !self.underline && !self.dunder && !self.strike && self.indent == 0
    }

    /// `coerceCell`: a stored cell, including ones saved with the older
    /// Verbatim `style` field. None when it isn't a cell.
    pub fn from_json(v: &Value) -> Option<Cell> {
        let on = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
        let mut c = Cell {
            text: v.get("text")?.as_str()?.to_string(),
            bold: on("bold"),
            italic: on("italic"),
            underline: on("underline"),
            dunder: on("dunder"),
            strike: on("strike"),
            indent: v.get("indent").and_then(Value::as_f64).filter(|n| *n > 0.0).map_or(0, |n| (n.round() as i64).clamp(0, 3) as u8),
            src: v.get("src").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
        };
        let style = v.get("style").and_then(Value::as_str).unwrap_or("");
        c.dunder |= matches!(style, "hat" | "pocket");
        c.bold |= matches!(style, "pocket" | "tag");
        c.underline |= style == "block" && !c.dunder;
        c.italic |= style == "analytic";
        if c.dunder {
            c.underline = false;
        }
        Some(c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Aff,
    Neg,
}

/// A hand-drawn arrow; its ends are fractions of the grid's size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrow {
    pub id: String,
    pub fx1: f64,
    pub fy1: f64,
    pub fx2: f64,
    pub fy2: f64,
}

impl Arrow {
    /// `coerceArrows` for one arrow.
    pub fn from_json(v: &Value) -> Option<Arrow> {
        let f = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 1.0));
        Some(Arrow {
            id: v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map_or_else(new_id, str::to_string),
            fx1: f("fx1")?,
            fy1: f("fy1")?,
            fx2: f("fx2")?,
            fy2: f("fy2")?,
        })
    }
}

pub type Cells = BTreeMap<(usize, usize), Cell>;

/// Cells keyed `row:col`, as the Electron app stores them.
mod cells_json {
    use super::*;
    use serde::ser::SerializeMap;
    pub fn serialize<S: serde::Serializer>(c: &Cells, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(c.len()))?;
        for ((r, col), v) in c {
            m.serialize_entry(&cell_key(*r, *col), v)?;
        }
        m.end()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sheet {
    pub id: String,
    pub name: String,
    pub side: Side,
    pub rows: usize,
    #[serde(with = "cells_json")]
    pub cells: Cells,
    pub arrows: Vec<Arrow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FlowDoc {
    pub v: u32,
    pub sheets: Vec<Sheet>,
    #[serde(rename = "activeSheet")]
    pub active_sheet: String,
    /// The speech columns, when not policy's. Set when the flow starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct CellPos {
    pub row: usize,
    pub col: usize,
}

impl CellPos {
    pub fn new(row: usize, col: usize) -> Self {
        CellPos { row, col }
    }
}

pub fn cell_key(row: usize, col: usize) -> String {
    format!("{row}:{col}")
}

pub fn parse_cell_key(key: &str) -> Option<(usize, usize)> {
    let (r, c) = key.split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(r) && digits(c)).then(|| Some((r.parse().ok()?, c.parse().ok()?))).flatten()
}

pub fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("s{}{n:x}", &uuid::Uuid::new_v4().simple().to_string()[..16])
}

/// "Off 1", "Neg", "T" … → neg; "Adv 1", "Harms", "Case" … → aff.
pub fn guess_side(name: &str) -> Side {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(^|[\s\-_/(])(off|neg|da|cp|pic|k|t|theory|disad|disadvantage|counterplan|kritik|topicality)($|[\s\-_/):\d])").unwrap()
    });
    if re.is_match(&name.trim().to_lowercase()) { Side::Neg } else { Side::Aff }
}

/// `r1..=r2` by `c1..=c2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub r1: usize,
    pub c1: usize,
    pub r2: usize,
    pub c2: usize,
}

impl Range {
    pub fn new(a: CellPos, b: CellPos) -> Self {
        Range { r1: a.row.min(b.row), c1: a.col.min(b.col), r2: a.row.max(b.row), c2: a.col.max(b.col) }
    }

    pub fn contains(&self, p: CellPos) -> bool {
        (self.r1..=self.r2).contains(&p.row) && (self.c1..=self.c2).contains(&p.col)
    }

    pub fn cells(self) -> impl Iterator<Item = (usize, usize)> {
        (self.r1..=self.r2).flat_map(move |r| (self.c1..=self.c2).map(move |c| (r, c)))
    }
}

impl Sheet {
    pub fn new(name: impl Into<String>, side: Option<Side>) -> Self {
        let name = name.into();
        let side = side.unwrap_or_else(|| guess_side(&name));
        Sheet { id: new_id(), name, side, rows: DEFAULT_ROWS, cells: Cells::new(), arrows: Vec::new() }
    }

    pub fn cell(&self, row: usize, col: usize) -> Option<&Cell> {
        self.cells.get(&(row, col))
    }

    pub fn set_cell(&mut self, row: usize, col: usize, cell: Option<Cell>) {
        match cell.filter(|c| !c.is_blank()) {
            None => {
                self.cells.remove(&(row, col));
            }
            Some(mut c) => {
                c.indent = c.indent.min(3);
                self.cells.insert((row, col), c);
                if row >= self.rows {
                    self.rows = (row + 1).min(MAX_ROWS);
                }
            }
        }
    }

    /// Text edited by hand keeps the cell's styles and its card link.
    pub fn set_text(&mut self, row: usize, col: usize, text: &str) {
        let prev = self.cell(row, col).cloned().unwrap_or_default();
        self.set_cell(row, col, Some(Cell { text: text.to_string(), ..prev }));
    }

    pub fn clear_range(&mut self, r: Range) {
        for (row, col) in r.cells() {
            self.cells.remove(&(row, col));
        }
    }

    /// Toggle a style on every written cell: on for all unless every one has
    /// it. A single empty cell takes it too.
    pub fn toggle_mark(&mut self, r: Range, mark: Mark) {
        let mut at: Vec<(usize, usize)> = r.cells().filter(|k| self.cells.contains_key(k)).collect();
        if at.is_empty() && r.r1 == r.r2 && r.c1 == r.c2 {
            at.push((r.r1, r.c1));
        }
        let all = !at.is_empty() && at.iter().all(|k| self.cells.get(k).is_some_and(|c| c.mark(mark)));
        for (row, col) in at {
            let mut c = self.cell(row, col).cloned().unwrap_or_default();
            c.set_mark(mark, !all);
            if !all && mark == Mark::Underline {
                c.dunder = false;
            }
            if !all && mark == Mark::Dunder {
                c.underline = false;
            }
            self.set_cell(row, col, Some(c));
        }
    }

    pub fn clear_marks(&mut self, r: Range) {
        for (row, col) in r.cells() {
            if let Some(mut c) = self.cell(row, col).cloned() {
                c.clear_marks();
                self.set_cell(row, col, Some(c));
            }
        }
    }

    /// Rebuild the cells, moving or dropping each.
    fn remap(&mut self, f: impl Fn(usize, usize) -> Option<(usize, usize)>) {
        self.cells = std::mem::take(&mut self.cells).into_iter().filter_map(|((r, c), v)| f(r, c).map(|k| (k, v))).collect();
    }

    /// One blank cell at `row` in columns `c1..=c2`, pushing those down.
    pub fn insert_cells(&mut self, row: usize, c1: usize, c2: usize) {
        self.remap(|r, c| Some(if (c1..=c2).contains(&c) && r >= row { (r + 1, c) } else { (r, c) }));
        self.rows = (self.rows + 1).min(MAX_ROWS);
    }

    /// Delete the range's cells, pulling only those columns up.
    pub fn delete_cells(&mut self, g: Range) {
        let n = g.r2 - g.r1 + 1;
        self.remap(|r, c| {
            let inside = (g.c1..=g.c2).contains(&c);
            match () {
                _ if inside && (g.r1..=g.r2).contains(&r) => None,
                _ if inside && r > g.r2 => Some((r - n, c)),
                _ => Some((r, c)),
            }
        });
    }

    /// Move the range one row up or down; what it moves onto slides to the
    /// other side. False when it can't move.
    pub fn move_cells(&mut self, g: Range, down: bool) -> bool {
        if (!down && g.r1 == 0) || (down && g.r2 + 1 >= MAX_ROWS) {
            return false;
        }
        for c in g.c1..=g.c2 {
            let run: Vec<Option<Cell>> = (g.r1..=g.r2).map(|r| self.cell(r, c).cloned()).collect();
            let other = self.cell(if down { g.r2 + 1 } else { g.r1 - 1 }, c).cloned();
            let start = if down { g.r1 + 1 } else { g.r1 - 1 };
            for (i, cell) in run.into_iter().enumerate() {
                self.set_cell(start + i, c, cell);
            }
            self.set_cell(if down { g.r1 } else { g.r2 }, c, other);
        }
        true
    }

    pub fn shift_indent(&mut self, g: Range, delta: i8) {
        for k in g.cells() {
            if let Some(c) = self.cells.get_mut(&k).filter(|c| !c.text.is_empty()) {
                c.indent = (c.indent as i8 + delta).clamp(0, 3) as u8;
            }
        }
    }

    pub fn insert_rows(&mut self, at: usize, count: usize) {
        self.remap(|r, c| Some((if r >= at { r + count } else { r }, c)));
        self.rows = (self.rows + count).min(MAX_ROWS);
    }

    pub fn delete_rows(&mut self, from: usize, to: usize) {
        let n = to - from + 1;
        self.remap(|r, c| match r {
            r if r < from => Some((r, c)),
            r if r <= to => None,
            r => Some((r - n, c)),
        });
        self.rows = self.rows.saturating_sub(n).max(DEFAULT_ROWS);
    }

    /// Last written row in a column.
    pub fn last_used_row(&self, col: usize) -> Option<usize> {
        self.cells.keys().filter(|(_, c)| *c == col).map(|(r, _)| *r).max()
    }

    /// First row ≥ `from` with `count` empty cells in a row in `col`.
    pub fn find_free_run(&self, col: usize, from: usize, count: usize) -> usize {
        let mut start = from;
        while let Some(clash) = (start..start + count).rev().find(|r| self.cells.contains_key(&(*r, col))) {
            start = clash + 1;
        }
        start
    }

    /// Plain text of a range as tab-separated rows.
    pub fn to_tsv(&self, g: Range) -> String {
        let flat = |t: &str| {
            let mut out = String::new();
            for ch in t.chars() {
                if matches!(ch, '\t' | '\n') {
                    if !out.ends_with('\u{1}') {
                        out.push('\u{1}');
                    }
                } else {
                    out.push(ch);
                }
            }
            out.replace('\u{1}', " ")
        };
        (g.r1..=g.r2)
            .map(|r| (g.c1..=g.c2).map(|c| self.cell(r, c).map_or(String::new(), |c| flat(&c.text))).collect::<Vec<_>>().join("\t"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Paste tab-separated text with its top-left at `at`.
    /// Columns past the last speech (`ncols`) are dropped.
    pub fn paste_tsv(&mut self, at: CellPos, tsv: &str, ncols: usize) -> Range {
        let t = tsv.replace("\r\n", "\n").replace('\r', "\n");
        let t = t.strip_suffix('\n').unwrap_or(&t);
        let mut max_col = at.col;
        let mut n = 0;
        for (i, line) in t.split('\n').enumerate() {
            n = i;
            if at.row + i >= MAX_ROWS {
                break;
            }
            for (j, text) in line.split('\t').enumerate() {
                let col = at.col + j;
                if col < ncols {
                    max_col = max_col.max(col);
                    self.set_text(at.row + i, col, text);
                }
            }
        }
        Range { r1: at.row, c1: at.col, r2: (at.row + n).min(MAX_ROWS - 1), c2: max_col }
    }

    // Hats: a double-underlined cell. What's written under it in its column
    // is indented one step, until the next hat.

    pub fn under_hat(&self, row: usize, col: usize) -> bool {
        (0..row).any(|r| self.cell(r, col).is_some_and(|c| c.dunder))
    }

    /// The cell became a hat, or stopped being one: move what's under it.
    pub fn reindent_under_hat(&mut self, row: usize, col: usize) {
        let is_hat = self.cell(row, col).is_some_and(|c| c.dunder);
        let still_under = self.under_hat(row, col);
        if let Some(h) = self.cells.get_mut(&(row, col)) {
            if is_hat {
                h.indent = 0;
            } else if still_under && !h.text.is_empty() {
                h.indent = 1;
            }
        }
        for r in row + 1..self.rows {
            let Some(c) = self.cells.get_mut(&(r, col)) else { continue };
            if c.dunder {
                break;
            }
            if is_hat {
                c.indent = c.indent.max(1);
            } else if !still_under {
                c.indent = c.indent.saturating_sub(1);
            }
        }
    }

    /// Run a style change, then move what's under any cell that became a hat
    /// or stopped being one (`withHats`).
    pub fn with_hats(&mut self, g: Range, f: impl FnOnce(&mut Sheet)) {
        let was: Vec<_> = g.cells().map(|k| (k, self.cells.get(&k).is_some_and(|c| c.dunder))).collect();
        f(self);
        for ((r, c), hat) in was {
            if self.cell(r, c).is_some_and(|c| c.dunder) != hat {
                self.reindent_under_hat(r, c);
            }
        }
    }

    /// A hat (bold, double underlined) or block (bold, underlined): on, or
    /// off when every written cell already is one (`runHeading`).
    pub fn toggle_heading(&mut self, g: Range, hat: bool) {
        let line = if hat { Mark::Dunder } else { Mark::Underline };
        let at: Vec<_> = g.cells().filter(|k| self.cells.get(k).is_some_and(|c| !c.text.is_empty())).collect();
        let on = !at.iter().all(|k| self.cells[k].bold && self.cells[k].mark(line));
        self.with_hats(g, |s| {
            for k in at {
                let c = s.cells.get_mut(&k).unwrap();
                (c.underline, c.dunder, c.bold) = (false, false, on);
                c.set_mark(line, on);
            }
        });
    }

    pub fn written(&self) -> bool {
        self.cells.values().any(|c| !c.text.is_empty())
    }
}

impl FlowDoc {
    /// `stock_issues`: Inherency / Harms / Solvency in place of Adv 1 to 3.
    pub fn new(stock_issues: bool) -> Self {
        let names = if stock_issues { SHEETS_STOCK_ISSUES } else { SHEETS_ADVANTAGE };
        let sheets: Vec<Sheet> = names.iter().map(|n| Sheet::new(*n, None)).collect();
        FlowDoc { v: 1, active_sheet: sheets[0].id.clone(), sheets, columns: None }
    }

    /// A new flow with another format's speeches. A Public Forum flow starts
    /// with Pro and Con tabs instead of the layout's.
    pub fn with_columns(stock_issues: bool, columns: Option<Vec<String>>) -> Self {
        let mut d = FlowDoc::new(stock_issues);
        if pf_first_side(columns.as_deref()).is_some() {
            d.sheets = vec![Sheet::new(SHEETS_PF[0], Some(Side::Aff)), Sheet::new(SHEETS_PF[1], Some(Side::Neg))];
            d.active_sheet = d.sheets[0].id.clone();
        }
        d.columns = own_columns(columns);
        d
    }

    /// How many speech columns this flow has.
    pub fn cols(&self) -> usize {
        self.columns.as_ref().map_or(COLUMNS.len(), Vec::len)
    }

    pub fn column_name(&self, col: usize) -> &str {
        match &self.columns {
            Some(c) => c.get(col).map_or("", String::as_str),
            None => COLUMNS.get(col).copied().unwrap_or(""),
        }
    }

    pub fn column_names(&self) -> Vec<String> {
        (0..self.cols()).map(|c| self.column_name(c).to_string()).collect()
    }

    pub fn pf_first(&self) -> Option<Side> {
        pf_first_side(self.columns.as_deref())
    }

    /// Aff speeches sit in the even columns; in a neg-first PF flow, the odd.
    pub fn is_aff(&self, col: usize) -> bool {
        (col % 2 == 0) != (self.pf_first() == Some(Side::Neg))
    }

    /// The column a tab starts in: its side's first speech.
    pub fn first_column(&self, side: Side) -> usize {
        (self.is_aff(0) != (side == Side::Aff)) as usize
    }

    /// Switch who speaks first in a Public Forum flow (`swapPfOrder`). What
    /// is written moves with its speech, and so do arrow ends. `gutter`: the
    /// share of the grid's width the row numbers take.
    pub fn swap_pf_order(&mut self, gutter: f64) {
        let Some(first) = self.pf_first() else { return };
        let to = if first == Side::Aff { PF_COLUMNS_NEG_FIRST } else { PF_COLUMNS };
        self.columns = Some(to.map(String::from).to_vec());
        let width = (1.0 - gutter) / to.len() as f64;
        let swap_x = |fx: f64| {
            let col = ((fx - gutter) / width).floor();
            if col < 0.0 || col >= to.len() as f64 {
                return fx;
            }
            (fx + (swap_pf_column(col as usize) as f64 - col) * width).clamp(0.0, 1.0)
        };
        for s in &mut self.sheets {
            s.cells = std::mem::take(&mut s.cells).into_iter().map(|((r, c), v)| ((r, swap_pf_column(c)), v)).collect();
            for a in &mut s.arrows {
                (a.fx1, a.fx2) = (swap_x(a.fx1), swap_x(a.fx2));
            }
        }
    }

    /// A doc with no tabs, the starting point for sending a whole flow.
    pub fn empty() -> Self {
        FlowDoc { v: 1, sheets: Vec::new(), active_sheet: String::new(), columns: None }
    }

    pub fn active_index(&self) -> usize {
        self.sheets.iter().position(|s| s.id == self.active_sheet).unwrap_or(0)
    }

    pub fn active(&self) -> &Sheet {
        &self.sheets[self.active_index()]
    }

    pub fn active_mut(&mut self) -> &mut Sheet {
        let i = self.active_index();
        &mut self.sheets[i]
    }

    pub fn sheet(&self, id: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.id == id)
    }

    /// A unique tab name: "Off 5" → "Off 5 (2)" when taken (`but`: a tab
    /// whose own name doesn't count, for a rename).
    pub fn unique_name(&self, base: &str, but: Option<&str>) -> String {
        let base = Some(base.trim()).filter(|s| !s.is_empty()).unwrap_or("Sheet");
        let taken = |n: &str| self.sheets.iter().any(|s| Some(s.id.as_str()) != but && s.name.to_lowercase() == n.to_lowercase());
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} ({i})")).find(|n| !taken(n)).unwrap()
    }

    /// The next free "Off N" / "Adv N".
    pub fn next_name(&self, side: Side) -> String {
        let prefix = if side == Side::Neg { "Off" } else { "Adv" };
        let max = self
            .sheets
            .iter()
            .filter_map(|s| {
                let n = s.name.trim();
                let (p, d) = n.split_once(' ')?;
                (p.eq_ignore_ascii_case(prefix) && !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())).then(|| d.parse::<u64>().ok()).flatten()
            })
            .max()
            .unwrap_or(0);
        self.unique_name(&format!("{prefix} {}", max + 1), None)
    }

    /// Add a tab and go to it: aff after the last aff tab, neg at the end.
    pub fn add_sheet(&mut self, side: Side) {
        let sheet = Sheet::new(self.next_name(side), Some(side));
        self.active_sheet = sheet.id.clone();
        let at = match side {
            Side::Aff => self.sheets.iter().rposition(|s| s.side == Side::Aff).map_or(0, |i| i + 1),
            Side::Neg => self.sheets.len(),
        };
        self.sheets.insert(at, sheet);
    }

    pub fn delete_sheet(&mut self, id: &str) {
        let Some(i) = self.sheets.iter().position(|s| s.id == id).filter(|_| self.sheets.len() > 1) else { return };
        self.sheets.remove(i);
        if self.active_sheet == id {
            self.active_sheet = self.sheets[i.saturating_sub(1)].id.clone();
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("a flow is plain data")
    }

    /// `coerceFlowDoc`: validate something from storage or a file.
    pub fn from_json(v: &Value) -> Option<FlowDoc> {
        let columns = v.get("columns").and_then(Value::as_array).and_then(|c| clean_columns(c.iter().filter_map(Value::as_str)));
        let ncols = columns.as_ref().map_or(COLUMNS.len(), Vec::len);
        let mut sheets = Vec::new();
        for o in v.get("sheets")?.as_array()? {
            if !o.is_object() {
                continue;
            }
            let name = o.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or("Sheet").to_string();
            let side = match o.get("side").and_then(Value::as_str) {
                Some("neg") => Side::Neg,
                Some("aff") => Side::Aff,
                _ => guess_side(&name),
            };
            let mut s = Sheet::new(name, Some(side));
            if let Some(id) = o.get("id").and_then(Value::as_str).filter(|i| !i.is_empty()) {
                s.id = id.to_string();
            }
            for (k, c) in o.get("cells").and_then(Value::as_object).into_iter().flatten() {
                let Some((r, col)) = parse_cell_key(k).filter(|(r, c)| *c < ncols && *r < MAX_ROWS) else { continue };
                s.set_cell(r, col, Cell::from_json(c));
            }
            if let Some(n) = o.get("rows").and_then(Value::as_f64).filter(|n| *n > s.rows as f64) {
                s.rows = (n as usize).min(MAX_ROWS);
            }
            s.arrows = o.get("arrows").and_then(Value::as_array).into_iter().flatten().filter_map(Arrow::from_json).collect();
            sheets.push(s);
        }
        let first = sheets.first()?.id.clone();
        let active = v.get("activeSheet").and_then(Value::as_str).filter(|a| sheets.iter().any(|s| s.id == *a)).map_or(first, str::to_string);
        Some(FlowDoc { v: 1, sheets, active_sheet: active, columns: own_columns(columns) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(s: &Sheet, c: usize, n: usize) -> Vec<String> {
        (0..n).map(|r| s.cell(r, c).map_or(String::new(), |x| x.text.clone())).collect()
    }

    fn sheet(rows: &[&str]) -> Sheet {
        let mut s = Sheet::new("Off 1", None);
        for (i, t) in rows.iter().enumerate() {
            s.set_text(i, 1, t);
        }
        s
    }

    fn at(r1: usize, r2: usize, c: usize) -> Range {
        Range { r1, c1: c, r2, c2: c }
    }

    #[test]
    fn sides_and_names() {
        for n in ["Off 1", "Stocks DA", "Pharma CP", "Cap K", "T - Subsets", "neg"] {
            assert_eq!(guess_side(n), Side::Neg, "{n}");
        }
        for n in ["Adv 1", "Harms", "Case", "Solvency", "Taxes"] {
            assert_eq!(guess_side(n), Side::Aff, "{n}");
        }
        let mut d = FlowDoc::new(false);
        assert_eq!((d.next_name(Side::Neg), d.next_name(Side::Aff)), ("Off 5".into(), "Adv 4".into()));
        d.add_sheet(Side::Aff);
        assert_eq!((d.sheets[3].name.as_str(), d.active().name.as_str()), ("Adv 4", "Adv 4"));
        assert_eq!(d.unique_name("off 1", None), "off 1 (2)");
        let id = d.active_sheet.clone();
        assert_eq!(d.unique_name("Adv 4", Some(&id)), "Adv 4");
        d.delete_sheet(&id);
        assert_eq!(d.active().name, "Adv 3");
        assert_eq!(FlowDoc::new(true).sheets[0].name, "Inherency");
    }

    #[test]
    fn cells_move_in_their_column_only() {
        let mut s = sheet(&["a", "b", "c"]);
        s.set_text(1, 2, "other");
        s.insert_cells(1, 1, 1);
        assert_eq!(col(&s, 1, 4), ["a", "", "b", "c"]);
        assert_eq!(s.cell(1, 2).unwrap().text, "other");
        assert_eq!(s.rows, DEFAULT_ROWS + 1);
        s.delete_cells(at(1, 1, 1));
        assert_eq!(col(&s, 1, 3), ["a", "b", "c"]);
        assert!(s.move_cells(at(0, 1, 1), true));
        assert_eq!(col(&s, 1, 3), ["c", "a", "b"]);
        assert!(s.move_cells(at(1, 2, 1), false));
        assert_eq!(col(&s, 1, 3), ["a", "b", "c"]);
        assert!(!s.move_cells(at(0, 0, 1), false));
        s.insert_rows(1, 2);
        assert_eq!(col(&s, 1, 5), ["a", "", "", "b", "c"]);
        s.delete_rows(0, 2);
        assert_eq!(col(&s, 1, 2), ["b", "c"]);
        assert_eq!(s.rows, DEFAULT_ROWS);
        assert_eq!(s.find_free_run(1, 0, 2), 2);
    }

    #[test]
    fn marks_and_hats() {
        let mut s = sheet(&["hat", "one", "two"]);
        s.toggle_heading(at(0, 0, 1), true);
        let h = s.cell(0, 1).unwrap();
        assert!(h.bold && h.dunder && h.indent == 0);
        assert_eq!(s.cell(1, 1).unwrap().indent, 1);
        s.toggle_heading(at(0, 0, 1), true);
        assert_eq!((s.cell(0, 1).unwrap().dunder, s.cell(2, 1).unwrap().indent), (false, 0));
        s.toggle_mark(at(0, 1, 1), Mark::Underline);
        s.toggle_mark(at(0, 0, 1), Mark::Dunder);
        assert!(!s.cell(0, 1).unwrap().underline && s.cell(1, 1).unwrap().underline);
        s.toggle_mark(at(9, 9, 1), Mark::Bold);
        assert!(s.cell(9, 1).unwrap().bold, "a style can be set before typing");
        s.clear_marks(at(9, 9, 1));
        assert!(s.cell(9, 1).is_none());
    }

    #[test]
    fn other_formats_have_their_own_columns() {
        assert_eq!(columns_for_format("policy", "a, b"), None);
        assert_eq!(columns_for_format("custom", " a ,, b ,"), Some(vec!["a".into(), "b".into()]));
        assert_eq!(columns_for_format("custom", "a"), None);
        let mut d = FlowDoc::with_columns(true, columns_for_format("pf", ""));
        assert_eq!((d.cols(), d.sheets.len(), d.sheets[1].name.as_str(), d.sheets[1].side), (8, 2, "Con", Side::Neg));
        assert_eq!((d.first_column(Side::Aff), d.first_column(Side::Neg), d.is_aff(2)), (0, 1, true));
        d.sheets[0].set_text(0, 2, "ar");
        d.sheets[0].arrows.push(Arrow { id: "x".into(), fx1: 0.1, fy1: 0.0, fx2: 0.05, fy2: 1.0 });
        let was = d.clone();
        d.swap_pf_order(0.1);
        assert_eq!((d.column_name(0), d.column_name(3), d.sheets[0].cell(0, 3).unwrap().text.as_str()), ("NC", "AR", "ar"));
        assert_eq!((d.first_column(Side::Aff), d.is_aff(0)), (1, false));
        assert!((d.sheets[0].arrows[0].fx1 - 0.2125).abs() < 1e-9 && d.sheets[0].arrows[0].fx2 == 0.05);
        assert_eq!(FlowDoc::from_json(&d.to_json()).unwrap(), d);
        d.swap_pf_order(0.1);
        assert_eq!(d.columns, was.columns);
        assert_eq!(d.sheets[0].cells, was.sheets[0].cells);
        // Policy's own names aren't stored.
        assert_eq!(FlowDoc::with_columns(false, Some(COLUMNS.map(String::from).to_vec())).columns, None);
    }

    #[test]
    fn tsv_and_json_round_trip() {
        let mut s = sheet(&["a\nb", "c"]);
        s.set_text(0, 2, "x");
        assert_eq!(s.to_tsv(Range { r1: 0, c1: 1, r2: 1, c2: 2 }), "a b\tx\nc\t");
        let r = s.paste_tsv(CellPos::new(3, 5), "1\t2\t3\r\n4\n", 7);
        assert_eq!(r, Range { r1: 3, c1: 5, r2: 4, c2: 6 });
        assert_eq!(s.cell(3, 6).unwrap().text, "2");
        let mut d = FlowDoc::new(false);
        d.sheets[0] = s;
        d.active_sheet = d.sheets[0].id.clone();
        d.sheets[0].arrows.push(Arrow { id: "x".into(), fx1: 0.1, fy1: 0.2, fx2: 0.3, fy2: 1.0 });
        assert_eq!(FlowDoc::from_json(&d.to_json()).unwrap(), d);
        // Old files: a Verbatim style field.
        let old = serde_json::json!({ "text": "t", "style": "pocket", "underline": true });
        let c = Cell::from_json(&old).unwrap();
        assert!(c.bold && c.dunder && !c.underline);
    }
}
