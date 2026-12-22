//! A table as a grid of cells with merged ones (`colspan` / `rowspan`). Every
//! row has one entry per grid column; a cell another one covers has span
//! `(0, 0)` and no text. A cell holds formatted paragraphs, as a ProseMirror
//! `table_cell` does; `Grid::text` is the same text plain, which is what the
//! editing code changes (`settle` then fits the paragraphs to it).

use std::sync::Arc;

use crate::edit::Pos;
use crate::model::{Doc, Kind, Marks, Para, IMAGE_CHAR};

/// `(colspan, rowspan)` of each cell; `(0, 0)` marks a covered cell.
pub type Spans = Vec<Vec<(u16, u16)>>;

/// One cell's content and the parts of its look that files carry.
#[derive(Clone, Debug, Default)]
pub struct Cell {
    /// Its paragraphs, all [`Kind::Normal`]. Never empty.
    pub paras: Vec<Para>,
    /// A ProseMirror `table_header`.
    pub header: bool,
    /// `rawTcPr`: the `<w:tcPr>` children besides the cell's size and spans.
    pub tc_pr: Option<String>,
    /// The cell's original content for as long as it hasn't changed, so a save
    /// writes it back as it was: OOXML (from a .docx) or a ProseMirror
    /// `content` array (from a .cmir).
    pub xml: Option<String>,
    pub json: Option<String>,
}

pub type Cells = Vec<Vec<Option<Arc<Cell>>>>;

#[derive(Clone, Debug, Default)]
pub struct Grid {
    /// Each cell's text, a line per paragraph.
    pub text: Vec<Vec<String>>,
    pub spans: Spans,
    /// Each cell's content; None is plain text only.
    pub cells: Cells,
    /// `rawTblPr`: what is inside the original `<w:tblPr>`.
    pub tbl_pr: Option<String>,
    /// Column widths in CSS px (`colwidth`), 0 when unknown.
    pub widths: Vec<u32>,
}

impl PartialEq for Grid {
    fn eq(&self, o: &Self) -> bool {
        self.text == o.text
            && self.spans == o.spans
            && self.tbl_pr == o.tbl_pr
            && self.widths.iter().chain(std::iter::repeat(&0)).zip(&o.widths).all(|(a, b)| a == b)
            && self.widths.len().max(o.widths.len()) <= self.cols().max(o.cols())
            && (0..self.rows()).all(|r| {
                (0..self.cols()).all(|c| {
                    let (a, b) = (self.cell(r, c), o.cell(r, c));
                    Arc::ptr_eq(&a, &b) || (a.paras == b.paras && a.header == b.header && a.tc_pr == b.tc_pr)
                })
            })
    }
}

fn is_ws(c: char) -> bool {
    c.is_whitespace()
}

impl Cell {
    /// The cell with no tie to the file it came from, to put somewhere else.
    pub fn loose(&self) -> Cell {
        Cell { xml: None, json: None, ..self.clone() }
    }

    pub fn plain(text: &str) -> Cell {
        Cell { paras: text.split('\n').map(|l| Para::text_para(Kind::Normal, l)).collect(), ..Default::default() }
    }

    /// A cell of paragraphs as read from a file: at least one, and a line
    /// break inside one is the editor's own break character.
    pub fn of(mut paras: Vec<Para>) -> Cell {
        for p in &mut paras {
            p.kind = Kind::Normal;
            p.id = None;
            for r in &mut p.runs {
                if r.text.contains('\n') {
                    r.text = r.text.replace('\n', "\u{2028}");
                }
            }
        }
        if paras.is_empty() {
            paras.push(Para::new(Kind::Normal, Vec::new()));
        }
        Cell { paras, ..Default::default() }
    }

    pub fn text(&self) -> String {
        self.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
    }

