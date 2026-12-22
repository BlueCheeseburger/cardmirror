//! Tables in the page beyond typing in one cell (prosemirror-tables'
//! `CellSelection`, `handlePaste` and `columnResizing`): selecting across
//! cells, copying and pasting cells and formatted text, and dragging a column's
//! border.
//!
//! While cells are selected no cell is being typed in and the document's own
//! caret waits at the start of the table's paragraph. Anything that moves it
//! (a click, a command, Undo) ends the selection: see `cells_selected`.

use super::*;

/// The narrowest a drag makes a column (`cellMinWidth`), in CSS px.
const MIN_COL: f32 = 25.0;
/// How near a border counts as on it (`handleWidth`).
const NEAR: f32 = 5.0;

/// Cells selected from one corner to the other: `anchor` stays put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CellSel {
    pub para: usize,
    pub anchor: (usize, usize),
    pub head: (usize, usize),
}

/// A column border being dragged: the widths (CSS px) and the pointer's x it
/// started from.
pub(super) struct ColDrag {
    para: usize,
    col: usize,
    from_x: f32,
    widths: Vec<f32>,
    moved: bool,
}

/// `(top, left, bottom, right)`, the last two past the end.
pub type CellRect = (usize, usize, usize, usize);

/// The widths after dragging column `col`'s right border by `by`: the table
/// grows until it fills the page (`room`), then the columns to the right give
/// way. The last column's border has only the page's edge to stop it.
fn dragged_widths(widths: &[f32], col: usize, by: f32, room: f32) -> Vec<f32> {
    let mut w = widths.to_vec();
    let total: f32 = w.iter().sum();
    let spare = (room - total).max(0.0);
    let give: f32 = w[col + 1..].iter().map(|x| (x - MIN_COL).max(0.0)).sum();
    let by = by.clamp((MIN_COL - w[col]).min(0.0), spare + give);
    w[col] += by;
    let mut owed = (by - spare).max(0.0);
    for x in &mut w[col + 1..] {
        let take = owed.min((*x - MIN_COL).max(0.0));
        *x -= take;
        owed -= take;
    }
    w
}

/// Paragraphs to put inside a cell: tables among them become their cells'
/// paragraphs, since a cell holds only text.
fn for_cell(paras: Vec<Para>) -> Vec<Para> {
    let mut out = Vec::new();
    for mut p in paras {
        match p.grid.as_deref() {
            Some(g) => out.extend(g.each().flat_map(|(_, _, c)| c.paras.clone())),
            None if p.kind == Kind::Raw => {}
            None => {
                p.kind = Kind::Normal;
                p.id = None;
                p.zone = None;
                out.push(p);
            }
        }
    }
    out
}

impl Editor {
    /// The selected cells, while the selection still holds.
    pub fn cells_selected(&self) -> Option<(usize, CellRect)> {
        let s = self.cell_sel?;
        let g = self.doc.paras.get(s.para)?.grid.as_deref()?;
        let inside = |(r, c): (usize, usize)| r < g.rows() && c < g.cols();
        let ours = self.cell_edit.is_none() && self.sel == Selection::caret(Pos::new(s.para, 0));
        (ours && inside(s.anchor) && inside(s.head)).then(|| (s.para, g.rect(s.anchor, s.head)))
    }

    pub(super) fn select_cells(&mut self, para: usize, anchor: (usize, usize), head: (usize, usize)) {
        self.cell_edit = None;
        self.cell_sel = Some(CellSel { para, anchor, head });
        self.sel = Selection::caret(Pos::new(para, 0));
        self.typing_marks = None;
        self.last_edit = None;
        self.request_focus = true;
    }

    /// Change the table the selected cells are in, as one undo step.
    fn change_cells(&mut self, f: impl FnOnce(&mut Grid, CellRect) -> CellRect) {
        let Some((para, rect)) = self.cells_selected() else { return };
        let Some(mut g) = self.table_grid(para).filter(|_| !self.locked()) else { return };
        let to = f(&mut g, rect);
        self.set_table_grid(para, g, true);
        self.cell_sel = Some(CellSel { para, anchor: (to.0, to.1), head: (to.2 - 1, to.3 - 1) });
    }

