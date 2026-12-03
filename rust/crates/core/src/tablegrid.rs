//! A table as a grid of cells with merged ones (`colspan` / `rowspan`), for
//! the table editor's Merge and Split and for rebuilding a table on save.
//! Every row has one entry per grid column; a cell another one covers has
//! span `(0, 0)` and no text.

use roxmltree::Node;

/// `(colspan, rowspan)` of each cell; `(0, 0)` marks a covered cell.
pub type Spans = Vec<Vec<(u16, u16)>>;

/// A cell's original formatted content, kept so a save writes it back as it
/// was for as long as the cell's text hasn't changed. `xml` is the cell's
/// `<w:p>` elements (from a .docx), `json` its ProseMirror `content` array
/// (from a .cmir); only the form matching the output format is used.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Frag {
    pub text: String,
    pub xml: Option<String>,
    pub json: Option<String>,
}

pub type Frags = Vec<Vec<Option<Frag>>>;

#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub text: Vec<Vec<String>>,
    pub spans: Spans,
    /// Per-cell original formatting; empty when there is none.
    pub frag: Frags,
}

impl PartialEq for Grid {
    fn eq(&self, o: &Self) -> bool {
        self.text == o.text && self.spans == o.spans
    }
}
impl Eq for Grid {}

/// The fragment to write for a cell holding `text`, if its formatting is still valid.
pub fn frag_for<'a>(frag: &'a Frags, r: usize, c: usize, text: &str) -> Option<&'a Frag> {
    frag.get(r)?.get(c)?.as_ref().filter(|f| f.text == text)
}

