//! The document's Find and Replace bar (`find-replace-ui.ts`): a box at the
//! top right, over the document, with its list of matches under it. The flow's
//! Find is drawn with the same pieces.

use cardmirror_core::find::{snippet, Query, CAP};
use cardmirror_core::Pos;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind};

use super::App;
use crate::chrome::{self, Tokens};
use crate::editor::find::{category, CATEGORIES};

/// The longest selection that fills the box when the bar opens.
const SEED_MAX: usize = 200;
/// Rows in the results list.
const ROWS: usize = 500;

#[derive(Default)]
pub(super) struct FindBar {
    /// The document it is open for.
    on: Option<egui::Id>,
    text: String,
    with: String,
    replace: bool,
    case: bool,
    word: bool,
    /// Search within selection, and what was selected.
    scoped: bool,
    picked: Option<(Pos, Pos)>,
    focus: bool,
    /// When to search for what has been typed.
    due: Option<f64>,
    /// The matches changed place in the list: show the current one.
    follow: bool,
}

/// What a selection means to a bar opened over it: something to look for, or
/// a place to look in.
enum Picked {
    Nothing,
    Term(String),
    Region,
}

fn classify(text: &str) -> Picked {
    let t = text.trim_matches('\n');
    if t.trim().is_empty() {
        Picked::Nothing
    } else if t.contains('\n') || t.chars().count() > SEED_MAX {
        Picked::Region
    } else {
        Picked::Term(t.to_string())
    }
}

impl FindBar {
    pub(super) fn open_for(&self, id: egui::Id) -> bool {
        self.on == Some(id)
    }
}

impl App {
    /// `openFind`, `openFindReplace` and `openFindByProximity`.
    pub(super) fn open_find(&mut self, id: &str) {
        let e = &mut self.tabs[self.active].editor;
        let f = &mut self.find;
        let fresh = !f.open_for(e.id);
        let on_match = !fresh && e.on_match();
        let picked = classify(&e.picked_text());
        if !on_match {
            f.picked = (!matches!(picked, Picked::Nothing) && e.cell_at_caret().is_none()).then(|| (e.sel.from(), e.sel.to()));
        }
        if fresh {
            f.scoped = matches!(picked, Picked::Region) && f.picked.is_some();
        }
        match picked {
            Picked::Term(t) if !on_match => f.text = t,
            _ if fresh => f.text = if self.settings.prefs.find_remember { self.settings.prefs.find_last.clone() } else { String::new() },
            _ => {}
        }
        f.on = Some(e.id);
        f.replace = id == "openFindReplace";
        f.focus = true;
        e.find_from_here(id == "openFindByProximity");
        self.scope_find();
    }

    /// Set the scope from its button, then search.
    fn scope_find(&mut self) {
        let e = &mut self.tabs[self.active].editor;
        let f = &mut self.find;
        if f.scoped && f.picked.is_none() && !e.on_match() && !matches!(classify(&e.picked_text()), Picked::Nothing) {
            f.picked = Some((e.sel.from(), e.sel.to()));
        }
        // Nothing to look in: the button goes back.
        f.scoped &= f.picked.is_some();
        e.find.scope = f.picked.filter(|_| f.scoped);
        self.run_find();
    }

    fn run_find(&mut self) {
        let f = &mut self.find;
        f.due = None;
        f.follow = true;
        self.tabs[self.active].editor.search(Query { text: f.text.clone(), case: f.case, word: f.word });
    }

    /// `refocus`: the document takes the keyboard back.
    pub(super) fn close_find(&mut self, refocus: bool) {
        let Some(on) = self.find.on.take() else { return };
        if self.settings.prefs.find_remember && !self.find.text.is_empty() {
            self.settings.prefs.find_last = self.find.text.clone();
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.editor.id == on) {
            t.editor.close_find();
            t.editor.request_focus |= refocus;
        }
    }