    /// Run a formatting command on all of the selected cells at once, so a
    /// toggle turns them all on or all off. False when none are.
    pub(super) fn in_selected_cells(&mut self, f: &mut dyn FnMut(&mut Editor)) -> bool {
        let Some((para, (t, l, b, r))) = self.cells_selected() else { return false };
        let Some(mut g) = self.table_grid(para).filter(|_| !self.locked()) else { return true };
        let at: Vec<(usize, usize)> = (t..b).flat_map(|y| (l..r).map(move |x| (y, x))).filter(|&(y, x)| g.spans[y][x] != (0, 0)).collect();
        let cells: Vec<Arc<Cell>> = at.iter().map(|&(y, x)| g.cell(y, x)).collect();
        let sel = self.sel;
        let mut run = |e: &mut Editor, paras: Vec<Para>| {
            let doc = std::mem::replace(&mut e.doc.paras, paras);
            e.sel = Selection { anchor: e.doc.start(), head: e.doc.end() };
            e.quiet = true;
            f(e);
            e.quiet = false;
            e.typing_marks = None;
            e.sel = sel;
            std::mem::replace(&mut e.doc.paras, doc)
        };
        let all: Vec<Para> = cells.iter().flat_map(|c| c.paras.iter().cloned()).collect();
        let n = all.len();
        let mut done = run(self, all);
        let mut new: Vec<Vec<Para>> = Vec::new();
        if done.len() == n {
            for c in &cells {
                let rest = done.split_off(c.paras.len());
                new.push(std::mem::replace(&mut done, rest));
            }
        } else {
            // It joined or split paragraphs: each cell by itself.
            new.extend(cells.iter().map(|c| run(self, c.paras.clone())));
        }
        let mut any = false;
        for ((&(y, x), old), paras) in at.iter().zip(&cells).zip(new) {
            if paras != old.paras {
                g.set_cell(y, x, Cell { header: old.header, tc_pr: old.tc_pr.clone(), ..Cell::of(paras) });
                any = true;
            }
        }
        if any {
            self.set_table_grid(para, g, true);
        }
        true
    }