    /// The paragraph and offset of a char of [`Cell::text`].
    pub fn pos(&self, mut at: usize) -> Pos {
        for (i, p) in self.paras.iter().enumerate() {
            if at <= p.len() || i + 1 == self.paras.len() {
                return Pos::new(i, at.min(p.len()));
            }
            at -= p.len() + 1;
        }
        Pos::new(0, 0)
    }

    /// The char of [`Cell::text`] at a position.
    pub fn char_at(&self, p: Pos) -> usize {
        self.paras.iter().take(p.para).map(|x| x.len() + 1).sum::<usize>() + p.offset
    }

    /// The same cell with its text changed to `new`. What stays keeps its
    /// formatting; new text takes `marks`, or what is around it.
    pub fn retext(&self, new: &str, marks: Option<&Marks>) -> Cell {
        let old: Vec<char> = self.text().chars().collect();
        let new: Vec<char> = new.replace("\r\n", "\n").replace('\r', "\n").chars().collect();
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (from, to) = (self.pos(head), self.pos(old.len() - tail));
        let mut d = Doc::new(self.paras.clone());
        // Typing over a selection takes its first letter's look.
        let around = d.paras[from.para].marks_at(if to > from && from.offset < d.paras[from.para].len() { from.offset + 1 } else { from.offset }).for_typing();
        let at = d.delete(from, to);
        d.insert_text(at, &new[head..new.len() - tail].iter().collect::<String>(), marks.unwrap_or(&around));
        Cell { header: self.header, tc_pr: self.tc_pr.clone(), ..Cell::of(d.paras) }
    }
}

impl Grid {
    /// A grid of single cells.
    pub fn plain(text: Vec<Vec<String>>) -> Grid {
        let cols = text.iter().map(Vec::len).max().unwrap_or(0);
        let text: Vec<Vec<String>> = text
            .into_iter()
            .map(|mut r| {
                r.resize(cols, String::new());
                r
            })
            .collect();
        let spans = text.iter().map(|r| vec![(1, 1); r.len()]).collect();
        let cells = text.iter().map(|r| vec![None; r.len()]).collect();
        Grid { text, spans, cells, ..Default::default() }
    }