    /// `top`: the bottom of the toolbar.
    pub(super) fn find_bar(&mut self, ctx: &egui::Context, top: f32) {
        let id = self.tabs[self.active].editor.id;
        if self.find.on.is_some() && !self.find.open_for(id) {
            // Another document was picked.
            self.close_find(false);
        }
        if self.find.on.is_none() {
            return;
        }
        let tk = chrome::tokens(ctx);
        let now = ctx.input(|i| i.time);
        if self.find.due.is_some_and(|d| d <= now) {
            self.run_find();
        }
        self.tabs[self.active].editor.refresh_find();
        let locked = self.tabs[self.active].editor.locked();
        let mut listing = self.settings.prefs.find_results;
        let e = &self.tabs[self.active].editor.find;
        let (n, current, asked, flat) = (e.matches.len(), e.current, !e.query.text.is_empty(), e.flat);
        let f = &mut self.find;
        let mut act = None;
        let screen = ctx.screen_rect();
        let shown = egui::Area::new(egui::Id::new(("find-bar", self.win_id))).order(egui::Order::Middle).pivot(egui::Align2::RIGHT_TOP).fixed_pos(pos2(screen.max.x - 16.0, top + 8.0)).show(ctx, |ui| {
            bar_frame(&tk).inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(5.6, 5.6);
                ui.set_max_width(screen.width() - 48.0);
                ui.horizontal(|ui| {
                    let r = text_box(ui, &tk, &mut f.text, "Find", 149.8);
                    if std::mem::take(&mut f.focus) {
                        r.request_focus();
                        chrome::select_all(ui.ctx(), r.id, &f.text);
                    }
                    if r.changed() {
                        // The shorter it is, the more it finds, so the longer the wait.
                        let wait = [0.0, 0.4, 0.25, 0.15].get(f.text.chars().count()).copied().unwrap_or(0.06);
                        f.due = Some(now + wait);
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
                        if wait == 0.0 {
                            act = Some(Act::Search);
                        }
                    }
                    if r.has_focus() || r.lost_focus() {
                        let (enter, shift, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
                        if esc {
                            act = Some(Act::Close);
                        } else if enter {
                            act = Some(if f.due.is_some() { Act::Search } else { Act::Step(shift) });
                            r.request_focus();
                        }
                        if ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, Key::L)) {
                            f.scoped = !f.scoped;
                            act = Some(Act::Scope);
                        }
                    }
                    if toggle(ui, &tk, &mut f.case, "Aa", "Match case") | toggle(ui, &tk, &mut f.word, "W", "Whole word") {
                        act = Some(Act::Search);
                    }
                    if toggle(ui, &tk, &mut f.scoped, "⌖", "Search within selection only (Alt+L while the bar is open)") {
                        act = Some(Act::Scope);
                    }
                    let (label, tip) = if flat {
                        ("uncategorized", "Matches in document order from the cursor (wrapping), categories ignored")
                    } else {
                        ("categorized", "Matches grouped by category, each in document order from the cursor (wrapping). Configure category order in Settings.")
                    };
                    let g = ui.painter().layout_no_wrap(label.into(), FontId::proportional(12.0), tk.text_muted);
                    let (at, r) = ui.allocate_exact_size(g.size() + vec2(14.8, 5.0), Sense::hover());
                    ui.painter().rect(at, 10.0, tk.bg_soft, Stroke::new(1.0_f32, tk.border_soft), StrokeKind::Inside);
                    ui.painter().galley(at.center() - g.size() / 2.0, g, tk.text_muted);
                    r.on_hover_text(tip);
                    let count = match (n, asked) {
                        (0, true) => "No matches".to_string(),
                        (0, false) => "0 of 0".into(),
                        _ => format!("{} of {}", current + 1, total(n)),
                    };
                    let g = ui.painter().layout_no_wrap(count, FontId::new(13.6, egui::FontFamily::Name(crate::fonts::UI_DIGITS.into())), tk.text_muted);
                    let (at, _) = ui.allocate_exact_size(vec2(g.size().x.max(54.4), 21.0), Sense::hover());
                    ui.painter().galley(pos2(at.max.x - g.size().x, at.center().y - g.size().y / 2.0), g, tk.text_muted);
                    if icon(ui, &tk, "chevron-left", "Previous match", false, n > 0) {
                        act = Some(Act::Step(true));
                    }
                    if icon(ui, &tk, "chevron-right", "Next match", false, n > 0) {
                        act = Some(Act::Step(false));
                    }
                    if icon(ui, &tk, if listing { "chevron-up" } else { "chevron-down" }, if listing { "Hide matches in context" } else { "Show matches in context" }, listing, true) {
                        listing = !listing;
                        f.follow = true;
                    }
                    if icon(ui, &tk, "close", "Close find", false, true) {
                        act = Some(Act::Close);
                    }
                });
                if f.replace {
                    let w = ui.min_rect().width();
                    let font = FontId::proportional(13.6);
                    let buttons: f32 = ["Replace", "Replace All"].iter().map(|t| ui.painter().layout_no_wrap(t.to_string(), font.clone(), tk.text).size().x + 18.0 + 5.6).sum();
                    ui.horizontal(|ui| {
                        let r = text_box(ui, &tk, &mut f.with, "Replace", w - buttons - 14.0);
                        if r.has_focus() || r.lost_focus() {
                            let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                            if esc {
                                act = Some(Act::Close);
                            } else if enter {
                                act = Some(Act::Replace);
                                r.request_focus();
                            }
                        }
                        ui.spacing_mut().button_padding = vec2(8.0, 3.2);
                        for (label, tip, a) in [("Replace", "Replace current match", Act::Replace), ("Replace All", "Replace every match", Act::ReplaceAll)] {
                            let b = egui::Button::new(RichText::new(label).size(13.6).color(tk.text)).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(3);
                            if crate::chrome::fill_btn(ui, n > 0 && !locked, b, tk.bg).on_hover_text(tip).clicked() {
                                act = Some(a);
                            }
                        }
                    });
                }
            });
        });
        if listing {
            let doc = &self.tabs[self.active].editor.doc;
            let matches = &self.tabs[self.active].editor.find.matches;
            let follow = std::mem::take(&mut f.follow);
            let picked = results(ctx, &tk, egui::Id::new(("find-list", self.win_id)), shown.response.rect, n.min(ROWS), current, follow, |i| {
                let m = &matches[i];
                (CATEGORIES[category(doc, m).0].1.to_uppercase(), chip_colors(category(doc, m).0, ctx.style().visuals.dark_mode, chrome::color_vision()), snippet(doc, m))
            }, match n {
                0 if asked => Some("No matches.".into()),
                0 => Some("Type to search.".into()),
                _ if n > ROWS => Some(format!("Showing first {ROWS} of {} — refine to narrow.", total(n))),
                _ => None,
            });
            if let Some(i) = picked {
                act = Some(Act::Go(i));
            }
        }
        self.settings.prefs.find_results = listing;
        if matches!(act, Some(Act::Replace | Act::ReplaceAll | Act::Step(_))) {
            self.find.follow = true;
            // What was typed last hasn't been looked for yet.
            if self.find.due.is_some() {
                self.run_find();
            }
        }
        let e = &mut self.tabs[self.active].editor;
        match act {
            None => {}
            Some(Act::Search) => self.run_find(),
            Some(Act::Scope) => self.scope_find(),
            Some(Act::Step(back)) => e.find_step(back),
            Some(Act::Go(i)) => e.find_go(i),
            Some(Act::Replace) => e.replace_current(&self.find.with),
            Some(Act::ReplaceAll) => {
                let done = e.replace_all(&self.find.with);
                // One pass takes only so many.
                if done >= CAP {
                    let left = e.find.matches.len();
                    let msg = if left > 0 { format!("Replaced {done} matches; {} remain — run Replace All again.", total(left)) } else { format!("Replaced {done} matches.") };
                    self.say(msg, ctx);
                }
            }
            Some(Act::Close) => self.close_find(true),
        }
        if act.is_some() {
            ctx.request_repaint();
        }
    }
}