    /// The selected cells as a table for the clipboard; as plain text, tabs
    /// between cells and a line per row.
    fn copy_cells(&self, display: &Display) -> Option<RichClipboard> {
        let (para, rect) = self.cells_selected()?;
        let g = self.doc.paras[para].grid.as_deref()?.crop(rect);
        let text = g.words().iter().map(|r| r.iter().map(|t| t.replace(['\n', '\u{2028}', '\t'], " ")).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n");
        let paras = vec![Para::table(None, None, g)];
        let threads = self.threads_for(&paras);
        let html = cardmirror_core::clipboard_html::paras_html(&paras, &threads, &crate::clip::appearance(display));
        Some(RichClipboard { text, threads, paras, html: Some(html) })
    }

    /// Paste in a table: cells over cells, or formatted text into the cell
    /// being typed in (the first of several selected, once they are cleared).
    pub(super) fn paste_in_table(&mut self, text: &str, rich: Option<&RichClipboard>) {
        if self.locked() {
            return;
        }
        let got = self.clipboard_paras(text, rich);
        let cells = match got.as_ref().map(|(p, _)| &p[..]) {
            // Alone, or with the empty lines some apps put around it.
            Some(ps) if ps.iter().filter(|p| p.kind == Kind::Raw || !p.is_empty()).count() == 1 => ps.iter().find_map(|p| p.grid.clone()),
            _ => None,
        };
        let several = self.cells_selected();
        if let Some(src) = cells {
            if let Some((_, (t, l, b, r))) = several {
                self.change_cells(|g, rect| g.paste(&src, rect, (b - t, r - l) != (1, 1)));
            } else if let Some((para, r, c)) = self.cell_at_caret() {
                self.select_cells(para, (r, c), (r, c));
                self.change_cells(|g, _| g.paste(&src, (r, c, r + 1, c + 1), false));
            }
            return;
        }
        if several.is_some() {
            self.type_over_cells();
        }
        let text = text.to_string();
        self.in_cell(|e| match &got {
            Some((paras, threads)) => e.paste_paras_with(for_cell(paras.clone()), threads),
            None => e.paste_plain(&text),
        });
    }

    /// Empty the selected cells and put the caret in the first, to type there.
    fn type_over_cells(&mut self) {
        let Some((para, (t, l, ..))) = self.cells_selected() else { return };
        self.change_cells(|g, rect| {
            g.clear(rect);
            rect
        });
        self.cell_sel = None;
        self.enter_cell(para, t, l);
    }

    /// Delete with cells selected: what is in them, or the table when all of
    /// it is selected and empty already (`deleteEmptyTable`).
    fn delete_cells(&mut self) {
        let Some((para, (t, l, b, r))) = self.cells_selected() else { return };
        let Some(g) = self.table_grid(para) else { return };
        let whole = (t, l, b, r) == (0, 0, g.rows(), g.cols());
        if whole && g.text.iter().flatten().all(String::is_empty) {
            self.cell_sel = None;
            self.delete_table(para);
        } else if g.clone().clear((t, l, b, r)) {
            self.change_cells(|g, rect| {
                g.clear(rect);
                rect
            });
        }
    }

    /// The keyboard with cells selected. False: a key for the document (a
    /// shortcut), which goes on as usual.
    pub(super) fn cell_sel_event(&mut self, ev: &Event, ui: &Ui, display: &Display, clipboard: &mut RichClipboard) -> bool {
        let (Some((para, rect)), Some(s)) = (self.cells_selected(), self.cell_sel) else { return false };
        match ev {
            Event::Text(t) => {
                if !self.locked() && !t.chars().all(char::is_control) {
                    self.type_over_cells();
                    self.in_cell(|e| e.insert_text(t));
                }
            }
            Event::Copy | Event::Cut => {
                if let Some(c) = self.copy_cells(display) {
                    crate::clip::publish(ui.ctx(), &c, display);
                    *clipboard = c;
                    if matches!(ev, Event::Cut) {
                        self.change_cells(|g, rect| {
                            g.clear(rect);
                            rect
                        });
                    }
                }
            }
            Event::Paste(t) => {
                let rich = clipboard.clone();
                self.paste_in_table(t, Some(&rich));
            }
            Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt && !modifiers.ctrl => {
                let step = match key {
                    Key::ArrowUp => (-1, 0),
                    Key::ArrowDown => (1, 0),
                    Key::ArrowLeft => (0, -1),
                    Key::ArrowRight => (0, 1),
                    Key::Delete | Key::Backspace => {
                        self.delete_cells();
                        return true;
                    }
                    Key::Escape | Key::Enter | Key::Tab => {
                        self.cell_sel = None;
                        self.enter_cell(para, s.head.0, s.head.1);
                        return true;
                    }
                    _ => return false,
                };
                if modifiers.shift {
                    self.extend_cells(s, step);
                } else {
                    self.cell_sel = None;
                    let (r, c) = if step.0 + step.1 < 0 { (rect.0, rect.1) } else { s.head };
                    self.enter_cell(para, r, c);
                }
            }
            _ => return false,
        }
        true
    }

    /// Move the far corner a cell over, past the merged cell it is in.
    fn extend_cells(&mut self, s: CellSel, (dr, dc): (isize, isize)) {
        let Some(g) = self.doc.paras.get(s.para).and_then(|p| p.grid.as_deref()) else { return };
        let (r, c) = g.origin(s.head.0, s.head.1);
        let (cs, rs) = g.spans[r][c];
        let go = |at: usize, len: u16, d: isize| if d < 0 { at.checked_sub(1) } else { Some(at + if d > 0 { len.max(1) as usize } else { 0 }) };
        let (Some(r), Some(c)) = (go(r, rs, dr), go(c, cs, dc)) else { return };
        if r < g.rows() && c < g.cols() {
            let head = g.origin(r, c);
            self.select_cells(s.para, s.anchor, head);
        }
    }

    /// Shift and an arrow at the edge of the cell being typed in selects it
    /// and the next one (`shiftArrow`). True when it did.
    pub(super) fn shift_out_of_cell(&mut self, ce: &CellEdit, step: (isize, isize)) -> bool {
        let at = (ce.r, ce.c);
        self.select_cells(ce.para, at, at);
        let Some(s) = self.cell_sel else { return false };
        self.extend_cells(s, step);
        true
    }

    /// The mouse in a table: a press in a cell and a drag selects text in it,
    /// then whole cells once it reaches another; Shift+click reaches from the
    /// cell being typed in. True while the table has the mouse.
    pub(super) fn cell_mouse(&mut self, ui: &Ui, resp: &egui::Response, origin: Pos2, display: &Display) -> bool {
        let (down, pt, press, mods) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.pointer.press_origin(), i.modifiers));
        if self.locked() || self.col_drag.is_some() {
            self.cell_drag = None;
            return self.col_drag.is_some();
        }
        let cell = |e: &Editor, p: Option<Pos2>| p.and_then(|p| e.table_cell_at((p - origin).to_pos2(), display));
        if (resp.clicked() || resp.drag_started()) && mods.shift && !mods.command {
            let from = self.cell_sel.filter(|_| self.cells_selected().is_some()).map(|s| (s.para, s.anchor)).or(self.cell_edit.as_ref().map(|e| (e.para, (e.r, e.c))));
            if let (Some((para, a)), Some((i, r, c))) = (from, cell(self, press.or(pt))) {
                if para == i {
                    self.select_cells(i, a, (r, c));
                    self.cell_drag = resp.drag_started().then_some((i, a.0, a.1));
                    return true;
                }
            }
        }
        if resp.drag_started() && mods.is_none() && resp.dragged_by(egui::PointerButton::Primary) {
            if let Some((i, r, c)) = cell(self, press) {
                self.sel = Selection::caret(Pos::new(i, 0));
                self.shadow = Shadow::default();
                self.enter_cell(i, r, c);
                self.cell_drag = Some((i, r, c));
                self.cell_drag_from = press;
            }
        }
        let Some((para, r, c)) = self.cell_drag else { return false };
        if !down {
            self.cell_drag = None;
            return true;
        }
        match cell(self, pt).filter(|x| x.0 == para) {
            Some((_, y, x)) if (y, x) != (r, c) || self.cell_drag_from.is_none() => {
                if self.cell_sel.is_none_or(|s| s.head != (y, x)) || self.cell_edit.is_some() {
                    self.select_cells(para, (r, c), (y, x));
                }
            }
            // Off the table the cells stay as they were.
            None if self.cell_sel.is_some() => {}
            // In the cell it started in: the text between.
            _ => {
                if self.cell_at_caret() != Some((para, r, c)) || self.cell_edit.is_none() {
                    self.cell_sel = None;
                    self.enter_cell(para, r, c);
                }
                if let Some(ce) = &mut self.cell_edit {
                    ce.focus = true;
                    ce.drag = self.cell_drag_from.zip(pt);
                }
            }
        }
        true
    }

    /// A column border under the pointer can be dragged. Drawn last, so it is
    /// over the text box of the cell being typed in.
    pub(super) fn column_borders(&mut self, ui: &mut Ui, origin: Pos2, display: &Display) {
        if self.locked() || self.cell_drag.is_some() {
            self.col_drag = None;
            return;
        }
        let id = self.id.with("column-border");
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let near = match &self.col_drag {
            Some(d) => Some((d.para, d.col)),
            None => pointer.filter(|p| ui.clip_rect().contains(*p)).and_then(|p| self.border_at((p - origin).to_pos2(), display)),
        };
        let Some((para, col)) = near else { return };
        let Some(tl) = self.doc.paras.get(para).and_then(|p| self.tbl_layouts.get(&p.rev)).cloned() else {
            self.col_drag = None;
            return;
        };
        let at = origin + self.text_origin(para, display).to_vec2();
        let Some(&x) = tl.lefts.get(col + 1) else { return };
        let line = Rect::from_min_max(Pos2::new(at.x + x - 2.0, at.y), Pos2::new(at.x + x + 2.0, at.y + tl.height));
        let resp = ui.interact(line.expand2(Vec2::new(NEAR - 2.0, 0.0)), id, Sense::drag());
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
        let handle = crate::chrome::override_color("pmd-c-table-resize-handle").unwrap_or(if display.doc_dark() { egui::Color32::from_rgb(0x6b, 0x8f, 0xee) } else { egui::Color32::from_rgb(0xaa, 0xdd, 0xff) });
        ui.painter_at(ui.clip_rect()).rect_filled(line, 0.0, handle);
        let z = display.zoom.max(0.01);
        if resp.drag_started() {
            let from_x = ui.input(|i| i.pointer.press_origin()).or(pointer).map_or(line.center().x, |p| p.x);
            self.col_drag = Some(ColDrag { para, col, from_x, widths: tl.lefts.windows(2).map(|w| (w[1] - w[0]) / z).collect(), moved: false });
        }
        if let (Some(d), Some(p)) = (&mut self.col_drag, pointer.filter(|_| resp.dragged())) {
            let by = (p.x - d.from_x) / z;
            if by.abs() >= 1.0 || d.moved {
                let first = !std::mem::replace(&mut d.moved, true);
                let w: Vec<u32> = dragged_widths(&d.widths, d.col, by, tl.room / z).iter().map(|w| w.round() as u32).collect();
                if let Some(mut g) = self.table_grid(para).filter(|g| g.cols() == w.len() && g.widths != w) {
                    g.widths = w;
                    self.set_table_grid(para, g, first);
                }
            }
        }
        if !resp.dragged() {
            self.col_drag = None;
        }
    }

    /// The table and column whose right border is under a point in content
    /// coordinates: one with a cell ending there, not inside a merged one.
    fn border_at(&self, pt: Pos2, display: &Display) -> Option<(usize, usize)> {
        let i = self.para_at_y(pt.y);
        let p = &self.doc.paras[i];
        if p.kind != Kind::Raw || p.table.is_empty() || self.fused[i].is_some() {
            return None;
        }
        let tl = self.tbl_layouts.get(&p.rev)?;
        let rel = (pt - self.text_origin(i, display)).to_pos2();
        let on = tl.cells.iter().find(|c| rel.y >= c.rect.min.y && rel.y < c.rect.max.y && (rel.x - c.rect.max.x).abs() <= NEAR)?;
        tl.lefts.iter().position(|x| (x - on.rect.max.x).abs() < 0.5).and_then(|k| k.checked_sub(1)).map(|k| (i, k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: usize, cols: usize) -> Editor {
        let g = Grid::plain((0..rows).map(|r| (0..cols).map(|c| format!("{r}{c}")).collect()).collect());
        Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "before"), Para::table(None, None, g)]), egui::Id::new("cells"))
    }

    fn text(e: &Editor) -> Vec<Vec<String>> {
        e.table_grid(1).unwrap().text
    }

    #[test]
    fn a_format_goes_on_all_selected_cells_or_off_all() {
        let mut e = table(2, 3);
        let bold = |e: &mut Editor| assert!(e.run_on_shadow(|e| e.toggle_mark(|m| m.bold, |m, on| m.bold = on)));
        let is = |e: &Editor| {
            let g = e.table_grid(1).unwrap();
            (0..2).map(|r| (0..3).map(|c| g.cell(r, c).paras[0].runs[0].marks.bold).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        e.select_cells(1, (0, 0), (0, 0));
        bold(&mut e);
        // One of the four is bold already: all go bold, then all plain.
        e.select_cells(1, (1, 1), (0, 0));
        bold(&mut e);
        assert_eq!(is(&e), [[true, true, false], [true, true, false]]);
        bold(&mut e);
        assert_eq!(is(&e), [[false; 3], [false; 3]]);
        assert_eq!(e.undo.len(), 3, "one step each");
        assert_eq!(e.cells_selected(), Some((1, (0, 0, 2, 2))), "still selected");
        assert_eq!(e.doc.paras[0].text(), "before");
    }

    #[test]
    fn cells_copy_paste_clear_and_undo() {
        let mut e = table(2, 2);
        let d = Display::default();
        e.select_cells(1, (0, 0), (0, 1));
        let c = e.copy_cells(&d).unwrap();
        assert_eq!(c.text, "00\t01");
        assert!(c.html.as_deref().unwrap().contains("<td"));
        // Into the last cell, with the caret there: the table grows.
        e.enter_cell(1, 1, 1);
        e.paste_in_table(&c.text, Some(&c));
        assert_eq!(text(&e), [["00", "01", ""], ["10", "00", "01"]]);
        assert_eq!(e.cells_selected(), Some((1, (1, 1, 2, 3))));
        e.undo();
        assert_eq!(text(&e), [["00", "01"], ["10", "11"]]);
        e.select_cells(1, (0, 0), (1, 1));
        e.delete_cells();
        assert!(text(&e).iter().flatten().all(String::is_empty));
        e.delete_cells();
        assert_eq!(e.doc.paras.len(), 1, "an empty table goes whole");
        e.undo();
        e.undo();
        assert_eq!(text(&e)[1][1], "11");
    }

    #[test]
    fn formatted_text_pastes_into_a_cell_with_its_formatting() {
        let mut e = table(1, 2);
        let mut p = Para::text_para(Kind::Normal, "bold");
        p.runs[0].marks.bold = true;
        let clip = RichClipboard { text: "bold\ntag".into(), paras: vec![p, Para::text_para(Kind::Tag, "tag")], html: None, threads: Vec::new() };
        e.enter_cell(1, 0, 0);
        e.cell_edit.as_mut().unwrap().sel = (1, 1);
        e.paste_in_table(&clip.text, Some(&clip));
        assert_eq!(text(&e), [["0bold\ntag0", "01"]]);
        let c = e.table_grid(1).unwrap().cell(0, 0);
        assert_eq!(c.paras[0].runs.iter().map(|r| (r.text.as_str(), r.marks.bold)).collect::<Vec<_>>(), [("0", false), ("bold", true)]);
        assert!(c.paras.iter().all(|p| p.kind == Kind::Normal));
        assert_eq!(e.cell_edit.as_ref().unwrap().sel, (9, 9), "the caret is after what was pasted");
        e.undo();
        assert_eq!(text(&e), [["00", "01"]]);
    }

    #[test]
    fn moving_the_caret_ends_the_selection() {
        let mut e = table(2, 2);
        e.select_cells(1, (0, 0), (1, 1));
        assert_eq!(e.cell_at_caret(), Some((1, 1, 1)));
        e.sel = Selection::caret(Pos::new(0, 2));
        assert_eq!((e.cells_selected(), e.cell_at_caret()), (None, None));
    }

    #[test]
    fn a_dragged_border_grows_the_table_then_takes_from_the_right() {
        assert_eq!(dragged_widths(&[100.0, 100.0], 0, 40.0, 300.0), [140.0, 100.0]);
        assert_eq!(dragged_widths(&[100.0, 100.0], 0, 140.0, 300.0), [240.0, 60.0]);
        assert_eq!(dragged_widths(&[100.0, 100.0, 100.0], 0, 500.0, 300.0), [250.0, 25.0, 25.0]);
        assert_eq!(dragged_widths(&[100.0, 100.0], 0, -500.0, 300.0), [25.0, 100.0]);
        assert_eq!(dragged_widths(&[100.0, 100.0], 1, 500.0, 300.0), [100.0, 200.0]);
    }
}
