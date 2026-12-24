//! File → Compare documents… (the desktop app's Home-screen **Compare
//! documents**, `src/editor/doc-diff-ui.ts`): pick two .cmir / .docx files,
//! then a full-window side-by-side text diff with an outline per side, and
//! **Merge into new file…** (conflicts picked per line). Neither file is
//! opened for editing. The diff and merge are `cardmirror_core::doc_diff`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use cardmirror_core::doc_diff::{self, CellType, Choice, Comparison, LineMark, MergeItem, MergePlan, Segment};
use cardmirror_core::{import_docx, parse_native, serialize_native, export_docx, Doc, ExportOptions};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, RichText, Stroke, TextFormat};

/// The reading line sits a third of the way down the table.
const READING_LINE_FRACTION: f32 = 1.0 / 3.0;

pub struct Side {
    pub name: String,
    pub path: PathBuf,
}

/// Read a .docx (sniffed by its `PK` zip header) or .cmir.
pub fn load_doc(path: &std::path::Path) -> Result<Doc, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() >= 2 && bytes[0] == 0x50 && bytes[1] == 0x4B {
        import_docx(&bytes).map(|(d, _)| d).map_err(|e| e.to_string())
    } else {
        parse_native(&bytes).map(|f| f.doc).map_err(|e| e.to_string())
    }
}

struct Entry {
    para: usize,
    level: u8,
    title: String,
    status: Option<LineMark>,
    /// The comparison row this heading's line is on.
    row: Option<usize>,
    has_children: bool,
}

struct Outline {
    entries: Vec<Entry>,
    collapsed: HashSet<usize>,
    /// The entry lit at the reading line.
    current: Option<usize>,
}

impl Outline {
    fn build(doc: &Doc, statuses: &HashMap<usize, LineMark>, row_of_para: &HashMap<usize, usize>) -> Outline {
        let items = doc.outline();
        let entries = items
            .iter()
            .enumerate()
            .map(|(i, o)| Entry {
                para: o.para,
                level: o.level,
                title: if o.title.trim().is_empty() { "(untitled)".into() } else { o.title.clone() },
                status: statuses.get(&o.para).copied(),
                row: row_of_para.get(&o.para).copied(),
                has_children: items.get(i + 1).is_some_and(|n| n.level > o.level),
            })
            .collect();
        Outline { entries, collapsed: HashSet::new(), current: None }
    }

    /// The heading a paragraph sits under (the last at or before it).
    fn heading_of(&self, para: usize) -> Option<usize> {
        let k = self.entries.partition_point(|e| e.para <= para);
        k.checked_sub(1)
    }
}

struct Results {
    a: Side,
    b: Side,
    doc_a: Doc,
    doc_b: Doc,
    cmp: Comparison,
    out_a: Outline,
    out_b: Outline,
    /// Heading paragraph on one side → the matching heading on the other
    /// (both on one row), so folds mirror.
    a_to_b: HashMap<usize, usize>,
    b_to_a: HashMap<usize, usize>,
    max_level: u8,
    /// Row tops for the current width (and the total height).
    layout_width: f32,
    layout_narrow: bool,
    tops: Vec<f32>,
    scroll_to: Option<usize>,
    /// After a jump, keep the clicked heading lit until this time (s).
    hold_until: f64,
    /// The table's last viewport height.
    view_h: f32,
}

struct MergeView {
    plan: MergePlan,
    cmir: bool,
}

#[derive(Default)]
pub struct CompareUi {
    /// The file picker window.
    pub open: bool,
    a: Option<Side>,
    b: Option<Side>,
    results: Option<Box<Results>>,
    merge: Option<MergeView>,
    error: Option<String>,
    /// Two files to show side by side in a window of their own.
    pub window: Option<(PathBuf, PathBuf)>,
}

fn side_of(p: PathBuf) -> Side {
    Side { name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path: p }
}