#[derive(Clone, Copy)]
enum Act {
    Search,
    Scope,
    Step(bool),
    Go(usize),
    Replace,
    ReplaceAll,
    Close,
}

fn total(n: usize) -> String {
    if n >= CAP { format!("{CAP}+") } else { n.to_string() }
}

/// `--pmd-c-cat-*`: a category's chip, as background and text.
pub(super) fn chip_colors(kind: usize, dark: bool, color_vision: bool) -> (Color32, Color32) {
    let (bg, a, fg): (u32, u8, u32) = match (kind, dark, color_vision) {
        (0, false, false) => (0x2867d8, 31, 0x1d4ed8),
        (0, true, false) => (0x6b8fee, 56, 0xa3c0ff),
        (0, false, true) => (0x0072b2, 31, 0x005a8e),
        (0, true, true) => (0x56b4e9, 56, 0x9bd1f2),
        (1, false, false) => (0xd68e24, 46, 0x8a5a14),
        (1, true, false) => (0xf59e0b, 56, 0xf5c66b),
        (1, false, true) => (0xe69f00, 46, 0x8f6400),
        (1, true, true) => (0xe69f00, 56, 0xf0bc5e),
        (2, false, _) => (0x1f3864, 36, 0x1f3864),
        (2, true, _) => (0x8aa9d1, 56, 0x8aa9d1),
        (3, false, false) => (0x385623, 41, 0x385623),
        (3, true, false) => (0x8fb377, 56, 0x8fb377),
        (3, false, true) => (0x009e73, 41, 0x00775a),
        (3, true, true) => (0x009e73, 64, 0x66d2b3),
        (4, false, false) => (0x785028, 38, 0x6e4a18),
        (4, true, false) => (0xa06e3c, 56, 0xd9b389),
        (4, false, true) => (0xcc79a7, 41, 0x96426d),
        (4, true, true) => (0xcc79a7, 64, 0xe3a7c7),
        (_, false, _) => (0xf7f7f8, 255, 0x666666),
        (_, true, _) => (0x222222, 255, 0xa0a0a0),
    };
    let c = |v: u32, a: u8| Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, a);
    let name = CATEGORIES[kind.min(5)].0;
    let own = |part: &str| chrome::override_color(&format!("pmd-c-cat-{name}-{part}"));
    (own("bg").unwrap_or(c(bg, a)), own("fg").unwrap_or(c(fg, 255)))
}

