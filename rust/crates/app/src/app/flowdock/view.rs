//! Drawing the flow dock, to `flow.css`' measurements.

use egui::emath::GuiRounding as _;

use super::*;

const TEAL: Color32 = Color32::from_rgb(0x14, 0xb8, 0xa6);
const MATCH: Color32 = Color32::from_rgba_premultiplied(115, 106, 27, 115);
const MATCH_CURRENT: Color32 = Color32::from_rgba_premultiplied(140, 91, 0, 140);

/// What a bar button looks like at rest.
struct Chip {
    icon: &'static str,
    size: f32,
    color: Color32,
    hover: Color32,
    fill: Option<Color32>,
}

fn chip(ui: &egui::Ui, id: egui::Id, at: Rect, c: Chip, tip: &str) -> egui::Response {
    let r = ui.interact(at, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(f) = c.fill {
        ui.painter().rect_filled(at, 3.0, f);
    }
    chrome::paint_icon(ui, at.center(), c.size, c.icon, if r.hovered() { c.hover } else { c.color });
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

/// A cell's text, laid out as the browser does: 1.3 line height, centered
/// in its line.
fn cell_job(text: &str, cell: &Cell, size: f32, family: FontFamily, width: f32, color: Color32) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    let ui = family == FontFamily::Proportional;
    let family = if ui { chrome::ui_face(cell.bold, cell.italic) } else { family };
    j.append(text, 0.0, egui::TextFormat { font_id: FontId::new(size, family), color, italics: cell.italic && !ui, line_height: Some(size * 1.3), valign: egui::Align::Center, ..Default::default() });
    j.wrap.max_width = width.max(1.0);
    j
}

/// A cell's underline, double underline and strikethrough.
fn decorate(p: &egui::Painter, at: Pos2, g: &egui::Galley, cell: &Cell, size: f32, color: Color32) {
    let under = if cell.dunder { 2 } else { cell.underline as u8 };
    if under > 0 || cell.strike {
        chrome::text_lines(p, at, g, size, color, chrome::TextLines { under, strike: cell.strike, offset: Some(2.0) });
    }
}

fn arrow(p: &egui::Painter, a: Pos2, b: Pos2, color: Color32, dashed: bool) {
    let s = Stroke::new(2.0_f32, color);
    if dashed {
        p.extend(egui::Shape::dashed_line(&[a, b], s, 5.0, 4.0));
    } else {
        p.line_segment([a, b], s);
    }
    let d = (b - a).normalized();
    let n = vec2(-d.y, d.x);
    let back = b - d * 14.0;
    p.add(egui::Shape::convex_polygon(vec![b, back + n * 6.0, back - n * 6.0], color, Stroke::NONE));
}

/// How far `p` is from the line `a`–`b`.
fn line_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// Where the flow's rows and columns are, from the content's top-left.
struct Geometry {
    numbers: f32,
    col: f32,
    header: f32,
    /// Top of each row, and the bottom of the last.
    tops: Vec<f32>,
    width: f32,
}

impl Geometry {
    fn cell(&self, row: usize, col: usize) -> Rect {
        Rect::from_min_max(pos2(self.numbers + col as f32 * self.col, self.tops[row]), pos2(self.numbers + (col + 1) as f32 * self.col, self.tops[row + 1]))
    }

    fn rows(&self) -> usize {
        self.tops.len() - 1
    }

    fn height(&self) -> f32 {
        *self.tops.last().expect("a tab has rows")
    }

    /// The nearest cell to a point.
    fn at(&self, p: Pos2) -> CellPos {
        let row = self.tops.partition_point(|t| *t <= p.y).saturating_sub(1).min(self.rows() - 1);
        CellPos::new(row, (((p.x - self.numbers) / self.col).max(0.0) as usize).min(COLS - 1))
    }
}

impl FlowDock {
    /// The bar across the top, as a document pane's.
    fn bar(&mut self, ui: &mut egui::Ui, rect: Rect, win: u64, avail: f32, st: &FlowSettings, tk: &Tokens) {
        let making = self.editing_preset(win);
        let speech = self.speech && !making;
        let Some(o) = self.open(win) else { return };
        let title = if making && o.name.is_none() { "New preset".to_string() } else { o.title() };
        let (dirty, autosave, has_file, name) = (o.dirty, o.autosave, o.path.is_some(), o.name.clone());
        let tab = self.views.get(&win).and_then(|v| o.doc.sheet(&v.sheet)).map_or(String::new(), |s| s.name.clone());
        let shared = self.coflow.is_some() || self.session.as_ref().is_some_and(|s| s.host);
        let online = self.session.as_ref().is_some_and(|s| s.status == Status::Live || (s.status == Status::Connecting && self.coflow.is_none()));
        let others = self.session.as_ref().map_or(0, |s| s.peers().count());
        let (focused, mode, show_tabs) = {
            let v = self.view(win);
            (v.focused, v.mode, v.show_tabs)
        };
        let blue = focused && !speech;
        let (fill, text, muted) = if speech {
            (tk.speech_bg, tk.speech_text, tk.text_muted)
        } else if blue {
            (tk.accent, Color32::WHITE, Color32::WHITE)
        } else {
            (tk.surface, tk.text, tk.text_muted)
        };
        let strong = if ui.visuals().dark_mode && !blue { Color32::WHITE } else { Color32::BLACK };
        let on_fill = if blue { Color32::from_white_alpha(46) } else { tk.hover_strong };

        // The whole bar resizes the dock; its buttons sit on top.
        let drag = ui.interact(rect, egui::Id::new(("flow-bar", win)), Sense::click_and_drag());
        let hot = ui.rect_contains_pointer(rect);
        ui.painter().rect_filled(rect, 0.0, fill);
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.min.x, rect.max.y - 1.0), rect.max), 0.0, if speech { tk.speech_border } else { tk.border_soft });
        let grip = Rect::from_min_size(pos2(rect.center().x - 22.0, rect.min.y + 2.0), vec2(44.0, 3.0));
        ui.painter().rect_filled(grip, 2.0, tk.text.gamma_multiply(0.45));
        ui.interact(grip.expand2(vec2(8.0, 4.0)), egui::Id::new(("flow-grip", win)), Sense::hover()).on_hover_cursor(egui::CursorIcon::ResizeVertical);

        let y = rect.min.y + 12.5;
        let slot = |x: f32| Rect::from_min_size(pos2(x, y - 9.0), vec2(18.0, 18.0));
        let id = |k: &str| egui::Id::new(("flow-chip", win, egui::Id::new(k)));
        let plain = |icon: &'static str| Chip { icon, size: 14.4, color: muted, hover: strong, fill: None };
        // Lit buttons (autosave, share): blue when working, amber when not.
        let lit = |icon: &'static str, on: bool, works: bool| match (on, blue) {
            (false, _) => plain(icon),
            (true, true) => Chip { fill: Some(on_fill), ..plain(icon) },
            (true, false) if works => Chip { color: tk.accent, fill: Some(if speech { tk.speech_border } else { tk.accent_soft }), ..plain(icon) },
            (true, false) => Chip { color: tk.warning, ..plain(icon) },
        };

        let mut x = rect.max.x - 6.4 - 18.0;
        let mut next = || {
            let r = slot(x);
            x -= 22.0;
            r
        };
        if !making && chip(ui, id("close"), next(), Chip { size: 15.2, ..plain("close") }, "Close").clicked() {
            if !self.preset_busy() {
                self.settle(win, Then::Close, st);
            }
            return;
        }
        let tip = if show_tabs { "Stop showing the flow’s tabs in the outline" } else { "Show the flow’s tabs in the outline" };
        if chip(ui, id("nav"), next(), Chip { fill: show_tabs.then_some(on_fill), ..plain("nav-toggle") }, tip).clicked() {
            self.view(win).show_tabs = !show_tabs;
        }
        let max = mode == Mode::Max;
        let tip = if max { "Restore the flow to its size. Hold Alt to minimize it to its handle instead." } else { "Expand the flow to the top. Hold Alt to minimize it to its handle instead." };
        if chip(ui, id("expand"), next(), Chip { fill: max.then_some(on_fill), ..plain("expand") }, tip).clicked() {
            if ui.input(|i| i.modifiers.alt) {
                self.unfocus(win);
                self.view(win).mode = Mode::Min;
            } else {
                self.show(win);
                self.view(win).mode = if max { Mode::Open } else { Mode::Max };
            }
        }
        let tip = match (shared, online) {
            (false, _) => "Share this flow".to_string(),
            (true, true) if others > 0 => format!("Shared: {} here", others + 1),
            (true, true) => "Shared".into(),
            (true, false) => "Shared: offline, changes will go when it is back".into(),
        };
        let r = chip(ui, id("share"), next(), lit("link", shared, online), &tip);
        if !shared && r.clicked() && !making {
            self.ask = Some((win, Ask::Share));
        }
        if shared {
            let host = self.coflow.as_ref().is_some_and(|c| c.1);
            let code = self.coflow.as_ref().map(|c| c.0.clone());
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(180.0);
                let status = if !online {
                    "Offline: changes will go when it is back".to_string()
                } else if others > 0 {
                    format!("Shared with {others} other{}", if others == 1 { "" } else { "s" })
                } else {
                    "Shared".into()
                };
                ui.add_enabled(false, egui::Button::new(status));
                if ui.button("Copy the share code").clicked() {
                    if let Some(c) = code {
                        self.acts.push(Act::Copy(c));
                        self.say("The share code is copied.");
                    }
                    ui.close();
                }
                let label = if host { "Stop sharing for everyone" } else { "Leave the shared flow" };
                if ui.button(RichText::new(label).color(tk.danger)).clicked() {
                    if host {
                        self.ask = Some((win, Ask::StopSharing));
                    } else {
                        self.leave_sharing();
                    }
                    ui.close();
                }
            });
        }
        if !making {
            let tip = match (autosave, has_file) {
                (false, _) => "Autosave is off: click to turn it on",
                (true, true) => "Autosave is on: the flow saves itself after each change",
                (true, false) => "Autosave is on, once the flow has been saved to a file",
            };
            if chip(ui, id("autosave"), next(), lit("autosave", autosave, has_file), tip).clicked() && (autosave || has_file || self.save(win, true, false, st)) {
                if let Some(f) = &mut self.flow {
                    f.autosave = !autosave;
                }
                self.autosave_at = Some(0.0);
                self.store_at = Some(0.0);
            }
        }
        let tip = match (making, dirty, &name) {
            (true, _, _) => "Save preset (⌘S)".to_string(),
            (_, true, _) => "Save the flow (⌘S): it has unsaved changes".into(),
            (_, _, Some(n)) if has_file => format!("Saved: {n}"),
            _ => "Save the flow (⌘S)".into(),
        };
        let at = next();
        if chip(ui, id("save"), at, plain("save"), &tip).clicked() {
            self.save(win, false, false, st);
        }
        if dirty {
            ui.painter().circle_filled(pos2(at.max.x - 4.5, at.min.y + 4.5), 2.5, muted);
        }
        let right = x + 18.0;

        // Left: the speech mark (a faint ghost until the pointer is here).
        let mut left = rect.min.x + 6.4;
        if !making {
            let at = slot(left);
            let over = ui.rect_contains_pointer(at);
            let see = if speech { 1.0 } else if over { 0.85 } else if hot { 0.4 } else { 0.0 };
            let c = if speech { tk.speech_text } else if over { strong } else { muted };
            let r = ui.interact(at, id("mic"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            chrome::paint_icon(ui, at.center(), 14.4, "mic", c.gamma_multiply(see));
            if r.clicked() {
                self.set_speech(win, !speech);
            }
            left += 22.0;
        }

        // The name: double-click renames.
        let font = FontId::proportional(12.48);
        if let Some((mut s, fresh)) = self.view(win).rename.take() {
            let box_ = Rect::from_min_size(pos2(left, y - 9.5), vec2(200.0, 19.0));
            let r = ui.put(box_, egui::TextEdit::singleline(&mut s).id(id("rename")).font(font.clone()).margin(egui::Margin::symmetric(4, 2)));
            if fresh {
                r.request_focus();
                select_all(ui.ctx(), r.id, &s);
            }
            let esc = ui.input(|i| i.key_pressed(Key::Escape));
            if fresh || !r.lost_focus() {
                self.view(win).rename = Some((s, false));
            } else {
                if !esc {
                    self.rename(win, &s);
                }
                self.view(win).take_focus = focused;
            }
            left += 206.0;
        } else {
            let w = (right - left - 90.0).max(20.0);
            let mut j = egui::text::LayoutJob::simple(title.clone(), font.clone(), text, w);
            j.wrap = egui::text::TextWrapping::truncate_at_width(w);
            let g = ui.painter().layout_job(j);
            let at = Rect::from_center_size(pos2(left + g.size().x / 2.0, y), vec2(g.size().x, 18.7));
            let r = ui.interact(at, id("name"), Sense::click());
            left += g.size().x;
            ui.painter().galley(at.center() - g.size() / 2.0, g, text);
            if r.double_clicked() || drag.double_clicked() {
                self.view(win).rename = Some((title, true));
            }
        }
        // The tab picker, right after it.
        left += 10.0;
        let soft = text.gamma_multiply(0.85);
        let step = |ui: &egui::Ui, x: f32, icon: &'static str, tip: &str| {
            let at = slot(x);
            let r = ui.interact(at, id(icon), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.hovered() {
                ui.painter().rect_filled(at, 3.0, Color32::from_rgba_unmultiplied(127, 127, 127, 54));
            }
            chrome::paint_icon(ui, at.center(), 13.33, icon, soft);
            r.on_hover_text(tip).clicked()
        };
        if step(ui, left, "chevron-left", "Previous tab (⌘[)") {
            self.step_tab(win, true);
        }
        let w = (right - left - 40.0).clamp(10.0, 140.0);
        let mut j = egui::text::LayoutJob::simple(tab, font, soft, w);
        j.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.painter().layout_job(j);
        let gw = g.size().x;
        ui.painter().galley(pos2(left + 19.0, y - g.size().y / 2.0), g, soft);
        if step(ui, left + 20.0 + gw, "chevron-right", "Next tab (⌘])") {
            self.step_tab(win, false);
        }

        // Dragging the bar.
        if drag.drag_started() {
            let h = match mode {
                Mode::Max => avail,
                Mode::Open => self.view(win).height.clamp(MIN_OPEN_PX, (avail - 40.0).max(MIN_OPEN_PX)),
                _ => BAR_PX,
            };
            let y = ui.input(|i| i.pointer.press_origin()).map_or(rect.min.y, |p| p.y);
            self.view(win).resize_from = Some((y, h));
        }
        if let (Some((y0, h0)), Some(p)) = (self.view(win).resize_from, ui.input(|i| i.pointer.latest_pos())) {
            let h = h0 + y0 - p.y;
            if h < MIN_OPEN_PX / 2.0 {
                self.unfocus(win);
                self.view(win).mode = Mode::Min;
            } else {
                let v = self.view(win);
                v.mode = if h > avail - 20.0 { Mode::Max } else { Mode::Open };
                if v.mode == Mode::Open {
                    v.height = h.max(MIN_OPEN_PX);
                }
            }
        }
        if drag.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            self.view(win).resize_from = None;
        }
    }

    /// The grid, its arrows and the row of controls under it.
    fn grid(&mut self, ui: &mut egui::Ui, rect: Rect, win: u64, st: &FlowSettings, tk: &Tokens) {
        let Some(sheet) = self.open(win).and_then(|o| o.doc.sheet(&self.views.get(&win)?.sheet)).cloned() else { return };
        let v = self.view(win);
        let z = v.zoom as f32 / 100.0;
        let (focused, head, range, drawing) = (v.focused, v.head, v.range(), v.drawing);
        let reveal = std::mem::take(&mut v.reveal);
        let size = st.font_size as f32 * z;
        let row_h = st.row_height as f32 * z;
        let family = if st.mono { FontFamily::Monospace } else { FontFamily::Proportional };
        let (aff, neg) = (st.color(true), st.color(false));
        let side = |c: usize| if fd::is_aff_column(c) { aff } else { neg };
        let unused = |c: usize| c == 0 && sheet.side == Side::Neg;
        let pad = |indent: u8| 6.0 + indent as f32 * 0.55 * size;

        // Lay everything out first: a row is as tall as its tallest cell.
        let mut g = Geometry { numbers: if st.row_numbers { 1.9 * size } else { 0.0 }, col: 0.0, header: row_h.max(size * 0.85 * 1.3 + 7.0), tops: Vec::with_capacity(sheet.rows + 1), width: rect.width().max(COLS as f32 * 7.5 * size) };
        g.col = (g.width - g.numbers) / COLS as f32;
        let edit = self.views.get(&win).and_then(|v| v.edit.as_ref()).map(|e| (e.row, e.col, e.text.clone(), e.indent));
        let mut heights = vec![row_h; sheet.rows];
        let mut laid: HashMap<(usize, usize), Arc<egui::Galley>> = HashMap::new();
        for (&(r, c), cell) in &sheet.cells {
            if cell.text.is_empty() || r >= sheet.rows || edit.as_ref().is_some_and(|e| (e.0, e.1) == (r, c)) {
                continue;
            }
            let w = g.col - 1.0 - 6.0 - pad(cell.indent);
            let gal = ui.fonts(|f| f.layout_job(cell_job(&cell.text, cell, size, family.clone(), w, tk.text)));
            heights[r] = heights[r].max(gal.rows.len() as f32 * size * 1.3 + 7.0);
            laid.insert((r, c), gal);
        }
        if let Some((r, c, text, indent)) = &edit {
            let cell = sheet.cell(*r, *c).cloned().unwrap_or_default();
            let w = g.col - 1.0 - 6.0 - pad(*indent);
            let n = ui.fonts(|f| f.layout_job(cell_job(text, &cell, size, family.clone(), w, tk.text))).rows.len();
            if let Some(h) = heights.get_mut(*r) {
                // The browser's text box is two lines tall at least.
                *h = h.max(n.max(2) as f32 * size * 1.3 + 7.0);
            }
        }
        let mut y = g.header;
        for h in &heights {
            g.tops.push(y);
            y += h;
        }
        g.tops.push(y);

        let peers: Vec<(Color32, usize, usize)> = self.session.iter().flat_map(|s| s.peers()).filter(|p| p.sheet == sheet.id && p.row < g.rows() && p.col < COLS).map(|p| (crate::editor::hsl(p.hue, 0.7, 0.45), p.row, p.col)).collect();
        let find = self.views.get(&win).map(|v| &v.find).filter(|f| f.open).map(|f| (f.query.clone(), f.case, f.word, f.matches.get(f.current).filter(|m| m.sheet_id == sheet.id).map(|m| m.pos)));

        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("flow-scroll", win)).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::both().id_salt(("flow-scroll", win, egui::Id::new(&sheet.id))).auto_shrink([false, false]).animated(false).show(&mut child, |ui| {
            let origin = ui.cursor().min;
            let (all, _) = ui.allocate_exact_size(vec2(g.width, g.height() + ADD_ROWS_H), Sense::hover());
            let clip = ui.clip_rect();
            let body = Rect::from_min_size(origin, vec2(g.width, g.height()));
            let resp = ui.interact(body, grid_id(win), Sense::click_and_drag());
            let p = ui.painter().clone();
            let snap = |r: Rect| r.round_to_pixels(p.pixels_per_point());
            let place = |r: usize, c: usize| snap(g.cell(r, c).translate(origin.to_vec2()));
            let top = g.tops.partition_point(|t| origin.y + t <= clip.min.y).saturating_sub(1);
            let end = (g.tops.partition_point(|t| origin.y + t < clip.max.y)).min(g.rows());

            for r in top..end {
                for c in 0..COLS {
                    let at = place(r, c);
                    let pos = CellPos::new(r, c);
                    let selected = range.contains(pos);
                    let bg = if unused(c) {
                        tk.bg_soft
                    } else if selected {
                        if focused { tk.accent_soft } else { tk.hover }
                    } else {
                        mix(side(c), tk.bg, 0.14)
                    };
                    p.rect_filled(at, 0.0, bg);
                    p.rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 1.0), at.max), 0.0, tk.divider_faint);
                    p.rect_filled(Rect::from_min_max(pos2(at.max.x - 1.0, at.min.y), at.max), 0.0, tk.border_soft);
                    let cell = sheet.cell(r, c);
                    if cell.is_some_and(|c| c.src.is_some()) {
                        p.rect_filled(Rect::from_min_max(at.min, pos2(at.min.x + 3.0, at.max.y - 1.0)), 0.0, TEAL);
                    }
                    if let (Some(cell), Some(gal)) = (cell, laid.get(&(r, c))) {
                        let t = pos2(at.min.x + pad(cell.indent), at.min.y + 3.0);
                        if let Some((q, case, word, current)) = &find {
                            let fill = if *current == Some(pos) { MATCH_CURRENT } else { MATCH };
                            for hit in find::hits(&cell.text, q, *case, *word) {
                                let from = cell.text[..hit.start].chars().count();
                                for k in from..from + cell.text[hit].chars().count() {
                                    let (a, b) = (gal.pos_from_cursor(egui::text::CCursor::new(k)), gal.pos_from_cursor(egui::text::CCursor::new(k + 1)));
                                    if a.min.y == b.min.y {
                                        p.rect_filled(Rect::from_min_max(a.min, b.max).translate(t.to_vec2()), 0.0, fill);
                                    }
                                }
                            }
                        }
                        p.galley(t, gal.clone(), tk.text);
                        decorate(&p, t, gal, cell, size, tk.text);
                    }
                }
            }
            for (color, r, c) in &peers {
                p.rect_stroke(place(*r, *c), 0.0, Stroke::new(2.0_f32, *color), StrokeKind::Inside);
            }
            if edit.is_none() && head.row < g.rows() {
                p.rect_stroke(place(head.row, head.col), 0.0, Stroke::new(2.0_f32, if focused { tk.accent } else { tk.text_faint }), StrokeKind::Inside);
            }

            // Typing in a cell.
            let mut done = false;
            if let Some(e) = self.view(win).edit.as_mut() {
                let at = place(e.row.min(g.rows() - 1), e.col);
                p.rect_filled(at.shrink(1.0), 0.0, if unused(e.col) { tk.bg_soft } else if focused { tk.accent_soft } else { tk.hover });
                let cell = sheet.cell(e.row, e.col).cloned().unwrap_or_default();
                let left = pad(e.indent);
                let t = Rect::from_min_max(pos2(at.min.x + left, at.min.y + 3.0), pos2(at.max.x - 7.0, at.max.y - 4.0));
                let (w, color, family) = (t.width(), tk.text, family.clone());
                let mut layout = |ui: &egui::Ui, b: &dyn egui::TextBuffer, _: f32| ui.fonts(|f| f.layout_job(cell_job(b.as_str(), &cell, size, family.clone(), w, color)));
                let id = edit_id(win);
                let r = ui.put(t, egui::TextEdit::multiline(&mut e.text).id(id).frame(false).margin(0).desired_width(w).desired_rows(1).lock_focus(true).layouter(&mut layout));
                if std::mem::take(&mut e.fresh) {
                    r.request_focus();
                    let end = egui::text::CCursor::new(e.text.chars().count());
                    // A new state: its undo starts here, not in the last cell.
                    let mut s = egui::text_edit::TextEditState::default();
                    s.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    s.store(ui.ctx(), id);
                } else if !r.has_focus() && !ui.input(|i| i.key_pressed(Key::Escape)) && ui.input(|i| i.pointer.any_pressed()) {
                    done = true;
                }
                ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
                p.rect_stroke(at, 0.0, Stroke::new(2.0_f32, tk.accent), StrokeKind::Inside);
            }

            // Row numbers, then the speech names, stay put as the rest scrolls.
            if st.row_numbers {
                let x = clip.min.x;
                for r in top..end {
                    let at = snap(Rect::from_x_y_ranges(x..=x + g.numbers, origin.y + g.tops[r]..=origin.y + g.tops[r + 1]));
                    p.rect_filled(at, 0.0, tk.surface);
                    p.rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 1.0), at.max), 0.0, tk.divider_faint);
                    p.rect_filled(Rect::from_min_max(pos2(at.max.x - 1.0, at.min.y), at.max), 0.0, tk.border_soft);
                    p.text(pos2(at.center().x - 0.5, at.min.y + 4.0 + size * 0.75 * 0.65), egui::Align2::CENTER_CENTER, r + 1, FontId::new(size * 0.75, family.clone()), tk.text_faint);
                }
            }
            for (c, name) in COLUMNS.iter().enumerate() {
                let at = snap(Rect::from_min_size(pos2(origin.x + g.numbers + c as f32 * g.col, clip.min.y), vec2(g.col, g.header)));
                let (bg, fg) = if unused(c) { (tk.bg_soft, tk.text_faint) } else { (mix(side(c), tk.bg, 0.32), tk.text) };
                p.rect_filled(at, 0.0, bg);
                if c == head.col {
                    p.rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 4.0), pos2(at.max.x - 1.0, at.max.y - 1.0)), 0.0, side(c));
                }
                p.rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 1.0), at.max), 0.0, tk.border);
                p.rect_filled(Rect::from_min_max(pos2(at.max.x - 1.0, at.min.y), at.max), 0.0, tk.border_soft);
                let f = if st.mono { family.clone() } else { chrome::heavy_family() };
                p.text(at.center() - vec2(0.5, 0.5), egui::Align2::CENTER_CENTER, name, FontId::new(size * 0.85, f), fg);
            }
            if st.row_numbers {
                let at = snap(Rect::from_min_size(clip.min, vec2(g.numbers, g.header)));
                p.rect_filled(at, 0.0, tk.surface);
                p.rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 1.0), at.max), 0.0, tk.border);
                p.rect_filled(Rect::from_min_max(pos2(at.max.x - 1.0, at.min.y), at.max), 0.0, tk.border_soft);
            }

            // Arrows: fractions of the grid's own size.
            let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|q| ui.rect_contains_pointer(clip) && body.contains(*q));
            let point = |fx: f64, fy: f64| origin + vec2(fx as f32 * body.width(), fy as f32 * body.height());
            let mut remove = None;
            for a in &sheet.arrows {
                let (a1, a2) = (point(a.fx1, a.fy1), point(a.fx2, a.fy2));
                let hot = !drawing && pointer.is_some_and(|q| line_distance(q, a1, a2) < 6.0 || (q - a1.lerp(a2, 0.5)).length() < 9.0);
                arrow(&p, a1, a2, tk.accent.gamma_multiply(if hot { 0.35 } else { 0.85 }), false);
                if hot {
                    let m = a1.lerp(a2, 0.5);
                    let r = ui.interact(Rect::from_center_size(m, Vec2::splat(18.0)), egui::Id::new(("flow-arrow", &a.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Remove arrow");
                    p.circle(m, 9.0, tk.bg, Stroke::new(1.2_f32, tk.accent));
                    p.text(m, egui::Align2::CENTER_CENTER, "×", FontId::proportional(11.0), tk.accent);
                    if r.clicked() {
                        remove = Some(a.id.clone());
                    }
                }
            }
            if let (true, Some((fx, fy)), Some(q)) = (drawing, self.view(win).draw_from, pointer) {
                arrow(&p, point(fx, fy), q, tk.accent.gamma_multiply(0.6), true);
            }

            // ▲ ▼ move the cell under the pointer; the + on its edge inserts one.
            let in_cells = pointer.filter(|q| q.y > clip.min.y + g.header && q.x > clip.min.x + g.numbers);
            let mut act: Option<(CellPos, Option<bool>)> = None;
            if let Some(q) = in_cells.filter(|_| !drawing) {
                let at = g.at((q - origin).to_pos2());
                if !unused(at.col) {
                    let r = place(at.row, at.col);
                    let button = |ui: &egui::Ui, rect: Rect, key: &str, tip: &str, round: bool| {
                        let b = ui.interact(rect, egui::Id::new(("flow-hover", win, egui::Id::new(key))), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let fill = if b.hovered() { tk.hover } else { tk.surface };
                        p.rect(rect, if round { 7.5 } else { 3.0 }, fill, Stroke::new(1.0_f32, tk.border), StrokeKind::Inside);
                        let c = if b.hovered() { tk.text } else if round { tk.accent } else { tk.text_secondary };
                        (b.on_hover_text(tip).clicked(), c)
                    };
                    let x = r.max.x - 17.0;
                    let mut y = r.min.y + 2.0;
                    for (show, down, tip) in [(at.row > 0, false, "Move up (⌘↑)"), (at.row + 1 < g.rows(), true, "Move down (⌘↓)")] {
                        if show {
                            let b = Rect::from_min_size(pos2(x, y), vec2(15.0, 14.0));
                            let (hit, c) = button(ui, b, if down { "down" } else { "up" }, tip, false);
                            let (m, d) = (b.center(), if down { 2.5 } else { -2.5 });
                            p.add(egui::Shape::convex_polygon(vec![m + vec2(-3.0, -d), m + vec2(3.0, -d), m + vec2(0.0, d)], c, Stroke::NONE));
                            if hit {
                                act = Some((at, Some(down)));
                            }
                            y += 15.0;
                        }
                    }
                    let gap = if r.max.y - q.y <= GAP_PX && at.row + 1 < g.rows() {
                        Some(at.row)
                    } else if q.y - r.min.y <= GAP_PX && at.row > 0 {
                        Some(at.row - 1)
                    } else {
                        None
                    };
                    if let Some(row) = gap {
                        let e = place(row, at.col);
                        let b = Rect::from_center_size(pos2(e.center().x, e.max.y), Vec2::splat(15.0));
                        let (hit, c) = button(ui, b, "insert", "Insert cell below", true);
                        for d in [vec2(3.5, 0.0), vec2(0.0, 3.5)] {
                            p.line_segment([b.center() - d, b.center() + d], Stroke::new(1.2_f32, c));
                        }
                        if hit {
                            act = Some((CellPos::new(row + 1, at.col), None));
                        }
                    }
                }
            }

            // "Add [100] more rows at the bottom".
            let full = sheet.rows >= MAX_ROWS;
            let line = Rect::from_min_size(pos2(clip.min.x, all.max.y - ADD_ROWS_H), vec2(420.0, ADD_ROWS_H));
            if clip.intersects(line) {
                let mut l = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(egui::Layout::left_to_right(egui::Align::Center)));
                l.spacing_mut().item_spacing.x = 8.0;
                l.add_space(16.0);
                let mut n = std::mem::take(&mut self.view(win).add_rows);
                let add = l.add_enabled(!full, egui::Label::new(chrome::bold("Add").size(12.0).color(tk.accent)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                let r = l.add_enabled(!full, egui::TextEdit::singleline(&mut n).id(egui::Id::new(("flow-add-rows", win))).font(FontId::proportional(12.0)).desired_width(38.0).horizontal_align(egui::Align::Center).margin(egui::Margin::symmetric(7, 3)));
                n.retain(|c| c.is_ascii_digit());
                n.truncate(3);
                l.label(RichText::new(if full { format!("more rows at the bottom: {MAX_ROWS} is the limit") } else { "more rows at the bottom".into() }).size(12.0).color(tk.text_muted));
                let enter = r.lost_focus() && l.input(|i| i.key_pressed(Key::Enter));
                if let (true, Ok(k)) = (add || enter, n.parse::<usize>()) {
                    self.change(win, |s| s.rows = (s.rows + k).min(MAX_ROWS));
                }
                self.view(win).add_rows = n;
            }

            // The mouse.
            let pressed = resp.hovered() && ui.input(|i| i.pointer.any_pressed());
            if done || (pressed && self.view(win).edit.is_some()) {
                self.commit(win);
            }
            if let Some(q) = in_cells.filter(|_| pressed) {
                let at = g.at((q - origin).to_pos2());
                let left = ui.input(|i| i.pointer.primary_pressed());
                let shift = ui.input(|i| i.modifiers.shift);
                let v = self.view(win);
                (v.focused, v.take_focus) = (true, true);
                if drawing && left {
                    let f = (((q.x - origin.x) / body.width()) as f64, ((q.y - origin.y) / body.height()) as f64);
                    match v.draw_from {
                        None => v.draw_from = Some(f),
                        Some((x1, y1)) => {
                            (v.drawing, v.draw_from) = (false, None);
                            if (q - point(x1, y1)).length() > 6.0 {
                                self.change(win, |s| s.arrows.push(Arrow { id: fd::new_id(), fx1: x1, fy1: y1, fx2: f.0.clamp(0.0, 1.0), fy2: f.1.clamp(0.0, 1.0) }));
                            }
                        }
                    }
                } else if left && shift {
                    v.head = at;
                    v.selecting = true;
                } else if left || !v.range().contains(at) {
                    v.select(at);
                    v.selecting = left;
                }
            }
            if let (true, Some(q)) = (self.view(win).selecting, ui.input(|i| i.pointer.latest_pos())) {
                if ui.input(|i| i.pointer.primary_down()) {
                    let q = q.clamp(pos2(clip.min.x + g.numbers, clip.min.y + g.header), clip.max - vec2(1.0, 1.0));
                    self.view(win).head = g.at((q - origin).to_pos2());
                } else {
                    self.view(win).selecting = false;
                }
            }
            if resp.double_clicked() && !drawing && in_cells.is_some() {
                self.begin_edit(win, None);
            }
            let here = self.view(win).head;
            if sheet.cell(here.row, here.col).is_some_and(|c| c.src.is_some()) {
                crate::chrome::context_menu(&resp, |ui| {
                    ui.set_min_width(180.0);
                    if ui.button("Jump to the card (⌘J)").clicked() {
                        self.jump_from(win, here);
                        ui.close();
                    }
                });
            }
            if drawing && in_cells.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            } else if resp.hovered() && in_cells.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Cell);
            }
            if let Some(id) = remove {
                self.change(win, |s| s.arrows.retain(|a| a.id != id));
            }
            if let Some((at, what)) = act {
                self.commit(win);
                let v = self.view(win);
                v.select(at);
                (v.focused, v.take_focus) = (true, true);
                match what {
                    Some(down) => self.move_selection(win, down),
                    None => self.insert_cell(win),
                }
            }
            if reveal && head.row < g.rows() {
                let r = g.cell(head.row, head.col).translate(origin.to_vec2());
                ui.scroll_to_rect(Rect::from_min_max(r.min - vec2(g.numbers, g.header), r.max), None);
            }
        });
    }

    /// The tab list, in the outline's place.
    pub(in crate::app) fn tabs(&mut self, ui: &mut egui::Ui, full: Rect, win: u64, st: &FlowSettings) {
        let tk = chrome::tokens_ui(ui);
        self.settle_view(win);
        let Some(o) = self.open(win) else { return };
        let sheets: Vec<(String, String, Side, bool)> = o.doc.sheets.iter().map(|s| (s.id.clone(), s.name.clone(), s.side, s.written())).collect();
        let current = self.view(win).sheet.clone();
        let p = ui.painter().with_clip_rect(full);
        p.rect_filled(full, 0.0, tk.bg);
        let rule = |y: f32| p.hline(full.x_range(), y, Stroke::new(1.0_f32, tk.border_soft));
        let mut head = egui::text::LayoutJob::default();
        head.append("FLOW TABS", 0.0, egui::TextFormat { font_id: FontId::new(12.0, chrome::heavy_family()), extra_letter_spacing: 0.48, color: tk.text_secondary, ..Default::default() });
        p.galley(pos2(full.min.x + 10.0, full.min.y + 8.5), p.layout_job(head), tk.text_secondary);
        rule(full.min.y + 28.5);

        let list = Rect::from_min_max(pos2(full.min.x, full.min.y + 29.0), pos2(full.max.x, full.max.y - 36.0));
        let mut act: Option<Box<dyn FnOnce(&mut FlowDock)>> = None;
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list).id_salt("flow-tab-list").layout(egui::Layout::top_down(egui::Align::Min)));
        lui.set_clip_rect(list);
        egui::ScrollArea::vertical().id_salt("flow-tab-scroll").auto_shrink([false, false]).show(&mut lui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            let first = ui.cursor().min.y;
            // Where a dragged tab would land: a neighbour gives way once the
            // pointer is past its middle.
            let drag = self.view(win).tab_drag.clone();
            let pointer = ui.input(|i| i.pointer.latest_pos()).map_or(0.0, |p| p.y);
            let from = drag.as_ref().and_then(|d| sheets.iter().position(|s| s.0 == d.0));
            let moving = drag.as_ref().is_some_and(|d| d.2 || (pointer - d.1).abs() >= TAB_DRAG_PX);
            let to = from.map(|from| {
                let mid = |i: usize| first + i as f32 * 24.0 + 12.0;
                (0..from).find(|i| pointer < mid(*i)).or_else(|| (from + 1..sheets.len()).rev().find(|i| pointer > mid(*i))).unwrap_or(from)
            });
            for (i, (id, name, side, written)) in sheets.iter().enumerate() {
                let (at, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click_and_drag());
                let on = *id == current;
                let p = ui.painter().clone();
                if on {
                    p.rect_filled(at, 0.0, tk.accent_soft);
                    p.rect_filled(Rect::from_min_size(at.min, vec2(3.0, 24.0)), 0.0, tk.accent);
                } else if r.hovered() {
                    p.rect_filled(at, 0.0, tk.hover);
                }
                let fade = if moving && from == Some(i) { 0.55 } else { 1.0 };
                let dot = pos2(at.min.x + 17.0, at.center().y);
                if *written {
                    p.circle_filled(dot, 4.0, st.color(*side == Side::Aff).gamma_multiply(fade));
                } else {
                    p.circle_stroke(dot, 2.9, Stroke::new(1.5_f32, tk.text.gamma_multiply(0.5 * fade)));
                }
                let text = Rect::from_min_max(pos2(at.min.x + 29.0, at.min.y), pos2(at.max.x - 10.0, at.max.y));
                let renaming = self.view(win).tab_rename.as_ref().is_some_and(|t| t.0 == *id);
                if renaming {
                    let (_, mut s, fresh) = self.view(win).tab_rename.take().expect("just checked");
                    let e = ui.put(text.shrink2(vec2(0.0, 2.0)), egui::TextEdit::singleline(&mut s).font(FontId::proportional(13.6)).margin(egui::Margin::symmetric(4, 1)));
                    if fresh {
                        e.request_focus();
                        select_all(ui.ctx(), e.id, &s);
                    }
                    if fresh || !e.lost_focus() {
                        self.view(win).tab_rename = Some((id.clone(), s, false));
                    } else {
                        let esc = ui.input(|i| i.key_pressed(Key::Escape));
                        let (id, name) = (id.clone(), name.clone());
                        act = Some(Box::new(move |f| {
                            let s = s.trim().to_string();
                            if !esc && !s.is_empty() && s != name {
                                f.change_doc(win, |d| {
                                    let n = d.unique_name(&s, Some(&id));
                                    if let Some(t) = d.sheets.iter_mut().find(|t| t.id == id) {
                                        t.name = n;
                                    }
                                });
                            }
                            f.view(win).take_focus = true;
                        }));
                    }
                } else {
                    let font = FontId::new(13.6, if on { chrome::bold_family() } else { FontFamily::Proportional });
                    let mut j = egui::text::LayoutJob::simple(name.clone(), font, tk.text.gamma_multiply(fade), text.width());
                    j.wrap = egui::text::TextWrapping::truncate_at_width(text.width());
                    let g = p.layout_job(j);
                    p.galley(pos2(text.min.x, text.center().y - g.size().y / 2.0), g, tk.text);
                }
                if moving && to == Some(i) && from != Some(i) {
                    let y = if from > Some(i) { at.min.y + 1.0 } else { at.max.y - 1.0 };
                    p.hline(at.x_range(), y, Stroke::new(2.0_f32, tk.accent));
                }
                if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                    self.go_to_tab(win, id);
                    let v = self.view(win);
                    v.tab_drag = Some((id.clone(), pointer, false));
                    v.take_focus = true;
                }
                if r.double_clicked() {
                    self.view(win).tab_rename = Some((id.clone(), name.clone(), true));
                }
                crate::chrome::context_menu(&r, |ui| {
                    ui.set_min_width(180.0);
                    if ui.button("Rename").clicked() {
                        self.view(win).tab_rename = Some((id.clone(), name.clone(), true));
                        ui.close();
                    }
                    let (label, other) = if *side == Side::Aff { ("Make it a neg tab", Side::Neg) } else { ("Make it an aff tab", Side::Aff) };
                    if ui.button(label).clicked() {
                        let id = id.clone();
                        act = Some(Box::new(move |f| {
                            f.change_doc(win, |d| {
                                if let Some(t) = d.sheets.iter_mut().find(|t| t.id == id) {
                                    t.side = other;
                                }
                            })
                        }));
                        ui.close();
                    }
                    if ui.button(RichText::new("Delete tab").color(tk.danger)).clicked() {
                        let (id, written) = (id.clone(), *written);
                        act = Some(Box::new(move |f| {
                            if f.open(win).is_some_and(|o| o.doc.sheets.len() < 2) {
                                f.say("A flow needs at least one tab.");
                            } else if written {
                                f.ask = Some((win, Ask::DeleteTab(id)));
                            } else {
                                f.change_doc(win, |d| d.delete_sheet(&id));
                            }
                        }));
                        ui.close();
                    }
                });
            }
            if let Some(d) = &mut self.view(win).tab_drag {
                d.2 = moving;
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.view(win).tab_drag = None;
                    if let (true, Some(from), Some(to)) = (moving, from, to.filter(|t| Some(*t) != from)) {
                        self.change_doc(win, |d| {
                            let s = d.sheets.remove(from);
                            d.sheets.insert(to, s);
                        });
                    }
                }
            }
        });
        if let Some(f) = act {
            f(self);
        }

        rule(full.max.y - 35.5);
        let w = (full.width() - 1.0 - 26.0) / 2.0;
        for (k, (label, side)) in [("+ Aff tab", Side::Aff), ("+ Neg tab", Side::Neg)].into_iter().enumerate() {
            let at = Rect::from_min_size(pos2(full.min.x + 10.0 + k as f32 * (w + 6.0), full.max.y - 29.0), vec2(w, 23.0));
            let r = ui.interact(at, egui::Id::new(("flow-add-tab", win, k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect(at, 4.0, if r.hovered() { tk.hover } else { tk.bg }, Stroke::new(1.0_f32, tk.border_soft), StrokeKind::Inside);
            p.text(at.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(12.8), st.color(side == Side::Aff));
            if r.clicked() {
                self.commit(win);
                self.change_doc(win, |d| d.add_sheet(side));
                let s = self.open(win).map(|o| o.doc.active().clone());
                if let Some(s) = s {
                    let v = self.view(win);
                    v.home_on(&s);
                    v.take_focus = true;
                }
            }
        }
    }

    /// The flow's styles, in the ribbon where the Verbatim ones are.
    pub(in crate::app) fn styles(&mut self, ui: &mut egui::Ui, win: u64) {
        use chrome::{COL_GAP, ROW_GAP, ROW_H};
        let tk = chrome::tokens_ui(ui);
        let drawing = self.view(win).drawing;
        chrome::panel_rule(ui);
        let size = 12.48;
        let wide = chrome::job_width(ui, &chrome::job("→ Arrow", chrome::fmt(size, false, tk.text))) + 16.4;
        let items: [(&str, &str, Option<Mark>); 7] = [
            ("B", "Bold (⌘B)", Some(Mark::Bold)),
            ("I", "Italic (⌘I)", Some(Mark::Italic)),
            ("U", "Underline (⌘U)", Some(Mark::Underline)),
            ("U", "Double underline (⌘⇧U)", Some(Mark::Dunder)),
            ("S", "Strikethrough (⌘⇧X)", Some(Mark::Strike)),
            ("→ Arrow", "Draw an arrow: click where it starts, then where it ends (⌘L)", None),
            ("Clear", "Clear the styles", None),
        ];
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(COL_GAP, ROW_GAP);
            for row in [0..5, 5..7] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(COL_GAP, 0.0);
                    for k in row {
                        let (label, tip, mark) = items[k];
                        let (at, r) = ui.allocate_exact_size(vec2(if k % 5 == 0 { wide } else { 48.0 }, ROW_H), Sense::click());
                        chrome::button_face(ui, at, &r, false, true);
                        let lit = k == 5 && drawing;
                        if lit {
                            ui.painter().rect_filled(at, 3.0, tk.accent);
                        }
                        let color = if lit { Color32::WHITE } else { tk.text };
                        let cell = Cell { italic: mark == Some(Mark::Italic), bold: mark == Some(Mark::Bold), underline: mark == Some(Mark::Underline), dunder: mark == Some(Mark::Dunder), strike: mark == Some(Mark::Strike), ..Cell::text(label) };
                        let family = if cell.italic { FontFamily::Name(crate::fonts::ITALIC.into()) } else { FontFamily::Proportional };
                        let mut j = cell_job(label, &Cell { italic: false, ..cell.clone() }, size, family, 1000.0, color);
                        j.wrap.max_width = f32::INFINITY;
                        let g = ui.painter().layout_job(j);
                        let t = at.center() - g.size() / 2.0;
                        ui.painter().galley(t, g.clone(), color);
                        let under = if cell.dunder { 2 } else { cell.underline as u8 };
                        chrome::text_lines(ui.painter(), t, &g, size, color, chrome::TextLines { under, strike: cell.strike, offset: None });
                        if r.on_hover_text(tip).clicked() {
                            match k {
                                5 => self.toggle_drawing(win),
                                _ => self.run_mark(win, mark),
                            }
                            self.view(win).take_focus = true;
                        }
                    }
                });
            }
        });
    }

    /// Find in the flow: the document Find bar's look, at the top right.
    fn find_bar(&mut self, ctx: &egui::Context, win: u64, top: f32, tk: &Tokens) {
        let Some(doc) = self.open(win).map(|o| o.doc.clone()) else { return };
        let mut f = std::mem::take(&mut self.view(win).find);
        let was = f.matches.get(f.current).map(|m| (m.sheet_id.clone(), m.pos));
        f.matches = find::find_in_flow(&doc, &f.query, f.case, f.word);
        f.current = was.and_then(|w| f.matches.iter().position(|m| (m.sheet_id.clone(), m.pos) == w)).unwrap_or(0);
        let (mut jump, mut close) = (false, false);
        let frame = egui::Frame::new().fill(tk.bg).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(6).shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(31) });
        let right = ctx.screen_rect().max.x - 16.0;
        let shown = egui::Area::new(egui::Id::new(("flow-find-bar", win))).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(pos2(right, top + 8.0)).show(ctx, |ui| {
            frame.inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.6;
                    let r = ui.add(egui::TextEdit::singleline(&mut f.query).id(find_id(win)).hint_text("Find").font(FontId::proportional(13.6)).desired_width(150.0).margin(egui::Margin::symmetric(7, 6)));
                    if r.has_focus() {
                        ui.painter().rect_stroke(r.rect, 3.0, Stroke::new(2.0_f32, tk.accent), StrokeKind::Middle);
                    }
                    if std::mem::take(&mut f.focus) {
                        r.request_focus();
                        select_all(ui.ctx(), r.id, &f.query);
                    }
                    jump |= r.changed();
                    if r.has_focus() || r.lost_focus() {
                        let (enter, shift, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
                        close |= esc;
                        if enter && !f.matches.is_empty() {
                            let n = f.matches.len();
                            f.current = (f.current + if shift { n - 1 } else { 1 }) % n;
                            jump = true;
                        }
                        if enter {
                            r.request_focus();
                        }
                    }
                    for (on, label, tip) in [(&mut f.case, "Aa", "Match case"), (&mut f.word, "W", "Whole word")] {
                        ui.spacing_mut().button_padding = vec2(5.6, 3.0);
                        let b = egui::Button::new(RichText::new(label).size(13.6)).fill(if *on { tk.hover_strong } else { tk.bg }).stroke(Stroke::new(1.0_f32, if *on { tk.accent } else { tk.border_soft })).corner_radius(3);
                        if ui.add(b).on_hover_text(tip).clicked() {
                            *on = !*on;
                            jump = true;
                        }
                    }
                    let n = f.matches.len();
                    ui.allocate_ui_with_layout(vec2(54.4, 20.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} of {n}", if n == 0 { 0 } else { f.current + 1 })).size(13.6).color(tk.text_muted));
                    });
                    let icon = |ui: &mut egui::Ui, name: &str, tip: &str, on: bool, enabled: bool| {
                        let (at, r) = ui.allocate_exact_size(vec2(30.0, 21.0), if enabled { Sense::click() } else { Sense::hover() });
                        ui.painter().rect(at, 3.0, if on || (enabled && r.hovered()) { tk.hover_strong } else { tk.bg }, Stroke::new(1.0_f32, if on { tk.accent } else { tk.border_soft }), StrokeKind::Inside);
                        chrome::paint_icon(ui, at.center(), if name == "close" { 17.6 } else { 13.6 }, name, if enabled { tk.text } else { tk.text.gamma_multiply(0.5) });
                        r.on_hover_text(tip).clicked()
                    };
                    for (name, tip, step) in [("chevron-left", "Previous match", n.max(1) - 1), ("chevron-right", "Next match", 1)] {
                        if icon(ui, name, tip, false, n > 0) {
                            f.current = (f.current + step) % n;
                            jump = true;
                        }
                    }
                    if icon(ui, if f.list { "chevron-up" } else { "chevron-down" }, "Show matches in context", f.list, true) {
                        f.list = !f.list;
                    }
                    close |= icon(ui, "close", "Close find", false, true);
                });
            });
        });
        if f.list {
            let r = shown.response.rect;
            egui::Area::new(egui::Id::new(("flow-find-list", win))).order(egui::Order::Foreground).fixed_pos(pos2(r.min.x, r.max.y + 6.0)).show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(r.width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if f.matches.is_empty() {
                        egui::Frame::new().inner_margin(egui::Margin::symmetric(11, 10)).show(ui, |ui| ui.label(RichText::new(if f.query.is_empty() { "Type to search" } else { "No matches" }).size(13.6).italics().color(tk.text_muted)));
                    }
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for (i, m) in f.matches.iter().enumerate() {
                            let (at, r) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
                            let p = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
                            if i == f.current {
                                p.rect_filled(at, 0.0, if ui.visuals().dark_mode { Color32::from_rgb(0x1f, 0x2a, 0x45) } else { Color32::from_rgb(0xea, 0xf2, 0xff) });
                            } else if r.hovered() {
                                p.rect_filled(at, 0.0, tk.hover);
                            }
                            p.hline(at.x_range(), at.max.y - 0.5, Stroke::new(1.0_f32, tk.divider));
                            let (tag_bg, tag_fg) = if ui.visuals().dark_mode { (Color32::from_rgb(0x43, 0x36, 0x18), Color32::from_rgb(0xf5, 0xc6, 0x6b)) } else { (Color32::from_rgb(0xf8, 0xeb, 0xd8), Color32::from_rgb(0x8a, 0x5a, 0x14)) };
                            let g = p.layout_no_wrap(m.sheet_name.to_uppercase(), FontId::new(11.2, chrome::bold_family()), tag_fg);
                            let w = (g.size().x + 12.8).max(39.2);
                            let pill = Rect::from_center_size(pos2(at.min.x + 9.6 + w / 2.0, at.center().y), vec2(w, 15.0));
                            p.rect_filled(pill, 8.0, tag_bg);
                            p.galley(pill.center() - g.size() / 2.0, g, tag_fg);
                            // 30 characters either side of the hit.
                            let (a, b) = (m.text[..m.at.start].chars(), m.text[m.at.end..].chars());
                            let skip = a.clone().count().saturating_sub(30);
                            let mut j = egui::text::LayoutJob::default();
                            let f13 = chrome::fmt(13.6, false, tk.text);
                            let one = |s: String| s.replace('\n', " ");
                            j.append(&one(format!("{}{}", if skip > 0 { "…" } else { "" }, a.skip(skip).collect::<String>())), 0.0, f13.clone());
                            j.append(&one(m.text[m.at.clone()].to_string()), 0.0, egui::TextFormat { background: if i == f.current { MATCH_CURRENT } else { MATCH }, ..f13.clone() });
                            j.append(&one(format!("{}{}", b.clone().take(30).collect::<String>(), if b.count() > 30 { "…" } else { "" })), 0.0, f13);
                            let g = p.layout_job(j);
                            p.galley(pos2(pill.max.x + 8.0, at.center().y - g.size().y / 2.0), g, tk.text);
                            if r.clicked() {
                                f.current = i;
                                jump = true;
                            }
                        }
                    });
                });
            });
        }
        if jump {
            f.matches = find::find_in_flow(&doc, &f.query, f.case, f.word);
            f.current = f.current.min(f.matches.len().saturating_sub(1));
            if let Some(m) = f.matches.get(f.current) {
                self.commit(win);
                let v = self.view(win);
                v.sheet = m.sheet_id.clone();
                v.select(m.pos);
                v.reveal = true;
            }
        }
        let v = self.view(win);
        v.find = f;
        if close {
            v.find.open = false;
            v.take_focus = true;
        }
    }
}