fn filters(d: rfd::FileDialog) -> rfd::FileDialog {
    d.add_filter("CardMirror or Word documents", &["cmir", "docx"])
        .add_filter("CardMirror native (.cmir)", &["cmir"])
        .add_filter("Microsoft Word (.docx)", &["docx"])
}

struct Colors {
    add_bg: Color32,
    add_word: Color32,
    remove_bg: Color32,
    remove_word: Color32,
    blank_bg: Color32,
    partial: Color32,
    add_fg: Color32,
    remove_fg: Color32,
}

fn colors(dark: bool) -> Colors {
    if dark {
        Colors {
            add_bg: Color32::from_rgb(0x1B, 0x3A, 0x26),
            add_word: Color32::from_rgb(0x2E, 0x6B, 0x40),
            remove_bg: Color32::from_rgb(0x45, 0x1F, 0x22),
            remove_word: Color32::from_rgb(0x80, 0x33, 0x38),
            blank_bg: Color32::from_rgb(0x2A, 0x2B, 0x2E),
            partial: Color32::from_rgb(0xD6, 0xA2, 0x3A),
            add_fg: Color32::from_rgb(0x6F, 0xD0, 0x8C),
            remove_fg: Color32::from_rgb(0xF0, 0x7A, 0x7F),
        }
    } else {
        Colors {
            add_bg: Color32::from_rgb(0xE6, 0xFF, 0xEC),
            add_word: Color32::from_rgb(0xAB, 0xF2, 0xBC),
            remove_bg: Color32::from_rgb(0xFF, 0xEB, 0xE9),
            remove_word: Color32::from_rgb(0xFF, 0xC0, 0xBA),
            blank_bg: Color32::from_rgb(0xF4, 0xF4, 0xF5),
            partial: Color32::from_rgb(0xB0, 0x7A, 0x00),
            add_fg: Color32::from_rgb(0x1A, 0x7F, 0x37),
            remove_fg: Color32::from_rgb(0xCF, 0x22, 0x2E),
        }
    }
}

/// A line's text as a layout job: changed words struck through (left) or
/// underlined (right) on a stronger shade.
fn line_job(text: &str, segments: Option<&[Segment]>, left: bool, width: f32, fg: Color32, c: &Colors) -> LayoutJob {
    let font = FontId::proportional(14.0);
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let plain = TextFormat { font_id: font.clone(), color: fg, ..Default::default() };
    match segments {
        Some(segs) => {
            for s in segs {
                let mut f = plain.clone();
                if s.changed {
                    f.background = if left { c.remove_word } else { c.add_word };
                    if left {
                        f.strikethrough = Stroke::new(1.0_f32, fg);
                    } else {
                        f.underline = Stroke::new(1.0_f32, fg);
                    }
                }
                job.append(&s.text, 0.0, f);
            }
        }
        None => job.append(if text.is_empty() { " " } else { text }, 0.0, plain),
    }
    job
}

impl CompareUi {
    /// Whether the comparison (or merge) owns the window.
    pub fn takeover(&self) -> bool {
        self.results.is_some()
    }