// ---------- pieces the flow's Find shares ----------

pub(super) fn bar_frame(tk: &Tokens) -> egui::Frame {
    egui::Frame::new().fill(tk.bg).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(6).shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(31) })
}

pub(super) fn text_box(ui: &mut egui::Ui, tk: &Tokens, text: &mut String, hint: &str, w: f32) -> egui::Response {
    let r = ui.add(egui::TextEdit::singleline(text).hint_text(RichText::new(hint).color(Color32::from_rgb(0x75, 0x75, 0x75))).font(FontId::proportional(13.6)).desired_width(w).margin(egui::Margin::symmetric(7, 5)));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, 3.0, Stroke::new(2.0_f32, tk.accent), StrokeKind::Middle);
    }
    r
}

/// An on/off button. True when clicked.
pub(super) fn toggle(ui: &mut egui::Ui, tk: &Tokens, on: &mut bool, label: &str, tip: &str) -> bool {
    ui.spacing_mut().button_padding = vec2(5.6, 2.4);
    let b = egui::Button::new(RichText::new(label).size(13.6).color(tk.text)).stroke(Stroke::new(1.0_f32, if *on { tk.accent } else { tk.border_soft })).corner_radius(3);
    let hit = crate::chrome::fill_btn(ui, true, b, if *on { tk.hover_strong } else { tk.bg }).on_hover_text(tip).clicked();
    *on ^= hit;
    hit
}

pub(super) fn icon(ui: &mut egui::Ui, tk: &Tokens, name: &str, tip: &str, on: bool, enabled: bool) -> bool {
    let (at, r) = ui.allocate_exact_size(vec2(30.0, 21.0), if enabled { Sense::click() } else { Sense::hover() });
    ui.painter().rect(at, 3.0, if on || (enabled && r.hovered()) { tk.hover_strong } else { tk.bg }, Stroke::new(1.0_f32, if on { tk.accent } else { tk.border_soft }), StrokeKind::Inside);
    chrome::paint_icon(ui, at.center(), if name == "close" { 17.6 } else { 13.6 }, name, if enabled { tk.text } else { tk.text.gamma_multiply(0.5) });
    r.on_hover_text(tip).clicked()
}