fn is_w(n: &Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

fn wval<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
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
        Grid { text, spans, frag: Vec::new() }
    }

    pub fn rows(&self) -> usize {
        self.text.len()
    }

    pub fn cols(&self) -> usize {
        self.text.first().map_or(0, Vec::len)
    }

    pub fn has_spans(&self) -> bool {
        self.spans.iter().flatten().any(|&s| s != (1, 1))
    }

    /// The grid of a `<w:tbl>`, reading `gridSpan` and `vMerge`.
    pub fn from_xml(xml: &str) -> Option<Grid> {
        // The table's own XML has no namespace declarations: wrap it.
        let wrapped = format!("<root xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{xml}</root>");
        let doc = roxmltree::Document::parse(&wrapped).ok()?;
        let tbl = doc.root_element().children().find(|c| is_w(c, "tbl"))?;
        Grid::from_tbl(tbl, &wrapped)
    }

    fn from_tbl(tbl: Node, src: &str) -> Option<Grid> {
        if !is_w(&tbl, "tbl") {
            return None;
        }
        // (text, colspan, vmerge: None / Some(true) restart / Some(false) continue)
        let mut rows: Vec<Vec<(String, u16, Option<bool>, Option<String>)>> = Vec::new();
        for tr in tbl.children().filter(|c| is_w(c, "tr")) {
            let mut row = Vec::new();
            for tc in tr.children().filter(|c| is_w(c, "tc")) {
                let pr = tc.children().find(|c| is_w(c, "tcPr"));
                let span = pr.and_then(|p| p.children().find(|c| is_w(c, "gridSpan"))).and_then(|g| wval(&g, "val")).and_then(|v| v.parse::<u16>().ok()).unwrap_or(1).max(1);
                let vm = pr.and_then(|p| p.children().find(|c| is_w(c, "vMerge"))).map(|v| wval(&v, "val") == Some("restart"));
                let text = tc
                    .descendants()
                    .filter(|d| is_w(d, "p"))
                    .map(|p| p.descendants().filter(|d| is_w(d, "t")).filter_map(|t| t.text()).collect::<String>())
                    .collect::<Vec<_>>()
                    .join(" ");
                let paras: String = tc.children().filter(|c| is_w(c, "p")).map(|p| &src[p.range()]).collect();
                row.push((text, span, vm, if paras.is_empty() { None } else { Some(paras) }));
            }
            rows.push(row);
        }
        let cols = rows.iter().map(|r| r.iter().map(|c| c.1 as usize).sum::<usize>()).max().unwrap_or(0);
        if cols == 0 {
            return None;
        }
        let mut g = Grid { text: vec![vec![String::new(); cols]; rows.len()], spans: vec![vec![(0, 0); cols]; rows.len()], frag: vec![vec![None; cols]; rows.len()] };
        let mut starts: Vec<Vec<(usize, u16, Option<bool>)>> = Vec::new();
        for (ri, row) in rows.iter().enumerate() {
            let mut c = 0;
            let mut st = Vec::new();
            for (t, span, vm, xml) in row {
                if c >= cols {
                    break;
                }
                st.push((c, *span, *vm));
                if *vm != Some(false) {
                    g.text[ri][c] = t.clone();
                    g.spans[ri][c] = (*span, 1);
                    g.frag[ri][c] = xml.clone().map(|x| Frag { text: t.clone(), xml: Some(x), json: None });
                }
                c += *span as usize;
            }
            starts.push(st);
        }
        // A restart cell spans down over the continue cells below it.
        for ri in 0..rows.len() {
            for &(c, _, vm) in &starts[ri] {
                if vm != Some(true) {
                    continue;
                }
                let mut n = 1u16;
                while let Some(next) = starts.get(ri + n as usize) {
                    if next.iter().any(|&(nc, _, nvm)| nc == c && nvm == Some(false)) {
                        n += 1;
                    } else {
                        break;
                    }
                }
                g.spans[ri][c].1 = n;
            }
        }
        Some(g)
    }

    /// The grid of a ProseMirror `table` node's JSON, where covered cells are
    /// simply absent from their rows.
    pub fn from_json(json: &str) -> Option<Grid> {
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let rows = v.get("content")?.as_array()?;
        let cell_text = |cell: &serde_json::Value| -> String {
            cell.get("content")
                .and_then(|c| c.as_array())
                .map(|ps| {
                    ps.iter()
                        .map(|p| p.get("content").and_then(|c| c.as_array()).map(|ts| ts.iter().filter_map(|t| t.get("text").and_then(|x| x.as_str())).collect::<String>()).unwrap_or_default())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default()
        };
        let num = |cell: &serde_json::Value, k: &str| cell.get("attrs").and_then(|a| a.get(k)).and_then(|x| x.as_u64()).unwrap_or(1).clamp(1, 1000) as u16;
        let mut placed: Vec<Vec<Option<(String, u16, u16, Option<String>)>>> = vec![Vec::new(); rows.len()];
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); rows.len()];
        let mut cols = 0usize;
        for (ri, row) in rows.iter().enumerate() {
            let mut c = 0usize;
            for cell in row.get("content")?.as_array()? {
                while taken[ri].get(c).copied().unwrap_or(false) {
                    c += 1;
                }
                let (cs, rs) = (num(cell, "colspan"), num(cell, "rowspan"));
                for rr in ri..(ri + rs as usize).min(rows.len()) {
                    if taken[rr].len() < c + cs as usize {
                        taken[rr].resize(c + cs as usize, false);
                    }
                    for k in c..c + cs as usize {
                        taken[rr][k] = true;
                    }
                }
                if placed[ri].len() < c + 1 {
                    placed[ri].resize(c + 1, None);
                }
                placed[ri][c] = Some((cell_text(cell), cs, rs.min((rows.len() - ri) as u16), cell.get("content").map(|c| c.to_string())));
                c += cs as usize;
                cols = cols.max(c);
            }
        }
        if cols == 0 {
            return None;
        }
        let mut g = Grid { text: vec![vec![String::new(); cols]; rows.len()], spans: vec![vec![(0, 0); cols]; rows.len()], frag: vec![vec![None; cols]; rows.len()] };
        for (ri, row) in placed.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some((t, cs, rs, js)) = cell {
                    g.frag[ri][c] = js.clone().map(|j| Frag { text: t.clone(), xml: None, json: Some(j) });
                    g.text[ri][c] = t.clone();
                    g.spans[ri][c] = (*cs, *rs);
                }
            }
        }
        // Gaps (a row shorter than the grid) become single empty cells.
        for r in 0..g.rows() {
            for c in 0..cols {
                let covered = (0..=r).any(|r0| (0..=c).any(|c0| {
                    (r0, c0) != (r, c) && {
                        let (cs, rs) = g.spans[r0][c0];
                        cs > 0 && r < r0 + rs as usize && c < c0 + cs as usize
                    }
                }));
                if g.spans[r][c] == (0, 0) && !covered {
                    g.spans[r][c] = (1, 1);
                }
            }
        }
        Some(g)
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
    /// below it. They must line up exactly (same rows, or same columns).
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
        let add = std::mem::take(&mut self.text[nr][nc]);
        if !add.is_empty() {
            if !self.text[r][c].is_empty() {
                self.text[r][c].push(' ');
            }
            self.text[r][c].push_str(&add);
        }
        self.spans[nr][nc] = (0, 0);
        self.spans[r][c] = if down { (cs, rs + nrs) } else { (cs + ncs, rs) };
        Ok(())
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
        if !self.frag.is_empty() {
            self.frag.insert(at, vec![None; cols]);
        }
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
            if let Some(f) = self.frag.get_mut(r) {
                f.insert(at, None);
            }
        }
    }

    /// Delete row `r`; a merged cell starting in it moves down a row.
    pub fn delete_row(&mut self, r: usize) {
        for c in 0..self.cols() {
            let (cs, rs) = self.spans[r][c];
            if cs > 0 && rs > 1 {
                self.spans[r + 1][c] = (cs, rs - 1);
                self.text[r + 1][c] = std::mem::take(&mut self.text[r][c]);
                if !self.frag.is_empty() {
                    self.frag[r + 1][c] = self.frag[r][c].take();
                }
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
        if !self.frag.is_empty() {
            self.frag.remove(r);
        }
    }

    /// Delete column `c`; a merged cell starting in it moves right a column.
    pub fn delete_col(&mut self, c: usize) {
        for r in 0..self.rows() {
            let (cs, rs) = self.spans[r][c];
            if cs > 1 {
                self.spans[r][c + 1] = (cs - 1, rs);
                self.text[r][c + 1] = std::mem::take(&mut self.text[r][c]);
                if !self.frag.is_empty() {
                    self.frag[r][c + 1] = self.frag[r][c].take();
                }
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
            if let Some(f) = self.frag.get_mut(r) {
                f.remove(c);
            }
        }
    }
}


/// What read mode keeps of a table inside a card: each cell's highlighted
/// text, in cell order (a gap between kept stretches becomes one space, and
/// cells with nothing highlighted give nothing). The desktop flattens the table
/// so these flow inline with the card's text.
pub fn read_text(xml: Option<&str>, json: Option<&str>) -> Vec<String> {
    fn add(out: &mut String, gap: &mut bool, t: &str) {
        for c in t.chars() {
            if c.is_whitespace() {
                *gap = true;
                continue;
            }
            if *gap && !out.is_empty() {
                out.push(' ');
            }
            *gap = false;
            out.push(c);
        }
    }
    let mut cells: Vec<String> = Vec::new();
    if let Some(xml) = xml {
        let wrapped = format!("<root xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{xml}</root>");
        if let Ok(doc) = roxmltree::Document::parse(&wrapped) {
            for tc in doc.descendants().filter(|d| is_w(d, "tc")) {
                let mut out = String::new();
                let mut gap;
                for p in tc.children().filter(|c| is_w(c, "p")) {
                    gap = true;
                    for r in p.descendants().filter(|d| is_w(d, "r")) {
                        let pr = r.children().find(|c| is_w(c, "rPr"));
                        let hl = pr.is_some_and(|pr| {
                            pr.children().any(|c| is_w(&c, "highlight") && !matches!(wval(&c, "val"), Some("none") | Some("white")))
                                || pr.children().any(|c| is_w(&c, "rStyle") && wval(&c, "val").is_some_and(|v| v.to_ascii_lowercase().contains("highlight")))
                        });
                        let text: String = r.children().filter(|c| is_w(c, "t")).filter_map(|t| t.text()).collect();
                        if hl {
                            add(&mut out, &mut gap, &text);
                        } else if !text.is_empty() {
                            gap = true;
                        }
                    }
                }
                cells.push(out);
            }
        }
    } else if let Some(json) = json {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
            fn walk(v: &serde_json::Value, cells: &mut Vec<String>, cur: &mut Option<(String, bool)>) {
                let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if matches!(ty, "table_cell" | "table_header" | "tableCell" | "tableHeader") {
                    let mut c = Some((String::new(), false));
                    for k in v.get("content").and_then(|c| c.as_array()).into_iter().flatten() {
                        if let Some((_, g)) = c.as_mut() {
                            *g = true;
                        }
                        walk(k, cells, &mut c);
                    }
                    cells.push(c.map(|c| c.0).unwrap_or_default());
                    return;
                }
                if ty == "text" {
                    if let (Some((out, gap)), Some(t)) = (cur.as_mut(), v.get("text").and_then(|t| t.as_str())) {
                        let hl = v.get("marks").and_then(|m| m.as_array()).is_some_and(|m| m.iter().any(|k| k.get("type").and_then(|t| t.as_str()) == Some("highlight") && !matches!(k.get("attrs").and_then(|a| a.get("color")).and_then(|c| c.as_str()), Some("none") | Some("white"))));
                        if hl {
                            add(out, gap, t);
                        } else if !t.is_empty() {
                            *gap = true;
                        }
                    }
                    return;
                }
                for k in v.get("content").and_then(|c| c.as_array()).into_iter().flatten() {
                    walk(k, cells, cur);
                }
            }
            walk(&v, &mut cells, &mut None);
        }
    }
    cells.retain(|c| !c.is_empty());
    cells
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_text_keeps_only_highlighted() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>skip </w:t></w:r><w:r><w:rPr><w:highlight w:val="yellow"/></w:rPr><w:t>keep</w:t></w:r><w:r><w:t> no </w:t></w:r><w:r><w:rPr><w:highlight w:val="cyan"/></w:rPr><w:t>this</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>nothing</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        assert_eq!(read_text(Some(xml), None), vec!["keep this".to_string()]);
        let json = r#"{"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","content":[{"type":"paragraph","content":[{"type":"text","text":"a "},{"type":"text","text":"hi","marks":[{"type":"highlight","attrs":{"color":"yellow"}}]}]}]}]}]}"#;
        assert_eq!(read_text(None, Some(json)), vec!["hi".to_string()]);
    }

    use super::*;

    #[test]
    fn untouched_cells_keep_their_formatting_when_another_is_edited() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>plain</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let mut g = Grid::from_xml(xml).unwrap();
        assert_eq!(g.text[0], ["bold", "plain"]);
        g.text[0][1] = "changed".into();
        g.insert_row(1);
        g.insert_col(0);
        // The bold cell moved one column right and still carries its XML.
        let f = frag_for(&g.frag, 0, 1, "bold").unwrap();
        assert!(f.xml.as_deref().unwrap().contains("<w:b/>"));
        assert!(frag_for(&g.frag, 0, 2, "changed").is_none());
        let out = crate::docx_export::table_xml_for_test(&g);
        assert!(out.contains("<w:b/>") && out.contains("changed"));
    }

    fn g(rows: usize, cols: usize) -> Grid {
        Grid::plain((0..rows).map(|r| (0..cols).map(|c| format!("{r}{c}")).collect()).collect())
    }

    #[test]
    fn merge_right_and_down_then_split() {
        let mut t = g(3, 3);
        t.merge(0, 0, false).unwrap();
        assert_eq!(t.text[0][0], "00 01");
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
        assert_eq!(t.text[0][0], "00 10");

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

        let json = r#"{"type":"table","content":[{"type":"table_row","content":[{"type":"table_cell","attrs":{"colspan":1,"rowspan":2},"content":[{"type":"paragraph","content":[{"type":"text","text":"x"}]}]},{"type":"table_cell","content":[{"type":"paragraph"}]}]},{"type":"table_row","content":[{"type":"table_cell","content":[{"type":"paragraph"}]}]}]}"#;
        let j = Grid::from_json(json).unwrap();
        assert_eq!(j.spans, vec![vec![(1, 2), (1, 1)], vec![(0, 0), (1, 1)]]);
        assert_eq!(j.text[0][0], "x");
    }
}