    /// The file picker window.
    pub fn picker(&mut self, ctx: &egui::Context) {
        if !self.open || self.takeover() {
            return;
        }
        let mut open = true;
        let mut run = false;
        // The desktop's picker (`.pmd-doc-diff-dialog`): the whole window, a
        // header bar (title; Cancel and Compare at the right), and the two
        // file rows centered below a line of help.
        let t = crate::chrome::tokens(ctx);
        let rule = if ctx.style().visuals.dark_mode { Color32::from_rgb(0x29, 0x29, 0x29) } else { Color32::from_rgb(0xec, 0xec, 0xec) };
        egui::Area::new(egui::Id::new("compare-picker")).order(egui::Order::Foreground).fixed_pos(ctx.screen_rect().min).show(ctx, |ui| {
            let scr = ctx.screen_rect();
            ui.painter().rect_filled(scr, 0.0, t.bg_soft);
            ui.set_min_size(scr.size());
            ui.set_max_size(scr.size());
            // Header.
            let head = egui::Rect::from_min_size(scr.min, egui::vec2(scr.width(), 54.0));
            let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(egui::vec2(20.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            hui.label(crate::chrome::bold("Compare documents").size(17.6).color(t.text));
            hui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::chrome::primary_button(ui, "Compare", self.a.is_some() && self.b.is_some()).clicked() {
                    run = true;
                }
                if ui.button("Cancel").clicked() {
                    open = false;
                }
            });
            ui.painter().hline(head.x_range(), head.max.y, egui::Stroke::new(1.0_f32, rule));
            // Body, centered.
            let w = 520.0_f32.min(scr.width() - 40.0);
            let body = egui::Rect::from_center_size(scr.center() + egui::vec2(0.0, 10.0), egui::vec2(w.max(200.0) + 300.0, 200.0));
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Center)));
            bui.label(RichText::new("Choose two .cmir or .docx files to see a line-by-line diff of their text, or merge them into one new file. You can select both in one go.").size(13.0).color(t.text_secondary));
            bui.add_space(8.0);
            for first in [true, false] {
                let (r, _) = bui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::hover());
                bui.painter().rect(r, 4.0, t.surface, egui::Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
                let label = if first { "FIRST DOCUMENT" } else { "SECOND DOCUMENT" };
                let spaced: String = label.chars().flat_map(|c| [c, '\u{200A}']).collect();
                let g = bui.painter().layout_no_wrap(spaced, egui::FontId::new(10.5, crate::chrome::bold_family()), t.text_muted);
                let lw = g.size().x;
                bui.painter().galley(egui::pos2(r.min.x + 12.0, r.center().y - g.size().y / 2.0), g, t.text_muted);
                let s = if first { &self.a } else { &self.b };
                let (name, col, italic) = match s {
                    Some(s) => (s.name.clone(), t.text, false),
                    None => ("No file chosen".to_string(), t.text_muted, true),
                };
                let mut rt = RichText::new(name).size(13.0).color(col);
                if italic {
                    rt = rt.italics();
                }
                let mut row = bui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(r.min.x + 12.0 + lw + 10.0, r.min.y), egui::pos2(r.max.x - 6.0, r.max.y))).layout(egui::Layout::left_to_right(egui::Align::Center)));
                row.label(rt);
                row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Choose\u{2026}").clicked() {
                        if let Some(mut picks) = filters(rfd::FileDialog::new()).pick_files() {
                            if picks.len() >= 2 {
                                self.b = Some(side_of(picks.remove(1)));
                                self.a = Some(side_of(picks.remove(0)));
                            } else if let Some(p) = picks.pop() {
                                *(if first { &mut self.a } else { &mut self.b }) = Some(side_of(p));
                            }
                        }
                    }
                });
                bui.add_space(6.0);
            }
            if let Some(e) = &self.error {
                bui.colored_label(Color32::from_rgb(0xCF, 0x22, 0x2E), e);
            }
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        if run {
            self.run_compare();
        }
        if !open {
            self.open = false;
        }
    }

    /// Compare two files straight away (skipping the picker).
    pub fn compare_paths(&mut self, a: PathBuf, b: PathBuf) {
        self.a = Some(side_of(a));
        self.b = Some(side_of(b));
        self.run_compare();
        if self.window.is_none() {
            self.open = true;
        }
    }

    /// Show the two picked files side by side, once both can be read.
    fn run_compare(&mut self) {
        if self.load().is_some() {
            self.window = self.a.take().zip(self.b.take()).map(|(a, b)| (a.path, b.path));
            self.open = false;
        }
    }

    fn load(&mut self) -> Option<(Doc, Doc)> {
        let (Some(a), Some(b)) = (&self.a, &self.b) else { return None };
        let load = |s: &Side| load_doc(&s.path).map_err(|e| format!("Couldn't compare these documents: {}: {e}", s.name));
        let (doc_a, doc_b) = match (load(a), load(b)) {
            (Ok(x), Ok(y)) => (x, y),
            (Err(e), _) | (_, Err(e)) => {
                self.error = Some(e);
                return None;
            }
        };
        self.error = None;
        Some((doc_a, doc_b))
    }

    /// Compare two documents already in hand (e.g. the file on disk and the
    /// window's version, unsaved edits included).
    pub fn compare_docs(&mut self, a: (String, PathBuf, Doc), b: (String, PathBuf, Doc)) {
        self.show(Side { name: a.0, path: a.1 }, Side { name: b.0, path: b.1 }, a.2, b.2);
    }

    fn show(&mut self, a: Side, b: Side, doc_a: Doc, doc_b: Doc) {
        let cmp = doc_diff::compare(&doc_a, &doc_b);
        let mut marks_a = HashMap::new();
        let mut marks_b = HashMap::new();
        let mut row_a = HashMap::new();
        let mut row_b = HashMap::new();
        for (r, row) in cmp.rows.iter().enumerate() {
            if let (Some(l), Some(m)) = (row.left.line, doc_diff::cell_mark(&row.left)) {
                if let Some(p) = cmp.lines_a[l].para {
                    marks_a.insert(p, m);
                    row_a.entry(p).or_insert(r);
                }
            }
            if let (Some(l), Some(m)) = (row.right.line, doc_diff::cell_mark(&row.right)) {
                if let Some(p) = cmp.lines_b[l].para {
                    marks_b.insert(p, m);
                    row_b.entry(p).or_insert(r);
                }
            }
        }
        let out_a = Outline::build(&doc_a, &doc_diff::outline_statuses(&doc_a, &marks_a), &row_a);
        let out_b = Outline::build(&doc_b, &doc_diff::outline_statuses(&doc_b, &marks_b), &row_b);
        let mut a_to_b = HashMap::new();
        let mut b_to_a = HashMap::new();
        let heads_b: HashMap<usize, usize> = out_b.entries.iter().filter_map(|e| e.row.map(|r| (r, e.para))).collect();
        for e in &out_a.entries {
            if let Some(&pb) = e.row.and_then(|r| heads_b.get(&r)) {
                a_to_b.insert(e.para, pb);
                b_to_a.insert(pb, e.para);
            }
        }
        self.results = Some(Box::new(Results {
            a,
            b,
            doc_a,
            doc_b,
            cmp,
            out_a,
            out_b,
            a_to_b,
            b_to_a,
            max_level: 4,
            layout_width: -1.0,
            layout_narrow: false,
            tops: Vec::new(),
            scroll_to: None,
            hold_until: 0.0,
            view_h: 600.0,
        }));
        self.merge = None;
        self.open = false;
    }

    fn close(&mut self) {
        self.results = None;
        self.merge = None;
    }

    /// The full-window comparison (or merge). Returns nothing; Close / Esc
    /// hand the window back.
    pub fn show_takeover(&mut self, ctx: &egui::Context, export_font: &str, app_version: &str) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.merge.is_some() {
                self.merge = None;
            } else {
                self.close();
                return;
            }
        }
        if self.merge.is_some() {
            self.merge_view(ctx, export_font, app_version);
        } else {
            self.results_view(ctx);
        }
    }

    fn results_view(&mut self, ctx: &egui::Context) {
        let dark = ctx.style().visuals.dark_mode;
        let c = colors(dark);
        let mut action = None;
        {
            let r = self.results.as_mut().unwrap();
            let s = r.cmp.summary;
            egui::TopBottomPanel::top("cmp_top").show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(c.remove_fg, "−");
                            ui.label(&r.a.name).on_hover_text(r.a.path.display().to_string());
                        });
                        ui.horizontal(|ui| {
                            ui.colored_label(c.add_fg, "+");
                            ui.label(&r.b.name).on_hover_text(r.b.path.display().to_string());
                        });
                    });
                    ui.separator();
                    if s.added == 0 && s.removed == 0 {
                        ui.label(if s.unchanged == 0 { "Both documents are empty." } else { "No differences." });
                    } else {
                        ui.colored_label(c.add_fg, format!("+{}", s.added));
                        ui.colored_label(c.remove_fg, format!("−{}", s.removed));
                        ui.label(if s.added + s.removed == 1 { "line changed" } else { "lines changed" });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").on_hover_text("Esc").clicked() {
                            action = Some(0);
                        }
                        if ui.button("Merge into new file…").clicked() {
                            action = Some(1);
                        }
                        if ui.button("Compare different files").clicked() {
                            action = Some(2);
                        }
                    });
                });
                ui.add_space(4.0);
            });
            let mut level = r.max_level;
            let mut jump: Option<usize> = None;
            let mut fold: Option<(bool, usize, bool)> = None;
            // Below 900 px the outlines go and each row stacks left above right (as the desktop's media query does).
            let narrow = ctx.screen_rect().width() < 900.0;
            for left in [true, false].into_iter().filter(|_| !narrow) {
                let (side, out) = if left { (&r.a, &mut r.out_a) } else { (&r.b, &mut r.out_b) };
                let panel = if left { egui::SidePanel::left("cmp_out_a") } else { egui::SidePanel::right("cmp_out_b") };
                panel.default_width(240.0).resizable(true).show(ctx, |ui| {
                    ui.label(RichText::new(&side.name).strong()).on_hover_text(side.path.display().to_string());
                    ui.horizontal(|ui| {
                        if left {
                            ui.colored_label(c.remove_fg, "Removed");
                        } else {
                            ui.colored_label(c.add_fg, "Added");
                        }
                        ui.colored_label(c.partial, "Partly changed");
                    });
                    ui.horizontal(|ui| {
                        for (l, name) in [(1u8, "Pocket"), (2, "Hat"), (3, "Block"), (4, "Tag")] {
                            if ui.selectable_label(level == l, name).clicked() {
                                level = l;
                            }
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt(("cmp_outline", left)).auto_shrink([false, false]).show(ui, |ui| {
                        let mut hide_below: Option<u8> = None;
                        for (k, e) in out.entries.iter().enumerate() {
                            if let Some(h) = hide_below {
                                if e.level > h {
                                    continue;
                                }
                                hide_below = None;
                            }
                            if e.level > level {
                                continue;
                            }
                            let collapsed = out.collapsed.contains(&e.para);
                            if collapsed {
                                hide_below = Some(e.level);
                            }
                            ui.horizontal(|ui| {
                                ui.add_space((e.level.saturating_sub(1)) as f32 * 12.0);
                                if e.has_children && e.level < level {
                                    if ui.small_button(if collapsed { "⏵" } else { "⏷" }).clicked() {
                                        fold = Some((left, e.para, !collapsed));
                                    }
                                } else {
                                    ui.add_space(18.0);
                                }
                                let mut text = RichText::new(&e.title);
                                text = match e.status {
                                    Some(LineMark::Add) => text.color(c.add_fg),
                                    Some(LineMark::Remove) => text.color(c.remove_fg),
                                    Some(LineMark::Partial) => text.color(c.partial),
                                    _ => text,
                                };
                                if e.level <= 3 {
                                    text = text.strong();
                                }
                                let resp = ui.add_enabled(e.row.is_some(), egui::Button::selectable(out.current == Some(k), text).truncate());
                                if resp.clicked() {
                                    jump = e.row;
                                }
                                if e.row.is_none() {
                                    resp.on_disabled_hover_text("No matching line to jump to");
                                }
                            });
                        }
                    });
                });
            }
            r.max_level = level;
            if let Some((left, para, collapsed)) = fold {
                let (mine, theirs, map) = if left { (&mut r.out_a, &mut r.out_b, &r.a_to_b) } else { (&mut r.out_b, &mut r.out_a, &r.b_to_a) };
                for (o, p) in [(mine, Some(para)), (theirs, map.get(&para).copied())] {
                    if let Some(p) = p {
                        if collapsed {
                            o.collapsed.insert(p);
                        } else {
                            o.collapsed.remove(&p);
                        }
                    }
                }
            }
            if let Some(row) = jump {
                r.scroll_to = Some(row);
                r.hold_until = ctx.input(|i| i.time) + 0.4;
                Self::light_row(r, row);
            }
            egui::CentralPanel::default().show(ctx, |ui| {
                let narrow = ui.ctx().screen_rect().width() < 900.0;
                Self::table(ui, r, &c, narrow)
            });
        }
        match action {
            Some(0) => self.close(),
            Some(1) => {
                let r = self.results.as_ref().unwrap();
                self.merge = Some(MergeView { plan: doc_diff::plan_merge(&r.doc_a, &r.doc_b), cmir: false });
            }
            Some(2) => {
                self.close();
                self.open = true;
            }
            _ => {}
        }
    }

    /// Light both outlines' headings for the lines at (or above) `row`.
    fn light_row(r: &mut Results, row: usize) {
        let rows = &r.cmp.rows;
        for left in [true, false] {
            let mut para = None;
            for k in (0..=row.min(rows.len().saturating_sub(1))).rev() {
                let cell = if left { &rows[k].left } else { &rows[k].right };
                let lines = if left { &r.cmp.lines_a } else { &r.cmp.lines_b };
                if let Some(p) = cell.line.and_then(|l| lines[l].para) {
                    para = Some(p);
                    break;
                }
            }
            let out = if left { &mut r.out_a } else { &mut r.out_b };
            if let Some(p) = para {
                out.current = out.heading_of(p);
            }
        }
    }

    fn table(ui: &mut egui::Ui, r: &mut Results, c: &Colors, narrow: bool) {
        let rows = &r.cmp.rows;
        if rows.is_empty() {
            ui.label("Neither document has any readable text.");
            return;
        }
        let gap = 8.0;
        let pad = 4.0;
        let full = ui.available_width();
        let col = if narrow { full.max(80.0) } else { ((full - gap) / 2.0).max(80.0) };
        let text_w = col - 2.0 * pad;
        let fg = ui.visuals().text_color();
        let fctx = ui.ctx().clone();
        let job_for = |cell: &doc_diff::Cell, left: bool| -> Arc<egui::Galley> {
            let job = line_job(&cell.text, cell.segments.as_deref(), left, text_w, fg, c);
            fctx.fonts(|f| f.layout_job(job))
        };
        if (r.layout_width - full).abs() > 0.5 || r.layout_narrow != narrow || r.tops.len() != rows.len() + 1 {
            let mut tops = Vec::with_capacity(rows.len() + 1);
            let mut y = 0.0;
            for row in rows.iter() {
                tops.push(y);
                let (hl, hr) = (job_for(&row.left, true).size().y, job_for(&row.right, false).size().y);
                // Narrow: the two cells stack, each with its own padding.
                y += if narrow { hl + hr + 4.0 * pad } else { hl.max(hr) + 2.0 * pad };
            }
            tops.push(y);
            r.tops = tops;
            r.layout_width = full;
            r.layout_narrow = narrow;
        }
        let total = *r.tops.last().unwrap();
        let mut area = egui::ScrollArea::vertical().id_salt("cmp_table").auto_shrink([false, false]);
        if let Some(row) = r.scroll_to.take() {
            // Put the row on the reading line.
            area = area.vertical_scroll_offset((r.tops[row] - r.view_h * READING_LINE_FRACTION + 1.0).max(0.0));
        }
        let mut reading_row = None;
        area.show_viewport(ui, |ui, vp| {
            ui.set_min_height(total);
            let origin = ui.min_rect().min;
            let first = r.tops.partition_point(|&t| t <= vp.min.y).saturating_sub(1);
            let painter = ui.painter().clone();
            let mut k = first;
            while k < rows.len() && r.tops[k] < vp.max.y {
                let row = &rows[k];
                let y0 = origin.y + r.tops[k];
                let h = r.tops[k + 1] - r.tops[k];
                let mut stacked_y = y0;
                for (left, cell) in [(true, &row.left), (false, &row.right)] {
                    let x0 = origin.x + if left || narrow { 0.0 } else { col + gap };
                    let (cy, ch) = if narrow {
                        let own = job_for(cell, left).size().y + 2.0 * pad;
                        let y = stacked_y;
                        stacked_y += own;
                        (y, own)
                    } else {
                        (y0, h)
                    };
                    let rect = egui::Rect::from_min_size(egui::pos2(x0, cy), egui::vec2(col, ch));
                    let bg = match cell.ty {
                        CellType::Add => Some(c.add_bg),
                        CellType::Remove => Some(c.remove_bg),
                        CellType::Blank => Some(c.blank_bg),
                        CellType::Equal => None,
                    };
                    if let Some(bg) = bg {
                        painter.rect_filled(rect, 0.0, bg);
                    }
                    if cell.ty != CellType::Blank {
                        let g = job_for(cell, left);
                        painter.galley(egui::pos2(x0 + pad, cy + pad), g, fg);
                    }
                }
                k += 1;
            }
            // The reading line eases down from the top like the editor outline's.
            let h = vp.height();
            r.view_h = h;
            let line = vp.min.y + (h * READING_LINE_FRACTION).min(vp.min.y);
            reading_row = Some(r.tops.partition_point(|&t| t <= line).saturating_sub(1).min(rows.len() - 1));
        });
        if ui.input(|i| i.time) < r.hold_until {
            ui.ctx().request_repaint();
        } else if let Some(row) = reading_row {
            Self::light_row(r, row);
        }
    }

    fn merge_view(&mut self, ctx: &egui::Context, export_font: &str, app_version: &str) {
        let c = colors(ctx.style().visuals.dark_mode);
        let mut back = false;
        let mut save = false;
        let r = self.results.as_ref().unwrap();
        let m = self.merge.as_mut().unwrap();
        let (an, bn) = (r.a.name.clone(), r.b.name.clone());
        egui::TopBottomPanel::top("merge_top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Merge into new file");
                    let p = &m.plan;
                    let pl = |n: usize| if n == 1 { "" } else { "s" };
                    ui.label(format!(
                        "{an} + {bn}: {} line{} only in the first and {} only in the second are kept; {} conflict{}.",
                        p.only_a,
                        pl(p.only_a),
                        p.only_b,
                        p.conflicts,
                        pl(p.conflicts)
                    ));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save = ui.button("Save merged file…").clicked();
                    egui::ComboBox::from_id_salt("merge_format")
                        .selected_text(if m.cmir { "CardMirror (.cmir)" } else { "Word (.docx)" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut m.cmir, false, "Word (.docx)");
                            ui.selectable_value(&mut m.cmir, true, "CardMirror (.cmir)");
                        });
                    back = ui.button("Back").clicked();
                });
            });
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label(if m.plan.conflicts == 0 {
                "The two documents don’t conflict anywhere. Saving combines them into a new file."
            } else {
                "These lines were edited differently in each document. Pick which version goes in the merged file; everything else is combined automatically."
            });
            ui.add_space(6.0);
            let fg = ui.visuals().text_color();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let w = ui.available_width() - 24.0;
                for (k, item) in m.plan.items.iter_mut().enumerate() {
                    let MergeItem::Conflict { a, b, choice } = item else { continue };
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(w);
                        let (l, rt) = doc_diff::word_diff(&a.text, &b.text);
                        for (name, segs, left) in [(&an, l, true), (&bn, rt, false)] {
                            ui.label(RichText::new(name.as_str()).small().strong());
                            let job = line_job("", Some(&segs), left, w - 8.0, fg, &c);
                            ui.label(job);
                        }
                        ui.horizontal(|ui| {
                            ui.push_id(k, |ui| {
                                ui.radio_value(choice, Choice::A, "Keep first");
                                ui.radio_value(choice, Choice::B, "Keep second");
                                ui.radio_value(choice, Choice::Both, "Keep both");
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            });
        });
        if back {
            self.merge = None;
            return;
        }
        if save {
            let merged = doc_diff::build_merged(&m.plan, &r.doc_a, &r.doc_b);
            let (name, ext, label) = if m.cmir { ("Merged.cmir", "cmir", "CardMirror document") } else { ("Merged.docx", "docx", "Word document") };
            if let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter(label, &[ext]).save_file() {
                let bytes = if m.cmir {
                    serialize_native(&merged, app_version)
                } else {
                    export_docx(&merged, &ExportOptions { default_font: export_font.to_string() })
                };
                match std::fs::write(&path, bytes) {
                    Ok(()) => self.close(),
                    Err(e) => self.error = Some(format!("Couldn't save the merged file: {e}")),
                }
            }
        }
    }

    /// An error from the merge save, shown once over the comparison.
    pub fn error_window(&mut self, ctx: &egui::Context) {
        if !self.takeover() {
            return;
        }
        let Some(e) = self.error.clone() else { return };
        let (ok, open) = crate::dlg::bulk(ctx, "merge-error", "Merge", 440.0, |ui| {
            crate::dlg::text(ui, &e);
            crate::dlg::footer(ui, |ui| crate::dlg::primary(ui, "OK", true, false).clicked())
        });
        let open = open && !ok;
        if !open {
            self.error = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cardmirror_core::{Kind, Marks, Para, Run};

    fn doc(lines: &[(Kind, &str)]) -> Doc {
        Doc::new(lines.iter().map(|(k, t)| Para::new(*k, vec![Run::new(*t, Marks::default())])).collect())
    }

    fn write(name: &str, d: &Doc) -> PathBuf {
        let p = std::env::temp_dir().join(format!("cm-cmp-{}-{name}", std::process::id()));
        let bytes = if name.ends_with(".cmir") { serialize_native(d, "test") } else { export_docx(d, &ExportOptions::default()) };
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn compares_a_docx_with_a_cmir_and_links_outlines() {
        let a = write("a.docx", &doc(&[(Kind::Block, "Block"), (Kind::Tag, "Same tag"), (Kind::Normal, "the quick brown fox"), (Kind::Tag, "Gone")]));
        let b = write("b.cmir", &doc(&[(Kind::Block, "Block"), (Kind::Tag, "Same tag"), (Kind::Normal, "the slow brown fox")]));
        let mut ui = CompareUi { a: Some(side_of(a.clone())), b: Some(side_of(b.clone())), ..Default::default() };
        let (x, y) = ui.load().expect("both open");
        ui.compare_docs(("a".into(), a.clone(), x), ("b".into(), b.clone(), y));
        let r = ui.results.as_ref().unwrap();
        assert_eq!((r.cmp.summary.added, r.cmp.summary.removed), (1, 3));
        // The block heading pairs across, and its section is partly changed.
        assert_eq!(r.a_to_b.get(&0), Some(&0));
        assert_eq!(r.out_a.entries[0].status, Some(LineMark::Partial));
        assert_eq!(r.out_a.entries[2].status, Some(LineMark::Remove));
        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
    }

    #[test]
    fn a_broken_file_reports_instead_of_comparing() {
        let a = std::env::temp_dir().join(format!("cm-cmp-{}-bad.docx", std::process::id()));
        std::fs::write(&a, b"PK nope").unwrap();
        let mut ui = CompareUi { a: Some(side_of(a.clone())), b: Some(side_of(a.clone())), ..Default::default() };
        ui.run_compare();
        assert!(ui.window.is_none());
        assert!(ui.error.as_deref().unwrap().starts_with("Couldn't compare these documents"));
        let _ = std::fs::remove_file(a);
    }
}