    /// A grid of a file's rows, each a list of cells with their
    /// `(colspan, rowspan)`; cells a taller one covers aren't listed. None
    /// when it has no cells at all.
    pub fn place(rows: Vec<Vec<(Cell, u16, u16)>>) -> Option<Grid> {
        let n = rows.len();
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); n];
        let mut at = Vec::new();
        let mut cols = 0usize;
        for (r, row) in rows.into_iter().enumerate() {
            let mut c = 0usize;
            for (cell, cs, rs) in row {
                while taken[r].get(c).copied().unwrap_or(false) {
                    c += 1;
                }
                let (cs, rs) = (cs.clamp(1, 1000), rs.clamp(1, 1000).min((n - r) as u16));
                for t in &mut taken[r..r + rs as usize] {
                    if t.len() < c + cs as usize {
                        t.resize(c + cs as usize, false);
                    }
                    t[c..c + cs as usize].fill(true);
                }
                at.push((r, c, cell, cs, rs));
                c += cs as usize;
                cols = cols.max(c);
            }
        }
        if cols == 0 {
            return None;
        }
        let mut g = Grid::plain(vec![vec![String::new(); cols]; n]);
        for (r, c, cell, cs, rs) in at {
            for s in &mut g.spans[r..r + rs as usize] {
                s[c..c + cs as usize].fill((0, 0));
            }
            g.spans[r][c] = (cs, rs);
            g.text[r][c] = cell.text();
            g.cells[r][c] = Some(Arc::new(cell));
        }
        Some(g)
    }

    pub fn rows(&self) -> usize {
        self.text.len()
    }

    pub fn cols(&self) -> usize {
        self.text.first().map_or(0, Vec::len)
    }

    /// The cell at `(r, c)` as formatted content.
    pub fn cell(&self, r: usize, c: usize) -> Arc<Cell> {
        self.cells.get(r).and_then(|x| x.get(c)).cloned().flatten().unwrap_or_else(|| Arc::new(Cell::plain(self.text.get(r).and_then(|x| x.get(c)).map_or("", String::as_str))))
    }

    pub fn set_cell(&mut self, r: usize, c: usize, cell: Cell) {
        self.text[r][c] = cell.text();
        self.cells[r][c] = Some(Arc::new(cell));
    }

    /// Fit each cell's paragraphs to its text, after `text` was edited.
    pub fn settle(&mut self) {
        for (row, cells) in self.text.iter().zip(&mut self.cells) {
            for (t, cell) in row.iter().zip(cells) {
                if let Some(k) = cell.as_ref().filter(|k| k.text() != *t) {
                    *cell = Some(Arc::new(k.retext(t, None)));
                }
            }
        }
    }

    /// Every cell that isn't covered: row, column and content.
    pub fn each(&self) -> impl Iterator<Item = (usize, usize, Arc<Cell>)> + '_ {
        (0..self.rows()).flat_map(move |r| (0..self.cols()).filter(move |&c| self.spans[r][c] != (0, 0)).map(move |c| (r, c, self.cell(r, c))))
    }

    /// The cells' text without the marks pictures and notes stand for.
    pub fn words(&self) -> Vec<Vec<String>> {
        self.text.iter().map(|r| r.iter().map(|t| t.replace(IMAGE_CHAR, "")).collect()).collect()
    }

    /// The table on one line per row.
    pub fn label(&self) -> String {
        let words = self.words();
        let row = |r: usize| (0..self.cols()).filter(|&c| self.spans[r][c] != (0, 0)).map(|c| words[r][c].replace(['\n', '\u{2028}'], " ")).collect::<Vec<_>>().join(" | ");
        (0..self.rows()).map(row).collect::<Vec<_>>().join("\n")
    }

    #[cfg(test)]
    pub fn from_xml(xml: &str) -> Option<Grid> {
        let doc = format!("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{xml}</w:body></w:document>");
        let d = crate::docx_import::import_xml(&doc, None, None, &mut Default::default()).ok()?;
        d.paras[0].table_grid()
    }

    /// The origin of the cell covering `(r, c)` (itself when it is one).
    pub fn origin(&self, r: usize, c: usize) -> (usize, usize) {
        if self.spans[r][c] != (0, 0) {
            return (r, c);
        }
        for r0 in (0..=r).rev() {
            for c0 in (0..=c).rev() {
                let (cs, rs) = self.spans[r0][c0];
                if cs > 0 && r < r0 + rs as usize && c < c0 + cs as usize {
                    return (r0, c0);
                }
            }
        }
        (r, c)
    }

    /// Merge the cell at `(r, c)` with the one to its right (`down` false) or
    /// below it, whose paragraphs go after its own. They must line up exactly (same rows, or same columns).
    pub fn merge(&mut self, r: usize, c: usize, down: bool) -> Result<(), &'static str> {
        let (r, c) = self.origin(r, c);
        let (cs, rs) = self.spans[r][c];
        let (nr, nc) = if down { (r + rs as usize, c) } else { (r, c + cs as usize) };
        if nr >= self.rows() || nc >= self.cols() {
            return Err("There is no cell there to merge with");
        }
        let (ncs, nrs) = self.spans[nr][nc];
        if ncs == 0 || self.origin(nr, nc) != (nr, nc) || (if down { ncs != cs } else { nrs != rs }) {
            return Err("Those cells don't line up to merge");
        }
        let (mut cell, add) = (Cell::clone(&self.cell(r, c)), self.cell(nr, nc));
        if !self.text[nr][nc].is_empty() {
            if self.text[r][c].is_empty() {
                cell.paras.clear();
            }
            cell.paras.extend(add.paras.iter().cloned());
            (cell.xml, cell.json) = (None, None);
            self.set_cell(r, c, cell);
        }
        self.text[nr][nc].clear();
        self.cells[nr][nc] = None;
        self.spans[nr][nc] = (0, 0);
        self.spans[r][c] = if down { (cs, rs + nrs) } else { (cs + ncs, rs) };
        Ok(())
    }

    /// The cells between two corners as `(top, left, bottom, right)`, the last
    /// two past the end, grown until no merged cell is cut in half.
    pub fn rect(&self, a: (usize, usize), b: (usize, usize)) -> (usize, usize, usize, usize) {
        let (mut t, mut l, mut u, mut w) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0) + 1, a.1.max(b.1) + 1);
        loop {
            let was = (t, l, u, w);
            for r in was.0..was.2 {
                for c in was.1..was.3 {
                    let (or, oc) = self.origin(r, c);
                    let (cs, rs) = self.spans[or][oc];
                    t = t.min(or);
                    l = l.min(oc);
                    u = u.max(or + rs as usize).min(self.rows());
                    w = w.max(oc + cs as usize).min(self.cols());
                }
            }
            if was == (t, l, u, w) {
                return was;
            }
        }
    }

    /// Merge every cell of a [`Grid::rect`] into its first, what is in them
    /// one after the other.
    pub fn merge_rect(&mut self, (t, l, b, r): (usize, usize, usize, usize)) {
        let mut first = Cell::clone(&self.cell(t, l));
        let mut paras: Vec<Para> = Vec::new();
        for (y, x) in (t..b).flat_map(|y| (l..r).map(move |x| (y, x))) {
            if self.spans[y][x] != (0, 0) && !self.text[y][x].is_empty() {
                paras.extend(self.cell(y, x).paras.iter().cloned());
            }
            self.text[y][x].clear();
            self.cells[y][x] = None;
            self.spans[y][x] = (0, 0);
        }
        if !paras.is_empty() {
            first.paras = paras;
        }
        (first.xml, first.json) = (None, None);
        self.set_cell(t, l, first);
        self.spans[t][l] = ((r - l) as u16, (b - t) as u16);
    }

    /// The cells of a [`Grid::rect`] as a table of their own.
    pub fn crop(&self, (t, l, b, r): (usize, usize, usize, usize)) -> Grid {
        let part = |x: usize| self.widths.get(x).copied().unwrap_or(0);
        let mut g = Grid {
            text: self.text[t..b].iter().map(|x| x[l..r].to_vec()).collect(),
            spans: self.spans[t..b].iter().map(|x| x[l..r].to_vec()).collect(),
            cells: Vec::new(),
            tbl_pr: self.tbl_pr.clone(),
            widths: if self.widths.is_empty() { Vec::new() } else { (l..r).map(part).collect() },
        };
        g.cells = (t..b).map(|y| (l..r).map(|x| (self.spans[y][x] != (0, 0)).then(|| Arc::new(self.cell(y, x).loose()))).collect()).collect();
        g
    }

    /// Empty the cells of a [`Grid::rect`]. True when there was anything.
    pub fn clear(&mut self, (t, l, b, r): (usize, usize, usize, usize)) -> bool {
        let mut any = false;
        for (y, x) in (t..b).flat_map(|y| (l..r).map(move |x| (y, x))) {
            if self.spans[y][x] != (0, 0) && !self.text[y][x].is_empty() {
                let old = self.cell(y, x);
                self.set_cell(y, x, Cell { header: old.header, tc_pr: old.tc_pr.clone(), ..Cell::plain("") });
                any = true;
            }
        }
        any
    }

    /// Paste `src`'s cells (`insertCells`): from the first cell of `at`,
    /// adding rows and columns as needed, or over all of it, repeated or cut to
    /// fit, when it is a selection of several. Returns what they cover.
    pub fn paste(&mut self, src: &Grid, at: (usize, usize, usize, usize), several: bool) -> (usize, usize, usize, usize) {
        let (t, l, mut b, mut r) = at;
        let (sr, sc) = (src.rows(), src.cols());
        if sr == 0 || sc == 0 {
            return at;
        }
        if !several {
            (b, r) = (t + sr, l + sc);
            while self.rows() < b {
                self.insert_row(self.rows());
            }
            while self.cols() < r {
                self.insert_col(self.cols());
            }
        }
        // Merged cells there, whole or in part, come apart first.
        for (y, x) in (t..b).flat_map(|y| (l..r).map(move |x| (y, x))) {
            let _ = self.split(y, x);
        }
        for (y, x) in (t..b).flat_map(|y| (l..r).map(move |x| (y, x))) {
            let (sy, sx) = ((y - t) % sr, (x - l) % sc);
            let (cs, rs) = src.spans[sy][sx];
            self.spans[y][x] = (cs.min((r - x) as u16), rs.min((b - y) as u16));
            if cs == 0 {
                self.text[y][x].clear();
                self.cells[y][x] = None;
            } else {
                self.set_cell(y, x, src.cell(sy, sx).loose());
            }
        }
        (t, l, b, r)
    }

    /// Split a merged cell back into single cells.
    pub fn split(&mut self, r: usize, c: usize) -> Result<(), &'static str> {
        let (r, c) = self.origin(r, c);
        let (cs, rs) = self.spans[r][c];
        if (cs, rs) == (1, 1) {
            return Err("That cell isn't merged");
        }
        for rr in r..r + rs as usize {
            for cc in c..c + cs as usize {
                self.spans[rr][cc] = (1, 1);
            }
        }
        Ok(())
    }

    /// Insert an empty row at `at`; a merged cell crossing the line grows.
    pub fn insert_row(&mut self, at: usize) {
        let cols = self.cols();
        let at = at.min(self.rows());
        let mut row = vec![(1, 1); cols];
        for c in 0..cols {
            if at > 0 && at < self.rows() {
                let (r0, c0) = self.origin(at, c);
                if r0 < at {
                    self.spans[r0][c0].1 += 1;
                    row[c] = (0, 0);
                }
            }
        }
        self.text.insert(at, vec![String::new(); cols]);
        self.spans.insert(at, row);
        self.cells.insert(at, vec![None; cols]);
    }

    /// Insert an empty column at `at`; a merged cell crossing the line grows.
    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.cols());
        let mut cover: Vec<bool> = vec![false; self.rows()];
        if at > 0 && at < self.cols() {
            for r in 0..self.rows() {
                let (r0, c0) = self.origin(r, at);
                if c0 < at {
                    if r == r0 {
                        self.spans[r0][c0].0 += 1;
                    }
                    cover[r] = true;
                }
            }
        }
        for r in 0..self.rows() {
            self.text[r].insert(at, String::new());
            self.spans[r].insert(at, if cover[r] { (0, 0) } else { (1, 1) });
            self.cells[r].insert(at, None);
        }
        if at < self.widths.len() {
            self.widths.insert(at, 0);
        }
    }

    /// Delete row `r`; a merged cell starting in it moves down a row.
    pub fn delete_row(&mut self, r: usize) {
        for c in 0..self.cols() {
            let (cs, rs) = self.spans[r][c];
            if cs > 0 && rs > 1 {
                self.spans[r + 1][c] = (cs, rs - 1);
                self.text[r + 1][c] = std::mem::take(&mut self.text[r][c]);
                self.cells[r + 1][c] = self.cells[r][c].take();
                // The cells beside it in the new first row.
                for k in 1..cs as usize {
                    self.spans[r + 1][c + k] = (0, 0);
                }
            } else if cs == 0 {
                let (r0, c0) = self.origin(r, c);
                if r0 < r && c == c0 {
                    self.spans[r0][c0].1 -= 1;
                }
            }
        }
        self.text.remove(r);
        self.spans.remove(r);
        self.cells.remove(r);
    }

    /// Delete column `c`; a merged cell starting in it moves right a column.
    pub fn delete_col(&mut self, c: usize) {
        for r in 0..self.rows() {
            let (cs, rs) = self.spans[r][c];
            if cs > 1 {
                self.spans[r][c + 1] = (cs - 1, rs);
                self.text[r][c + 1] = std::mem::take(&mut self.text[r][c]);
                self.cells[r][c + 1] = self.cells[r][c].take();
                for k in 1..rs as usize {
                    self.spans[r + k][c + 1] = (0, 0);
                }
            } else if cs == 0 {
                let (r0, c0) = self.origin(r, c);
                if c0 < c && r == r0 {
                    self.spans[r0][c0].0 -= 1;
                }
            }
        }
        for r in 0..self.rows() {
            self.text[r].remove(c);
            self.spans[r].remove(c);
            self.cells[r].remove(c);
        }
        if c < self.widths.len() {
            self.widths.remove(c);
        }
    }
}