/// The matches in context, in a box under the bar at `under`. `row` gives a
/// match's chip, its colors and its text; `note` goes at the end. Returns the
/// row clicked.
pub(super) fn results(ctx: &egui::Context, tk: &Tokens, id: egui::Id, under: Rect, n: usize, current: usize, follow: bool, row: impl Fn(usize) -> (String, (Color32, Color32), [String; 3]), note: Option<String>) -> Option<usize> {
    const H: f32 = 29.0;
    let find = chrome::find_colors();
    let mut picked = None;
    egui::Area::new(id).order(egui::Order::Middle).fixed_pos(pos2(under.min.x, under.max.y + 6.0)).show(ctx, |ui| {
        bar_frame(tk).show(ui, |ui| {
            ui.set_width(under.width() - 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut area = egui::ScrollArea::vertical().max_height(280.0).min_scrolled_height(280.0).id_salt(id);
            ui.visuals_mut().clip_rect_margin = 0.0;
            if follow {
                // The current row, wherever it is, without drawing the rest.
                let y = current.min(n) as f32 * H;
                let was = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
                if y < was || y + H > was + 280.0 {
                    area = area.vertical_scroll_offset(if y < was { y } else { y + H - 280.0 });
                }
            }
            let out = area.show_viewport(ui, |ui, view| {
                let (rows, _) = ui.allocate_exact_size(vec2(ui.available_width(), H * n as f32), Sense::hover());
                let shown = (view.min.y.max(0.0) / H) as usize..((view.max.y / H).ceil() as usize).min(n);
                for i in shown {
                    let at = Rect::from_min_size(rows.min + vec2(0.0, H * i as f32), vec2(rows.width(), H));
                    let r = ui.interact(at, id.with(i), Sense::click());
                    let p = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
                    let round = |on: bool| if on { 5 } else { 0 };
                    let corners = egui::CornerRadius { nw: round(i == 0), ne: round(i == 0), sw: round(i + 1 == n && note.is_none()), se: round(i + 1 == n && note.is_none()) };
                    if i == current {
                        p.rect_filled(at, corners, if ui.visuals().dark_mode { Color32::from_rgb(0x1f, 0x2a, 0x45) } else { Color32::from_rgb(0xea, 0xf2, 0xff) });
                    } else if r.hovered() {
                        p.rect_filled(at, corners, tk.hover);
                    }
                    if i + 1 < n {
                        p.hline(at.x_range(), at.max.y - 0.5, Stroke::new(1.0_f32, tk.divider));
                    }
                    let (label, (bg, fg), [before, hit, after]) = row(i);
                    let g = p.layout_no_wrap(label, FontId::new(11.2, chrome::bold_family()), fg);
                    let w = (g.size().x + 12.8).max(39.2);
                    let pill = Rect::from_center_size(pos2(at.min.x + 9.6 + w / 2.0, at.center().y), vec2(w, 15.0));
                    p.rect_filled(pill, 8.0, bg);
                    p.galley(pill.center() - g.size() / 2.0, g, fg);
                    let text = chrome::fmt(13.6, false, tk.text);
                    let mut j = egui::text::LayoutJob::default();
                    j.append(&before, 0.0, text.clone());
                    j.append(&hit, 0.0, egui::TextFormat { background: if i == current { find.current } else { find.hit }, ..text.clone() });
                    j.append(&after, 0.0, text);
                    j.wrap = egui::text::TextWrapping::truncate_at_width(at.max.x - pill.max.x - 17.6);
                    let g = p.layout_job(j);
                    p.galley(pos2(pill.max.x + 8.0, at.center().y - g.size().y / 2.0), g, tk.text);
                    if r.clicked() {
                        picked = Some(i);
                    }
                }
                if let Some(t) = &note {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(11, 8)).show(ui, |ui| ui.label(RichText::new(t).size(13.6).italics().color(tk.text_muted)));
                }
            });
            ui.data_mut(|d| d.insert_temp(id, out.state.offset.y));
        });
    });
    picked
}