/// Put the whole text of a box under the selection.
fn select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut s = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let (a, b) = (egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
    s.cursor.set_char_range(Some(egui::text::CCursorRange::two(a, b)));
    s.store(ctx, id);
}

impl App {
    /// The dock, along the bottom of what's left of the window. True when it
    /// covers the documents.
    pub(in crate::app) fn flow_panel(&mut self, ctx: &egui::Context) -> bool {
        let win = self.win_id;
        if self.flows.open(win).is_none() {
            return false;
        }
        let tk = chrome::tokens(ctx);
        let st = self.settings.flow.clone();
        let f = &mut self.flows;
        f.settle_view(win);
        // The document took the keyboard: the flow gives back the outline.
        let keyboard = ctx.memory(|m| m.focused());
        if f.focused(win) && keyboard.is_some_and(|k| self.tabs.iter().any(|t| t.editor.id == k)) && !f.view(win).take_focus {
            f.unfocus(win);
        }
        let area = ctx.available_rect();
        let avail = area.height();
        let mode = f.view(win).mode;
        let h = match mode {
            Mode::Auto | Mode::Min => BAR_PX,
            Mode::Open => f.view(win).height.max(MIN_OPEN_PX).min(avail - 40.0),
            Mode::Max => avail,
        }
        .round();
        let speech = f.speech && !f.editing_preset(win);
        egui::TopBottomPanel::bottom("flow-dock").exact_height(h).frame(egui::Frame::new().fill(tk.bg)).show_separator_line(false).show(ctx, |ui| {
            let full = ui.max_rect();
            let border = if speech { 2.0 } else { 1.0 };
            let c = if speech || !matches!(mode, Mode::Open | Mode::Max) { tk.accent } else { tk.border };
            ui.painter().rect_filled(Rect::from_min_size(full.min, vec2(full.width(), border)), 0.0, c);
            let bar = Rect::from_min_size(full.min + vec2(0.0, border), vec2(full.width(), 26.0));
            let body = Rect::from_min_max(pos2(full.min.x, bar.max.y), full.max);
            if matches!(mode, Mode::Open | Mode::Max) && body.height() > 1.0 {
                f.grid(ui, body, win, &st, &tk);
            }
            f.bar(ui, bar, win, avail, &st, &tk);
        });
        if f.views.get(&win).is_some_and(|v| v.find.open) {
            f.find_bar(ctx, win, area.min.y, &tk);
        }
        // Keep the keyboard in the grid while the flow has it.
        let v = f.view(win);
        let idle = v.focused && v.edit.is_none() && v.rename.is_none() && v.tab_rename.is_none();
        if std::mem::take(&mut v.take_focus) && idle || (idle && keyboard.is_none()) {
            ctx.memory_mut(|m| m.request_focus(grid_id(win)));
        }
        if idle {
            ctx.memory_mut(|m| m.set_focus_lock_filter(grid_id(win), egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        }
        if let (true, Some(s)) = (v.focused, &mut f.session) {
            let v = &f.views[&win];
            if f.preset.is_none() {
                s.set_cursor(&v.sheet, v.head.row, v.head.col);
            }
        }
        f.view(win).mode == Mode::Max
    }

    /// The dock's pop-ups and the preset bar, in the window they belong to.
    pub(in crate::app) fn flow_dialogs(&mut self, ctx: &egui::Context) {
        let win = self.win_id;
        let st = self.settings.flow.clone();
        let tk = chrome::tokens(ctx);
        self.preset_bar(ctx, win, &tk);
        if self.flows.ask.as_ref().is_none_or(|a| a.0 != win) {
            return;
        }
        let Some((_, ask)) = self.flows.ask.take() else { return };
        let f = &mut self.flows;
        // Put back when nothing was answered this frame.
        let mut keep = None;
        let key = |k: Key| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
        match ask {
            Ask::NewFlow => {
                enum Pick {
                    Blank,
                    Use(usize),
                    Make,
                    Edit(usize),
                    Delete(usize),
                    Join,
                    Cancel,
                }
                const KEYS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
                let mut pick = KEYS.iter().position(|k| key(*k)).and_then(|i| if i == 0 { Some(Pick::Blank) } else { (i <= f.presets.len()).then(|| Pick::Use(i - 1)) });
                let open = chrome::route_dialog(ctx, "flow-new", 420.0, |ui| {
                    let w = ui.available_width();
                    let top = ui.cursor().min;
                    chrome::route_header(ui, "New flow…");
                    let x = Rect::from_min_size(pos2(top.x + w - 14.4, top.y - 7.2), vec2(24.0, 24.0));
                    let r = ui.interact(x, egui::Id::new("flow-new-x"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.hovered() {
                        ui.painter().rect_filled(x, 4.0, tk.hover);
                    }
                    ui.painter().text(x.center() - vec2(0.0, 2.0), egui::Align2::CENTER_CENTER, "×", FontId::new(18.4, FontFamily::Name(crate::fonts::BUTTON.into())), tk.text_muted);
                    if r.on_hover_text("Close (Esc)").clicked() {
                        pick = Some(Pick::Cancel);
                    }
                    if chrome::route_card(ui, vec2(w, 54.9), "Blank flow", "An empty flow", Some("1"), false, false, true).clicked() {
                        pick = Some(Pick::Blank);
                    }
                    ui.label(chrome::bold("PRESETS").size(10.9).extra_letter_spacing(0.44).color(tk.text_muted));
                    let full = f.presets.len() >= MAX_PRESETS;
                    let sub = if full { format!("{MAX_PRESETS} is the most; delete one first") } else { "Set up tabs and cells to start flows from".into() };
                    if chrome::route_card(ui, vec2(w, 54.9), "Make a preset", &sub, None, false, true, !full).clicked() {
                        pick = Some(Pick::Make);
                    }
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let list = |ui: &mut egui::Ui, pick: &mut Option<Pick>| {
                            for (i, p) in f.presets.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let names = p.doc.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" · ");
                                    let lw = ui.available_width() - 99.2;
                                    if chrome::route_card(ui, vec2(lw, 54.9), &p.name, &names, Some(&(i + 2).to_string()), false, false, true).clicked() {
                                        *pick = Some(Pick::Use(i));
                                    }
                                    for (icon, tip, color, what) in [("edit", "Edit preset", tk.text, Pick::Edit(i)), ("trash", "Delete preset", tk.danger, Pick::Delete(i))] {
                                        let (at, r) = ui.allocate_exact_size(vec2(41.6, 54.9), Sense::click());
                                        ui.painter().rect(at, 6.0, if r.hovered() { tk.hover } else { tk.surface }, Stroke::new(1.0_f32, tk.border_soft), StrokeKind::Inside);
                                        chrome::paint_icon(ui, at.center(), 12.8, icon, color);
                                        if r.on_hover_text(tip).clicked() {
                                            *pick = Some(what);
                                        }
                                    }
                                });
                            }
                        };
                        if f.presets.is_empty() {
                            ui.allocate_space(vec2(w, 0.0));
                        } else {
                            let room = (ctx.screen_rect().height() * 0.85 - 330.0).max(60.0);
                            egui::ScrollArea::vertical().max_height(room).show(ui, |ui| list(ui, &mut pick));
                        }
                    });
                    if chrome::route_card(ui, vec2(w, 53.3), "Join a shared flow", "Paste the code someone sent you", None, true, false, true).clicked() {
                        pick = Some(Pick::Join);
                    }
                    ui.allocate_ui_with_layout(vec2(w, 24.5), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().button_padding = vec2(9.6, 4.0);
                        if ui.add(egui::Button::new(RichText::new("Cancel").size(12.8).color(tk.text_muted)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, tk.border_soft))).clicked() {
                            pick = Some(Pick::Cancel);
                        }
                    });
                })
                .is_some();
                match pick {
                    None if open => keep = Some(Ask::NewFlow),
                    None | Some(Pick::Cancel) => {}
                    Some(Pick::Blank) => f.settle(win, Then::Start(Box::new(FlowDoc::new(st.stock_issues))), &st),
                    Some(Pick::Use(i)) => {
                        let doc = f.presets[i].doc.clone();
                        f.settle(win, Then::Start(Box::new(doc)), &st);
                    }
                    Some(Pick::Make) => f.enter_preset(win, None, &st),
                    Some(Pick::Edit(i)) => {
                        let p = f.presets[i].clone();
                        f.enter_preset(win, Some(p), &st);
                    }
                    Some(Pick::Delete(i)) => keep = Some(Ask::DeletePreset(f.presets[i].id.clone())),
                    Some(Pick::Join) if !self.settings.pairing_enabled => f.say("Turn on Enable collaboration in Settings → Collaboration first."),
                    Some(Pick::Join) => {
                        keep = Some(Ask::JoinCode(String::new()));
                        f.ask_fresh = true;
                    }
                }
            }
            Ask::Unsaved(then) => {
                let name = f.flow.as_ref().and_then(|f| f.name.clone()).unwrap_or_else(|| UNNAMED.into());
                let mut pick = [Key::Num1, Key::Num2, Key::Num3].iter().position(|k| key(*k));
                let open = chrome::route_dialog(ctx, "flow-unsaved", 470.0, |ui| {
                    let w = ui.available_width();
                    chrome::route_header(ui, &format!("\"{name}\" has unsaved changes. Save before closing?"));
                    ui.horizontal(|ui| {
                        for (i, (t, s)) in [("Save", "Write to the existing file, then close."), ("Save As…", "Pick a location, then close."), ("Don't save", "Discard changes and close. Recovery journal is dropped.")].into_iter().enumerate() {
                            if chrome::route_card(ui, vec2((w - 16.0) / 3.0, 88.0), t, s, Some(&(i + 1).to_string()), true, false, true).clicked() {
                                pick = Some(i);
                            }
                        }
                    });
                    ui.allocate_ui_with_layout(vec2(w, 24.5), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Cancel").size(12.8).color(tk.text_muted)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, tk.border_soft))).clicked() {
                            pick = Some(9);
                        }
                    });
                })
                .is_some();
                match pick {
                    None if open => keep = Some(Ask::Unsaved(then)),
                    Some(i @ (0 | 1)) => {
                        if f.save(win, i == 1, false, &st) {
                            f.go_on(win, then, &st);
                        }
                    }
                    Some(2) => {
                        if let Some(o) = &mut f.flow {
                            o.dirty = false;
                        }
                        f.go_on(win, then, &st);
                    }
                    _ => {}
                }
            }
            Ask::Foreign => {
                let name = f.flow.as_ref().and_then(|f| f.name.clone()).unwrap_or_else(|| "This file".into());
                match chrome::confirm(ctx, "flow-foreign", "Flow", &format!("{name} was made by another app. Saving over it rewrites it as a CardMirror flow, which can drop formatting or formulas it had. Save over it, or save a copy?"), "Save over it", "Save a copy") {
                    None => keep = Some(Ask::Foreign),
                    Some(over) => {
                        if let Some(o) = f.flow.as_mut().filter(|_| over) {
                            o.foreign = false;
                        }
                        f.save(win, !over, false, &st);
                    }
                }
            }
            Ask::DeleteTab(id) => {
                let name = f.open(win).and_then(|o| o.doc.sheet(&id)).map_or(String::new(), |s| s.name.clone());
                match chrome::confirm(ctx, "flow-delete-tab", "Flow", &format!("Delete the tab “{name}” and everything on it? ⌘Z brings it back."), "Delete", "Cancel") {
                    None => keep = Some(Ask::DeleteTab(id)),
                    Some(true) => f.change_doc(win, |d| d.delete_sheet(&id)),
                    Some(false) => {}
                }
            }
            Ask::DeletePreset(id) => {
                let name = f.presets.iter().find(|p| p.id == id).map_or(String::new(), |p| p.name.clone());
                match chrome::confirm(ctx, "flow-delete-preset", "Delete preset", &format!("Delete the preset “{name}”? This can’t be undone."), "Delete", "Keep it") {
                    None => keep = Some(Ask::DeletePreset(id)),
                    Some(yes) => {
                        if yes {
                            f.presets.retain(|p| p.id != id);
                            f.store();
                        }
                        keep = Some(Ask::NewFlow);
                    }
                }
            }
            Ask::DiscardPreset => match chrome::confirm(ctx, "flow-discard-preset", "Flow preset", "Discard the changes to this preset?", "Discard", "Keep editing") {
                None => keep = Some(Ask::DiscardPreset),
                Some(true) => f.exit_preset(),
                Some(false) => {}
            },
            Ask::NamePreset(mut s) => match text_prompt(ctx, "flow-name-preset", "Name this preset", None, &mut s, "Save", &mut f.ask_fresh) {
                None => keep = Some(Ask::NamePreset(s)),
                Some(true) if !s.trim().is_empty() => {
                    if let Some((_, o)) = &mut f.preset {
                        o.name = Some(s.trim().to_string());
                    }
                    f.save_preset(win);
                }
                Some(_) => {}
            },
            Ask::JoinCode(mut s) => match text_prompt(ctx, "flow-join", "Join a shared flow", Some("Paste the share code they sent you."), &mut s, "Join", &mut f.ask_fresh) {
                None => keep = Some(Ask::JoinCode(s)),
                Some(true) if !s.trim().is_empty() => {
                    if ops::decode_code(&s).is_some() {
                        f.settle(win, Then::Join(s.trim().to_string()), &st);
                    } else {
                        f.say("That isn’t a flow share code.");
                    }
                }
                Some(_) => {}
            },
            Ask::Share if !self.settings.pairing_enabled => f.say("Turn on Enable collaboration in Settings → Collaboration first."),
            Ask::Share => match chrome::confirm(ctx, "flow-share", "Share flow", "Share this flow? Anyone you give the code to can edit it with you. It is encrypted, so the relay can’t read it.", "Share", "Cancel") {
                None => keep = Some(Ask::Share),
                Some(true) => {
                    f.commit(win);
                    let relay = self.relay(None);
                    if let Some(o) = &self.flows.flow {
                        self.flows.session = Session::host(relay, &o.doc, ctx);
                    }
                }
                Some(false) => {}
            },
            Ask::StopSharing => match chrome::confirm(ctx, "flow-stop-sharing", "Share flow", "Stop sharing for everyone? Nobody can join again, and your copy stays here.", "Stop sharing", "Cancel") {
                None => keep = Some(Ask::StopSharing),
                Some(true) => {
                    if let Some(s) = &f.session {
                        s.close();
                    }
                    f.leave_sharing();
                }
                Some(false) => {}
            },
        }
        if let (Some(a), None) = (keep, &self.flows.ask) {
            self.flows.ask = Some((win, a));
        }
    }

    /// While a preset is being made: what's going on, Cancel and Save.
    fn preset_bar(&mut self, ctx: &egui::Context, win: u64, tk: &Tokens) {
        if !self.flows.editing_preset(win) {
            return;
        }
        let text = match self.flows.open(win).and_then(|o| o.name.clone()) {
            Some(n) => format!("You’re editing the preset “{n}”"),
            None => "You’re making a flow preset".into(),
        };
        let (mut save, mut cancel) = (false, false);
        let scr = ctx.screen_rect();
        egui::Area::new(egui::Id::new("flow-preset-bar")).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(pos2(scr.center().x, scr.max.y - 28.8 - 64.0)).show(ctx, |ui| {
            let shadow = egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(64) };
            egui::Frame::new().fill(tk.bg).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(8).shadow(shadow).inner_margin(egui::Margin { left: 20, right: 12, top: 10, bottom: 10 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.spacing_mut().button_padding = vec2(14.4, 6.4);
                    ui.add(egui::Label::new(RichText::new(text).size(15.2).color(tk.text)).wrap_mode(egui::TextWrapMode::Extend));
                    ui.add_space(8.0);
                    cancel = ui.add(egui::Button::new(RichText::new("Cancel").size(13.6).color(tk.text_muted)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(6)).clicked();
                    save = ui.add(egui::Button::new(RichText::new("Save preset").size(13.6).color(Color32::WHITE)).fill(tk.accent).stroke(Stroke::new(1.0_f32, tk.accent)).corner_radius(6)).clicked();
                });
            });
        });
        if save {
            self.flows.save_preset(win);
        } else if cancel {
            self.flows.cancel_preset(win);
        }
    }
}

/// One line of text in a pop-up (`promptForText`): Some(true) = OK.
fn text_prompt(ctx: &egui::Context, id: &str, title: &str, detail: Option<&str>, value: &mut String, ok: &str, fresh: &mut bool) -> Option<bool> {
    let tk = chrome::tokens(ctx);
    chrome::route_dialog(ctx, id, 460.0, |ui| {
        chrome::route_header(ui, title);
        if let Some(d) = detail {
            ui.label(RichText::new(d).size(13.6).color(tk.text_muted));
        }
        let r = ui.add(egui::TextEdit::singleline(value).font(FontId::proportional(15.2)).desired_width(ui.available_width() - 20.0).margin(egui::Margin::symmetric(10, 7)));
        if std::mem::take(fresh) {
            r.request_focus();
            select_all(ui.ctx(), r.id, value);
        }
        chrome::route_buttons(ui, ok, "Cancel")
    })
    .unwrap_or(Some(false))
}