/// What read mode keeps of a table inside a card: each cell's highlighted
/// text, in cell order (a gap between kept stretches becomes one space, and
/// cells with nothing highlighted give nothing). The desktop flattens the table
/// so these flow inline with the card's text.
pub fn read_text(g: &Grid) -> Vec<String> {
    let mut out = Vec::new();
    for (_, _, cell) in g.each() {
        let mut t = String::new();
        for p in &cell.paras {
            let mut gap = true;
            for r in &p.runs {
                let kept = r.image.is_none() && r.note.is_none() && !matches!(r.marks.highlight.as_deref(), None | Some("none") | Some("white"));
                for c in r.text.chars() {
                    if !kept || is_ws(c) {
                        gap = true;
                        continue;
                    }
                    if std::mem::take(&mut gap) && !t.is_empty() {
                        t.push(' ');
                    }
                    t.push(c);
                }
            }
        }
        if !t.is_empty() {
            out.push(t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(j: &str) -> Grid {
        crate::native::table_from_json(j).unwrap()
    }

    #[test]
    fn read_text_keeps_only_highlighted() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>skip </w:t></w:r><w:r><w:rPr><w:highlight w:val="yellow"/></w:rPr><w:t>keep</w:t></w:r><w:r><w:t> no </w:t></w:r><w:r><w:rPr><w:highlight w:val="cyan"/></w:rPr><w:t>this</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>nothing</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        assert_eq!(read_text(&Grid::from_xml(xml).unwrap()), ["keep this"]);
        let g = json(r#"{"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","content":[{"type":"paragraph","content":[{"type":"text","text":"a "},{"type":"text","text":"hi","marks":[{"type":"highlight","attrs":{"color":"yellow"}}]}]}]}]}]}"#);
        assert_eq!(read_text(&g), ["hi"]);
    }

    fn abc(rows: usize, cols: usize) -> Grid {
        Grid::plain((0..rows).map(|r| (0..cols).map(|c| format!("{r}{c}")).collect()).collect())
    }

    #[test]
    fn a_selection_takes_in_merged_cells_whole() {
        let mut g = abc(4, 4);
        g.merge(1, 1, false).unwrap(); // 1,1 and 1,2
        g.merge(2, 2, true).unwrap(); // 2,2 and 3,2
        assert_eq!(g.rect((0, 0), (0, 1)), (0, 0, 1, 2));
        // Reaching 1,1 takes in 1,2; nothing pulls in the one below.
        assert_eq!(g.rect((1, 1), (0, 0)), (0, 0, 2, 3));
        // Column 2 of rows 1 and 2: both merged cells, whole.
        assert_eq!(g.rect((2, 2), (1, 2)), (1, 1, 4, 3));
    }

    #[test]
    fn merging_a_selection_keeps_every_cells_text() {
        let mut g = abc(3, 3);
        g.text[0][1].clear();
        g.merge_rect((0, 0, 2, 2));
        assert_eq!(g.spans[0][0], (2, 2));
        assert_eq!(g.text[0][0], "00\n10\n11");
        assert_eq!((g.origin(1, 1), g.text[2][2].as_str()), ((0, 0), "22"));
        g.split(1, 1).unwrap();
        assert_eq!(g.each().count(), 9);
    }

    #[test]
    fn cells_paste_past_the_end_and_over_a_selection() {
        let mut g = abc(2, 2);
        g.widths = vec![50, 60];
        let mut src = abc(2, 2);
        src.text = vec![vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]];
        // From the last cell the table grows a row and a column.
        assert_eq!(g.paste(&src, (1, 1, 2, 2), false), (1, 1, 3, 3));
        assert_eq!(g.text, [["00", "01", ""], ["10", "a", "b"], ["", "c", "d"]]);
        assert!(g.spans.iter().all(|r| r.len() == 3) && g.cells.iter().all(|r| r.len() == 3));
        // Over a bigger selection it repeats; over a smaller one it is cut.
        let mut g = abc(3, 3);
        g.paste(&src, (0, 0, 3, 3), true);
        assert_eq!(g.text, [["a", "b", "a"], ["c", "d", "c"], ["a", "b", "a"]]);
        // A merged cell cut by the edge ends there, and one below it comes apart.
        let mut wide = abc(1, 2);
        wide.merge(0, 0, false).unwrap();
        let mut g = abc(2, 3);
        g.merge(0, 0, true).unwrap();
        g.paste(&wide, (0, 0, 1, 3), true);
        assert_eq!(g.spans, [[(2, 1), (0, 0), (1, 1)], [(1, 1); 3]]);
        assert_eq!(g.each().count(), 5);
    }

    #[test]
    fn copied_cells_are_a_table_of_their_own() {
        let mut g = abc(3, 3);
        g.widths = vec![10, 20, 30];
        g.merge(1, 1, false).unwrap();
        let c = g.crop((1, 1, 3, 3));
        assert_eq!((c.rows(), c.cols(), c.widths.clone()), (2, 2, vec![20, 30]));
        assert_eq!(c.spans, [[(2, 1), (0, 0)], [(1, 1), (1, 1)]]);
        assert!(g.clear((1, 1, 3, 3)) && !g.clear((1, 1, 3, 3)));
        assert_eq!((g.text[2][1].as_str(), g.text[2][0].as_str(), g.spans[1][1]), ("", "20", (2, 1)));
    }

    #[test]
    fn typing_in_a_cell_keeps_the_formatting_around_it() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>plain </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:p><w:p><w:r><w:rPr><w:i/></w:rPr><w:t>second</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let mut g = Grid::from_xml(xml).unwrap();
        assert_eq!(g.text[0][0], "plain bold\nsecond");
        // At the end of the bold word, and a paragraph split in two.
        g.text[0][0] = "plain bolder\nsecond".into();
        g.settle();
        g.text[0][0] = "plain bolder\nsec\nond".into();
        g.settle();
        let c = g.cell(0, 0);
        assert_eq!(c.text(), "plain bolder\nsec\nond");
        let runs = |p: usize| c.paras[p].runs.iter().map(|r| (r.text.as_str(), r.marks.bold, r.marks.italic)).collect::<Vec<_>>();
        assert_eq!(runs(0), [("plain ", false, false), ("bolder", true, false)]);
        assert_eq!((runs(1), runs(2)), (vec![("sec", false, true)], vec![("ond", false, true)]));
        // Given marks win.
        let c = c.retext("Xplain bolder\nsec\nond", Some(&Marks { strike: true, ..Default::default() }));
        assert!(c.paras[0].runs[0].text == "X" && c.paras[0].runs[0].marks.strike);
        assert_eq!((c.char_at(Pos::new(1, 2)), c.pos(16)), (16, Pos::new(1, 2)));
    }

    #[test]
    fn untouched_cells_keep_their_formatting_when_another_is_edited() {
        let xml = r#"<w:tbl><w:tblPr><w:tblStyle w:val="Fancy"/></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="1500"/><w:shd w:fill="FF0000"/></w:tcPr><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>plain</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let mut g = Grid::from_xml(xml).unwrap();
        assert_eq!((&g.text[0][..], &g.widths[..]), (&["bold".to_string(), "plain".into()][..], &[100, 200][..]));
        g.text[0][1] = "changed".into();
        g.insert_row(1);
        g.insert_col(0);
        g.settle();
        // The bold cell moved one column right and still carries its XML.
        assert!(g.cell(0, 1).xml.as_deref().unwrap().contains("<w:b/>"));
        assert!(g.cell(0, 2).xml.is_none());
        let out = crate::docx_export::table_xml_for_test(&g);
        for want in ["<w:b/>", "changed", "Fancy", "FF0000", "<w:gridCol w:w=\"1500\"/>"] {
            assert!(out.contains(want), "{want}: {out}");
        }
        assert_eq!(out.matches("<w:tcW").count(), 6);
    }

    fn g(rows: usize, cols: usize) -> Grid {
        Grid::plain((0..rows).map(|r| (0..cols).map(|c| format!("{r}{c}")).collect()).collect())
    }

    #[test]
    fn merge_right_and_down_then_split() {
        let mut t = g(3, 3);
        t.merge(0, 0, false).unwrap();
        assert_eq!(t.text[0][0], "00\n01");
        assert_eq!(t.spans[0][..2], [(2, 1), (0, 0)]);
        // Merging down needs the same width.
        assert!(t.merge(0, 0, true).is_err());
        t.merge(0, 2, true).unwrap();
        assert_eq!(t.spans[0][2], (1, 2));
        t.split(0, 1).unwrap();
        assert_eq!(t.spans[0][..2], [(1, 1), (1, 1)]);
        assert!(t.split(0, 0).is_err());
    }

    #[test]
    fn rows_and_columns_keep_merges_whole() {
        let mut t = g(3, 3);
        t.merge(0, 0, true).unwrap(); // (0,0) spans rows 0-1
        t.insert_row(1); // inside the merge: it grows
        assert_eq!(t.spans[0][0], (1, 3));
        assert_eq!(t.spans[1][0], (0, 0));
        t.delete_row(1);
        assert_eq!(t.spans[0][0], (1, 2));
        t.delete_row(0); // its first row goes: the cell moves down
        assert_eq!(t.spans[0][0], (1, 1));
        assert_eq!(t.text[0][0], "00\n10");

        let mut u = g(2, 3);
        u.merge(0, 0, false).unwrap();
        u.insert_col(1);
        assert_eq!(u.spans[0][..3], [(3, 1), (0, 0), (0, 0)]);
        u.delete_col(1);
        assert_eq!(u.spans[0][0], (2, 1));
        u.delete_col(0);
        assert_eq!(u.spans[0][0], (1, 1));
    }

    #[test]
    fn reads_spans_from_word_xml_and_json() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>tall</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#;
        let t = Grid::from_xml(xml).unwrap();
        assert_eq!((t.rows(), t.cols()), (2, 3));
        assert_eq!(t.spans[0], [(2, 1), (0, 0), (1, 2)]);
        assert_eq!(t.spans[1], [(1, 1), (1, 1), (0, 0)]);
        assert_eq!(t.text[0][2], "tall");

        let j = json(r#"{"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","attrs":{"colspan":1,"rowspan":2},"content":[{"type":"paragraph","content":[{"type":"text","text":"x"}]}]},{"type":"table_cell","content":[{"type":"paragraph"}]}]},{"type":"table_row","content":[{"type":"table_cell","content":[{"type":"paragraph"}]}]}]}"#);
        assert_eq!(j.spans, vec![vec![(1, 2), (1, 1)], vec![(0, 0), (1, 1)]]);
        assert_eq!(j.text[0][0], "x");
    }
}
