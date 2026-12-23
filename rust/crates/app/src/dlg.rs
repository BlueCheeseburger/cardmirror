//! The larger dialogs' shared look: the Electron app's `.pmd-bulk-dialog`
//! family (Clean, Merge, version history, Memory and CPU Use), the windows
//! that fill the screen (Inbox, Manage Quick Cards) and their parts.
//! `chrome.rs` has the small pop-ups (`route_dialog`, `confirm`, `ask`).

use crate::chrome::{self, bold, bold_family, mix, tokens, tokens_ui, Tokens};
use eframe::egui::{self, Align, Color32, FontId, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

fn shadow(dark: bool) -> egui::Shadow {
    egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(if dark { 204 } else { 64 }) }
}

fn frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::new().fill(tokens(ctx).bg).corner_radius(8).shadow(shadow(ctx.style().visuals.dark_mode))
}

fn scrim(ctx: &egui::Context) -> Color32 {
    Color32::from_black_alpha(if ctx.style().visuals.dark_mode { 140 } else { 102 })
}

/// The × at a dialog's top right.
fn close_x(ui: &mut Ui) -> bool {
    let t = tokens_ui(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let c = if resp.hovered() { t.text } else { t.text_muted };
    let k = 5.5;
    let s = Stroke::new(1.7_f32, c);
    ui.painter().line_segment([r.center() - Vec2::splat(k), r.center() + Vec2::splat(k)], s);
    ui.painter().line_segment([r.center() + egui::vec2(-k, k), r.center() + egui::vec2(k, -k)], s);
    resp.on_hover_text("Close").clicked()
}

/// A dialog's title row and the rule under it. Returns whether × was pressed.
fn header(ui: &mut Ui, title: &str, px: f32, w: f32, extra: impl FnOnce(&mut Ui)) -> bool {
    let t = tokens_ui(ui);
    let h = if px > 18.0 { 55.0 } else { 53.0 };
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(18.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 7.0;
    let x = close_x(&mut right);
    right.add_space(4.0);
    extra(&mut right);
    let room = (right.min_rect().min.x - r.min.x - 32.0).max(60.0);
    let g = ui.fonts(|f| f.layout_job(chrome::css_job(title, px, bold_family(), t.text, 0.0, room)));
    ui.painter().galley(egui::pos2(r.min.x + 20.0, r.center().y - g.size().y / 2.0), g, t.text);
    ui.painter().hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0_f32, t.divider));
    x
}

/// The text sizes and spacing everything inside a dialog starts from.
fn body_style(ui: &mut Ui) {
    let s = ui.style_mut();
    s.spacing.item_spacing = egui::vec2(8.0, 9.0);
    s.spacing.button_padding = egui::vec2(13.0, 5.5);
    for f in [egui::TextStyle::Body, egui::TextStyle::Button] {
        s.text_styles.insert(f, FontId::proportional(14.4));
    }
}

/// A dialog over a dimmed window (`.pmd-bulk-dialog`), as tall as what it
/// holds. `(what `add` returned, still open)`: ×, Esc and a click outside
/// close it.
pub fn bulk<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    bulk_with(ctx, id, title, width, |_| {}, add)
}

/// `bulk` with buttons beside the ×.
pub fn bulk_with<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, extra: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    bulk_in(ctx, id, title, width, true, extra, add)
}

/// `bulk` for something you type in: a stray click outside doesn't throw it
/// away.
pub fn form<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    bulk_in(ctx, id, title, width, false, |_| {}, add)
}

pub fn bulk_in<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, outside: bool, extra: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let scr = ctx.screen_rect();
    let w = width.min(scr.width() * 0.9);
    let max_h = scr.height() * 0.9 - 53.0;
    let mut x = false;
    let m = egui::Modal::new(egui::Id::new(("bulk", id))).backdrop_color(scrim(ctx)).frame(frame(ctx)).show(ctx, |ui| {
        ui.set_width(w);
        // Room to grow: without it the body stays as tall as it was last time.
        ui.set_max_height(max_h + 53.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        x = header(ui, title, 16.8, w, extra);
        egui::ScrollArea::vertical().id_salt(("bulk-body", id)).max_height(max_h).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
                ui.set_width(w - 40.0);
                body_style(ui);
                add(ui)
            })
            .inner
        })
        .inner
    });
    let esc = || m.is_top_modal && !m.any_popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let open = !x && !(if outside { m.should_close() } else { esc() });
    (m.inner, open)
}

/// The same look for a window you keep open beside the document: no dimming,
/// moved by its title, `resizable` from its edges.
pub fn panel<R>(ctx: &egui::Context, id: &str, title: &str, size: Vec2, resizable: bool, add: impl FnOnce(&mut Ui) -> R) -> (Option<R>, bool) {
    let t = tokens(ctx);
    let mut x = false;
    let out = egui::Window::new(title)
        .id(egui::Id::new(("panel", id)))
        .title_bar(false)
        .resizable(resizable)
        .collapsible(false)
        .default_size(size)
        .frame(frame(ctx).stroke(Stroke::new(1.0_f32, t.border_soft)))
        .show(ctx, |ui| {
            ui.set_min_width(size.x.min(260.0));
            if !resizable {
                ui.set_width(size.x);
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            x = header(ui, title, 16.8, ui.available_width(), |_| {});
            egui::Frame::new().inner_margin(Margin::symmetric(20, 14)).show(ui, |ui| {
                body_style(ui);
                add(ui)
            })
            .inner
        });
    (out.and_then(|o| o.inner), !x)
}

/// A dialog of a set size: a title row with `extra` at its right, then `add`
/// with everything under it (no padding of its own).
pub fn sheet<R>(ctx: &egui::Context, id: &str, title: &str, title_px: f32, size: Vec2, extra: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let mut x = false;
    let m = egui::Modal::new(egui::Id::new(("sheet", id))).backdrop_color(scrim(ctx)).frame(frame(ctx)).show(ctx, |outer| {
        let (rect, _) = outer.allocate_exact_size(size, Sense::hover());
        let mut ui = outer.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::LEFT)));
        ui.set_clip_rect(rect.intersect(outer.clip_rect()));
        ui.spacing_mut().item_spacing.y = 0.0;
        x = header(&mut ui, title, title_px, rect.width(), extra);
        let rest = Rect::from_min_max(egui::pos2(rect.min.x, ui.cursor().min.y), rect.max);
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(Layout::top_down(Align::LEFT)));
        body.set_clip_rect(rest);
        body_style(&mut body);
        add(&mut body)
    });
    let open = !x && !m.should_close();
    (m.inner, open)
}

/// The size of a window that fills the screen (Inbox, Manage Quick Cards).
pub fn full(ctx: &egui::Context) -> Vec2 {
    ctx.screen_rect().size() - Vec2::splat(24.0)
}

/// `min(w, 94vw)` by `min(h, 90vh)`.
pub fn wide(ctx: &egui::Context, w: f32, h: f32) -> Vec2 {
    let s = ctx.screen_rect().size();
    egui::vec2(w.min(s.x * 0.94), h.min(s.y * 0.9))
}

/// A field's name: small, bold, capitals.
pub fn label(ui: &mut Ui, text: &str) {
    let t = tokens_ui(ui);
    ui.label(chrome::css_job(&text.to_uppercase(), 12.5, bold_family(), t.text_muted, 0.5, f32::INFINITY));
}

/// Quiet explaining text.
pub fn blurb(ui: &mut Ui, text: &str) {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(text).size(13.1).color(t.text_muted).line_height(Some(19.0))).wrap());
}

/// Ordinary text.
pub fn text(ui: &mut Ui, s: &str) {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(s).size(14.4).color(t.text).line_height(Some(20.2))).wrap());
}

/// Text about something that went wrong.
pub fn error(ui: &mut Ui, s: &str) {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(s).size(13.1).color(t.danger)).wrap());
}

/// A plain button.
pub fn btn(ui: &mut Ui, text: &str) -> Response {
    btn_if(ui, text, true)
}

pub fn btn_if(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let t = tokens_ui(ui);
    crate::chrome::fill_btn(ui, enabled, egui::Button::new(RichText::new(text).size(14.4).color(t.text)).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(4), t.bg)
}

/// The accent button; `full` makes it as wide as the dialog.
pub fn primary(ui: &mut Ui, text: &str, enabled: bool, full: bool) -> Response {
    let t = tokens_ui(ui);
    let w = if full { ui.available_width() } else { 0.0 };
    let b = egui::Button::new(RichText::new(text).size(14.4).color(Color32::WHITE)).stroke(Stroke::new(1.0_f32, t.accent)).corner_radius(4).min_size(egui::vec2(w, if full { 32.0 } else { 0.0 }));
    if full {
        // Centered: in a column a wide button's words sit at its left.
        return ui.allocate_ui_with_layout(egui::vec2(w, 32.0), Layout::top_down(Align::Center), |ui| chrome::fill_btn(ui, enabled, b, t.accent)).inner;
    }
    chrome::fill_btn(ui, enabled, b, t.accent)
}

/// The accent button's place for something that can't be undone.
pub fn danger(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let t = tokens_ui(ui);
    crate::chrome::fill_btn(ui, enabled, egui::Button::new(RichText::new(text).size(14.4).color(Color32::WHITE)).stroke(Stroke::new(1.0_f32, t.danger)).corner_radius(4), t.danger)
}

/// The buttons at a dialog's bottom right. Added right to left.
pub fn footer<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), add).inner
}

/// A one-line text box as wide as `w`.
pub fn input(ui: &mut Ui, v: &mut String, hint: &str, w: f32) -> Response {
    ui.add(egui::TextEdit::singleline(v).hint_text(hint).font(FontId::proportional(14.4)).desired_width(w).margin(Margin::symmetric(9, 6)))
}

/// A box of several lines, as wide as the dialog.
pub fn area(ui: &mut Ui, v: &mut String, hint: &str, rows: usize) -> Response {
    ui.add(egui::TextEdit::multiline(v).hint_text(hint).font(FontId::proportional(14.4)).desired_rows(rows).desired_width(f32::INFINITY).margin(Margin::symmetric(9, 6)))
}

/// A tick box with its words, the whole row clickable.
pub fn tick(ui: &mut Ui, v: &mut bool, text: &str) -> Response {
    let t = tokens_ui(ui);
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.4), t.text);
    // Its own row, so a right-to-left one doesn't turn it around.
    ui.allocate_ui_with_layout(egui::vec2(g.size().x + 30.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let mut r = chrome::checkbox(ui, v);
        let l = ui.add(egui::Label::new(RichText::new(text).size(13.6).color(t.text)).selectable(false).sense(Sense::click()));
        if l.clicked() {
            *v = !*v;
            r.mark_changed();
        }
        r
    })
    .inner
}

/// The progress bar.
pub fn progress(ui: &mut Ui, frac: f32) {
    let t = tokens_ui(ui);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(r, 3.0, t.surface_alt);
    let mut f = r;
    f.set_width(r.width() * frac.clamp(0.0, 1.0));
    ui.painter().rect_filled(f, 3.0, t.accent);
}

/// A hairline across the dialog.
pub fn rule(ui: &mut Ui) {
    let t = tokens_ui(ui);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, t.divider_faint));
}

/// How an icon-and-words button stands out.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Plain,
    /// Pressed, or has something to do.
    Accent,
    /// Filters are on.
    Tinted,
    /// Turns red under the pointer.
    Danger,
}

/// A toolbar button: an icon, then its words (none = the icon alone).
pub fn tool(ui: &mut Ui, icon: &str, text: &str, enabled: bool, look: Look) -> Response {
    let t = tokens_ui(ui);
    let g = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.1), Color32::PLACEHOLDER));
    let w = 9.6 * 2.0 + 15.0 + g.as_ref().map_or(0.0, |g| 5.6 + g.size().x);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let (mut fill, mut line, mut fg) = (if hot { t.hover } else { t.bg }, t.border, t.text);
    match look {
        Look::Accent if enabled => {
            fill = if hot { t.accent_hover } else { t.accent };
            line = fill;
            fg = Color32::WHITE;
        }
        Look::Tinted => {
            fill = mix(t.accent, t.bg, 0.1);
            line = t.accent;
            fg = t.accent;
        }
        Look::Danger if hot => {
            line = t.danger;
            fg = t.danger;
        }
        _ => {}
    }
    if !enabled {
        fg = mix(fg, t.bg, 0.5);
        line = mix(line, t.bg, 0.5);
    }
    ui.painter().rect_filled(r, 4.0, fill);
    ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0_f32, line), StrokeKind::Inside);
    chrome::paint_icon(ui, egui::pos2(r.min.x + 9.6 + 7.5, r.center().y), 15.0, icon, fg);
    if let Some(g) = g {
        ui.painter().galley_with_override_text_color(egui::pos2(r.min.x + 9.6 + 20.6, r.center().y - g.size().y / 2.0), g, fg);
    }
    resp
}

/// A list's tab: filled and bold while it is the one shown.
pub fn tab(ui: &mut Ui, text: &str, on: bool) -> Response {
    let t = tokens_ui(ui);
    let g = ui.fonts(|f| f.layout_job(chrome::css_job(text, 13.1, if on { bold_family() } else { egui::FontFamily::Proportional }, t.text, 0.0, 200.0)));
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 16.0, 28.0), Sense::click());
    if on || resp.hovered() {
        ui.painter().rect_filled(r, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, if on { t.border_soft } else { t.hover });
    }
    let c = if on { t.text } else { t.text_muted };
    ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
    resp
}

/// Two or more choices side by side, one of them on.
pub fn segments(ui: &mut Ui, on: usize, names: &[&str]) -> Option<usize> {
    let t = tokens_ui(ui);
    let mut hit = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, name) in names.iter().enumerate() {
            let c = if i == on { Color32::WHITE } else { t.text };
            let b = egui::Button::new(RichText::new(*name).size(13.1).color(c)).stroke(Stroke::new(1.0_f32, if i == on { t.accent } else { t.border })).corner_radius(4);
            if chrome::fill_btn(ui, true, b, if i == on { t.accent } else { t.bg }).clicked() {
                hit = Some(i);
            }
        }
    });
    hit
}

/// A small button in a dialog's title row; `accent` for the main one.
pub fn head_btn(ui: &mut Ui, text: &str, enabled: bool, accent: bool) -> Response {
    let t = tokens_ui(ui);
    let (fill, line, c) = match (accent, enabled) {
        (true, true) => (t.accent, t.accent, Color32::WHITE),
        (true, false) => (mix(t.accent, t.bg, 0.45), Color32::TRANSPARENT, mix(Color32::WHITE, t.bg, 0.7)),
        _ => (t.bg, t.border_soft, t.text),
    };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(11.0, 4.5);
        crate::chrome::fill_btn(ui, true, egui::Button::new(RichText::new(text).size(13.1).color(c)).stroke(Stroke::new(1.0_f32, line)).corner_radius(6).sense(if enabled { Sense::click() } else { Sense::hover() }), fill)
    })
    .inner
}

/// A quiet button in a list's row: words until the pointer is on it. `armed`
/// is the second press of a delete.
pub fn row_btn(ui: &mut Ui, text: &str, armed: bool) -> Response {
    let t = tokens_ui(ui);
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), Color32::PLACEHOLDER);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 14.4, 22.0), Sense::click());
    let hot = resp.hovered();
    let (fill, line, c) = if armed { (t.danger, t.danger, Color32::WHITE) } else if hot { (t.surface, t.border_soft, t.text) } else { (Color32::TRANSPARENT, Color32::TRANSPARENT, t.text_muted) };
    ui.painter().rect(r, 5.0, fill, Stroke::new(1.0_f32, line), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, c);
    resp
}

/// A small outlined tag ("Q&A", "shared").
pub fn badge(ui: &mut Ui, text: &str, radius: u8) -> Response {
    let t = tokens_ui(ui);
    let g = ui.fonts(|f| f.layout_job(chrome::css_job(text, 10.0, bold_family(), t.text_muted, 0.3, 200.0)));
    let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(11.2, 4.0), Sense::hover());
    ui.painter().rect(r, radius, t.surface, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, t.text_muted);
    resp
}

/// A large answer button with its key at the right.
pub fn big_btn(ui: &mut Ui, text: &str, key: &str, w: f32, accent: bool) -> Response {
    let t = tokens_ui(ui);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), Sense::click());
    let hot = resp.hovered();
    let (fill, line, c) = if accent { (if hot { t.accent_hover } else { t.accent }, Color32::TRANSPARENT, Color32::WHITE) } else { (if hot { t.hover } else { t.surface }, t.border_soft, t.text) };
    ui.painter().rect(r, 6.0, fill, Stroke::new(1.0_f32, line), StrokeKind::Inside);
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.4), c);
    let k = (!key.is_empty()).then(|| ui.painter().layout_no_wrap(key.to_string(), FontId::proportional(11.5), mix(c, fill, 0.7)));
    let total = g.size().x + k.as_ref().map_or(0.0, |k| k.size().x + 8.0);
    let mut x = r.center().x - total / 2.0;
    let gw = g.size().x;
    ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
    x += gw + 8.0;
    if let Some(k) = k {
        ui.painter().galley(egui::pos2(x, r.center().y - k.size().y / 2.0), k, c);
    }
    resp
}

/// A field's name over its box.
pub fn field(ui: &mut Ui, text: &str) {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(t.text_muted)).wrap());
    ui.add_space(-5.0);
}

/// Words that act as a link.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(text).size(13.1).color(t.accent)).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Tags as small pills, wrapping at `max`; paints at `at`, returns the height.
fn paint_chips(p: &egui::Painter, t: &Tokens, at: Pos2, max: f32, tags: &[String]) -> f32 {
    let (mut x, mut y) = (0.0, 0.0);
    for tag in tags {
        let g = p.layout_job(chrome::css_job(tag, 11.2, egui::FontFamily::Proportional, t.text_secondary, 0.0, (max - 14.0).max(20.0)));
        let w = g.size().x + 14.0;
        if x > 0.0 && x + w > max {
            x = 0.0;
            y += 22.0;
        }
        let r = Rect::from_min_size(at + egui::vec2(x, y), egui::vec2(w, 18.0));
        p.rect_filled(r, 8.0, t.surface);
        p.rect_stroke(r, 8.0, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
        p.galley(egui::pos2(r.min.x + 7.0, r.center().y - g.size().y / 2.0), g, t.text_secondary);
        x += w + 4.0;
    }
    if tags.is_empty() { 0.0 } else { y + 18.0 }
}

pub fn chips(ui: &mut Ui, tags: &[String]) {
    let t = tokens_ui(ui);
    for tag in tags {
        let g = ui.painter().layout_no_wrap(tag.clone(), FontId::proportional(11.2), t.text_secondary);
        let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + 14.0, 18.0), Sense::hover());
        paint_chips(ui.painter(), &t, r.min, f32::INFINITY, std::slice::from_ref(tag));
    }
}

/// One line of the Inbox's or the quick card manager's list.
pub struct MailRow<'a> {
    pub id: &'a str,
    pub selected: bool,
    pub unread: bool,
    pub ticked: bool,
    /// The kind badge above the tick box ("CRD").
    pub badge: Option<&'a str>,
    pub title: &'a str,
    /// The card's own name, under a subject.
    pub under: Option<&'a str>,
    pub meta: &'a str,
    pub snippet: Option<&'a str>,
    pub tags: &'a [String],
    pub note: bool,
    /// Kept in a file: what the link's hover says.
    pub link: Option<&'a str>,
    /// Show Archive (false) or Move to inbox (true) above the bin.
    pub archived: Option<bool>,
}

#[derive(Default)]
pub struct MailOut {
    pub open: bool,
    pub tick: bool,
    pub archive: bool,
    pub delete: bool,
}

pub fn mail_row(ui: &mut Ui, m: &MailRow) -> MailOut {
    let t = tokens_ui(ui);
    let mut out = MailOut::default();
    let w = ui.available_width();
    let lead = if m.badge.is_some() { 40.0 } else { 21.0 };
    let flags = m.note as u32 + m.link.is_some() as u32;
    let side = 21.0 + flags as f32 * 20.0;
    let main = (w - 16.0 - lead - side - 8.0).max(60.0);
    let para = |s: &str, px: f32, fam: egui::FontFamily, c: Color32| {
        let mut j = chrome::css_job(s, px, fam, c, 0.0, main);
        j.wrap.max_rows = 3;
        j.wrap.break_anywhere = false;
        ui.fonts(|f| f.layout_job(j))
    };
    let one = |s: &str, px: f32, c: Color32| ui.fonts(|f| f.layout_job(chrome::css_job(s, px, egui::FontFamily::Proportional, c, 0.0, main)));
    let strong = m.under.is_some() || m.badge.is_none();
    let mut lines = vec![para(m.title, 13.1, if strong { bold_family() } else { egui::FontFamily::Proportional }, t.text)];
    if let Some(u) = m.under {
        lines.push(one(u, 12.2, t.text_secondary));
    }
    lines.push(one(m.meta, 11.2, t.text_muted));
    if let Some(s) = m.snippet {
        lines.push(para(s, 11.5, egui::FontFamily::Proportional, t.text_secondary));
    }
    let text_h: f32 = lines.iter().map(|g| g.size().y + 1.6).sum::<f32>();
    // The pills' height, measured by laying them out off screen.
    let chips_h = {
        let p = ui.painter().with_clip_rect(Rect::NOTHING);
        paint_chips(&p, &t, Pos2::ZERO, main, m.tags)
    };
    let min = if m.archived.is_some() { 42.0 } else { 20.0 };
    let h = (text_h + if chips_h > 0.0 { chips_h + 2.0 } else { 0.0 }).max(min) + 14.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
    ui.add_space(2.0);
    if m.selected {
        ui.painter().rect_filled(r, 6.0, mix(t.accent, t.bg, 0.12));
        ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0_f32, t.accent), StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, t.hover);
    } else if m.unread {
        ui.painter().rect_filled(r, 6.0, t.accent_soft);
    }
    let x0 = r.min.x + 8.0;
    // The tick box, with the kind above it.
    let tick_at = match m.badge {
        Some(b) => {
            let br = Rect::from_min_size(egui::pos2(x0, r.min.y + 8.0), egui::vec2(33.0, 14.0));
            ui.painter().rect_filled(br, 6.0, t.bg_soft);
            let g = ui.fonts(|f| f.layout_job(chrome::css_job(b, 9.9, bold_family(), t.text_muted, 0.4, 40.0)));
            ui.painter().galley(br.center() - g.size() / 2.0, g, t.text_muted);
            egui::pos2(br.center().x, br.max.y + 11.0)
        }
        None => egui::pos2(x0 + 6.5, r.center().y),
    };
    let tr = ui.interact(Rect::from_center_size(tick_at, Vec2::splat(26.0)), ui.id().with(("tick", m.id)), Sense::click());
    let b = Rect::from_center_size(tick_at, Vec2::splat(13.0));
    if m.ticked {
        ui.painter().rect_filled(b, 2.5, t.accent);
        let p = |x: f32, y: f32| egui::pos2(b.min.x + x * b.width(), b.min.y + y * b.height());
        ui.painter().line(vec![p(0.22, 0.52), p(0.42, 0.72), p(0.79, 0.30)], Stroke::new(1.7_f32, Color32::WHITE));
    } else {
        ui.painter().rect_filled(b, 2.5, if tr.hovered() { t.hover_strong } else { t.surface_alt });
        ui.painter().rect_stroke(b, 2.5, Stroke::new(1.0_f32, t.text_faint), StrokeKind::Inside);
    }
    out.tick = tr.on_hover_text("Select several at once").clicked();
    // The words.
    let x = x0 + lead;
    let mut y = r.min.y + 7.0;
    for g in lines {
        let gh = g.size().y + 1.6;
        ui.painter().galley(egui::pos2(x, y), g, t.text);
        y += gh;
    }
    if chips_h > 0.0 {
        paint_chips(ui.painter(), &t, egui::pos2(x, y + 1.0), main, m.tags);
    }
    // The icons at the right.
    let mut ix = r.max.x - 18.0;
    let btn = |at: Pos2, icon: &str, tip: &str, danger: bool| {
        let b = ui.interact(Rect::from_center_size(at, Vec2::splat(21.0)), ui.id().with((icon, m.id)), Sense::click());
        chrome::paint_icon(ui, at, 15.0, icon, if b.hovered() { if danger { t.danger } else { t.text } } else { t.text_muted });
        b.on_hover_text(tip).clicked()
    };
    match m.archived {
        Some(a) => {
            out.archive = btn(egui::pos2(ix, r.center().y - 11.0), if a { "reset" } else { "archive" }, if a { "Move to inbox" } else { "Archive" }, false);
            out.delete = btn(egui::pos2(ix, r.center().y + 11.0), "trash", "Delete", true);
        }
        None => out.delete = btn(egui::pos2(ix, r.center().y), "trash", "Delete", true),
    }
    for (icon, tip) in m.note.then_some(("note", "Has a note")).into_iter().chain(m.link.map(|l| ("link", l))) {
        ix -= 21.0;
        let at = egui::pos2(ix, r.center().y);
        chrome::paint_icon(ui, at, 14.0, icon, t.text_muted);
        ui.interact(Rect::from_center_size(at, Vec2::splat(16.0)), ui.id().with((icon, m.id)), Sense::hover()).on_hover_text(tip);
    }
    if m.selected && ui.input(|i| i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowUp)) {
        resp.scroll_to_me(None);
    }
    out.open = resp.clicked() && !out.tick && !out.archive && !out.delete;
    out
}

/// The two columns of those windows: the list at the left (a third, at most
/// 320 px) with a rule at its right, and the rest.
pub fn columns(ui: &mut Ui) -> (Ui, Ui) {
    let t = tokens_ui(ui);
    let r = ui.max_rect();
    let lw = (r.width() * 0.34).min(320.0);
    let mk = |ui: &mut Ui, r: Rect, k: &str| {
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt(k).max_rect(r).layout(Layout::top_down(Align::LEFT)));
        c.set_clip_rect(r.intersect(ui.clip_rect()));
        c.spacing_mut().item_spacing = egui::vec2(5.6, 0.0);
        c
    };
    ui.painter().vline(r.min.x + lw - 0.5, r.y_range(), Stroke::new(1.0_f32, t.border_soft));
    let left = mk(ui, Rect::from_min_size(r.min, egui::vec2(lw - 1.0, r.height())), "list");
    let right = mk(ui, Rect::from_min_max(egui::pos2(r.min.x + lw, r.min.y), r.max), "detail");
    (left, right)
}

/// A strip of a column with its own padding and, below it, a rule.
pub fn strip<R>(ui: &mut Ui, pad: Margin, line: bool, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = tokens_ui(ui);
    let w = ui.available_width();
    let out = egui::Frame::new().fill(fill).inner_margin(pad).show(ui, |ui| {
        ui.set_width(w - pad.sum().x);
        add(ui)
    });
    if line {
        let r = out.response.rect;
        ui.painter().hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0_f32, t.border_soft));
    }
    out.inner
}

/// The search box and the Filter button beside it. Returns the button.
pub fn search_row(ui: &mut Ui, id: egui::Id, q: &mut String, hint: &str, filters: usize) -> (Response, Response) {
    strip(ui, Margin { left: 7, right: 7, top: 7, bottom: 5 }, false, Color32::TRANSPARENT, |ui| {
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 27.0), Layout::right_to_left(Align::Center), |ui| {
            let b = tool(ui, "filter", &if filters > 0 { format!("Filter {filters}") } else { "Filter".to_string() }, true, if filters > 0 { Look::Tinted } else { Look::Plain });
            let s = ui.add(egui::TextEdit::singleline(q).id(id).hint_text(hint).font(FontId::proportional(13.6)).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 5)));
            (s, b)
        })
        .inner
    })
}

/// A pop-up under a button, open until you click elsewhere or press Esc.
pub fn popup(button: &Response, width: f32, add: impl FnOnce(&mut Ui)) {
    let ctx = button.ctx.clone();
    let t = tokens(&ctx);
    let sh = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if ctx.style().visuals.dark_mode { 140 } else { 46 }) };
    egui::Popup::from_toggle_button_response(button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(4.0)
        .width(width)
        .frame(egui::Frame::new().fill(t.bg).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(6).shadow(sh).inner_margin(6))
        .show(|ui| {
            ui.set_width(width - 12.0);
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 1.0);
            add(ui);
        });
}

/// A pop-up's group heading.
pub fn popup_title(ui: &mut Ui, text: &str) {
    let t = tokens_ui(ui);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(chrome::css_job(&text.to_uppercase(), 10.9, bold_family(), t.text_muted, 0.4, f32::INFINITY));
    });
}

/// A pop-up's row: a tick box or a dot, then its name.
pub fn popup_row(ui: &mut Ui, on: bool, radio: bool, text: &str) -> bool {
    let t = tokens_ui(ui);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, t.hover);
    }
    let c = egui::pos2(r.min.x + 13.0, r.center().y);
    if radio {
        ui.painter().circle(c, 6.5, if on { t.accent } else { t.surface_alt }, Stroke::new(1.0_f32, if on { t.accent } else { t.text_faint }));
        if on {
            ui.painter().circle_filled(c, 2.5, Color32::WHITE);
        }
    } else {
        let b = Rect::from_center_size(c, Vec2::splat(13.0));
        ui.painter().rect(b, 2.5, if on { t.accent } else { t.surface_alt }, Stroke::new(1.0_f32, if on { t.accent } else { t.text_faint }), StrokeKind::Inside);
        if on {
            let p = |x: f32, y: f32| egui::pos2(b.min.x + x * b.width(), b.min.y + y * b.height());
            ui.painter().line(vec![p(0.22, 0.52), p(0.42, 0.72), p(0.79, 0.30)], Stroke::new(1.7_f32, Color32::WHITE));
        }
    }
    let g = ui.fonts(|f| f.layout_job(chrome::css_job(text, 13.6, egui::FontFamily::Proportional, t.text, 0.0, r.width() - 34.0)));
    ui.painter().galley(egui::pos2(r.min.x + 27.0, r.center().y - g.size().y / 2.0), g, t.text);
    resp.clicked()
}

/// A pop-up's full-width button.
pub fn popup_button(ui: &mut Ui, text: &str) -> bool {
    let t = tokens_ui(ui);
    ui.add_space(6.0);
    crate::chrome::fill_btn(ui, true, egui::Button::new(RichText::new(text).size(13.1).color(t.text)).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(4).min_size(egui::vec2(ui.available_width(), 26.0)), t.bg).clicked()
}

/// The Tags pop-up: find a tag or make one, tick the ones to use. Returns the
/// tag to switch on or off.
pub fn tag_popup(button: &Response, typed: &mut String, all: &[String], mine: &[String], max: usize) -> Option<String> {
    let mut out = None;
    let was_open = button.ctx.data(|d| d.get_temp::<bool>(button.id.with("was-open")).unwrap_or(false));
    let mut shown = false;
    popup(button, 256.0, |ui| {
        shown = true;
        let t = tokens_ui(ui);
        let r = ui.add(egui::TextEdit::singleline(typed).hint_text("Find or create a tag…").char_limit(max).font(FontId::proportional(13.6)).desired_width(f32::INFINITY).margin(Margin::symmetric(7, 5)));
        if !was_open {
            r.request_focus();
        }
        ui.add_space(4.0);
        let name = typed.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(',').trim().to_string();
        let q = name.to_lowercase();
        let exact = all.iter().find(|t| t.to_lowercase() == q);
        if !name.is_empty() && exact.is_none() {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 4.0, t.hover);
            }
            let g = ui.fonts(|f| f.layout_job(chrome::css_job(&format!("Create \u{201c}{name}\u{201d}"), 13.6, bold_family(), t.accent, 0.0, rect.width() - 12.0)));
            ui.painter().galley(egui::pos2(rect.min.x + 6.4, rect.center().y - g.size().y / 2.0), g, t.accent);
            if resp.clicked() {
                out = Some(name.clone());
            }
        }
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for tag in all.iter().filter(|t| t.to_lowercase().contains(&q)) {
                if popup_row(ui, mine.iter().any(|m| m.eq_ignore_ascii_case(tag) || m.to_lowercase() == tag.to_lowercase()), false, tag) {
                    out = Some(tag.clone());
                }
            }
        });
        if all.is_empty() && name.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("No tags yet. Type one to create it.").size(12.8).color(t.text_muted));
            });
        }
        // Enter takes what is typed: a tag there is, or a new one.
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !name.is_empty() {
            out = Some(exact.cloned().unwrap_or(name));
            r.request_focus();
        }
    });
    button.ctx.data_mut(|d| d.insert_temp(button.id.with("was-open"), shown));
    if out.is_some() {
        typed.clear();
    }
    out
}

/// The title of the open item (looks like text until you point at it).
pub fn subject(ui: &mut Ui, id: egui::Id, v: &mut String, hint: &str, w: f32) -> Response {
    let t = tokens_ui(ui);
    let back = ui.painter().add(egui::Shape::Noop);
    let r = ui.add(egui::TextEdit::multiline(v).id(id).hint_text(hint).font(FontId::new(16.0, bold_family())).desired_rows(1).desired_width(w).frame(false).margin(Margin::symmetric(6, 3)).return_key(None));
    let line = if r.has_focus() {
        Some(t.accent)
    } else if r.hovered() {
        Some(t.border_soft)
    } else {
        None
    };
    if let Some(c) = line {
        ui.painter().set(back, egui::epaint::RectShape::stroke(r.rect, 4.0, Stroke::new(1.0_f32, c), StrokeKind::Inside));
    }
    if v.contains('\n') {
        *v = v.replace('\n', " ");
    }
    r
}

/// Where the open item's document and notes go: the page above, `notes_h`
/// for the notes below.
pub fn split_notes(ui: &Ui) -> (Rect, Rect) {
    let r = ui.max_rect();
    let top = ui.cursor().min.y;
    let nh = 100.0_f32.min((r.max.y - top) * 0.5);
    let notes = Rect::from_min_max(egui::pos2(r.min.x, r.max.y - nh), r.max);
    (Rect::from_min_max(egui::pos2(r.min.x, top), notes.right_top()).shrink(6.0), notes)
}

/// A document shown in a dialog: rounded, on the page's own color.
pub fn page(ui: &mut Ui, rect: Rect, paper: Color32, add: impl FnOnce(&mut Ui)) {
    let t = tokens_ui(ui);
    ui.painter().rect_filled(rect, 6.0, paper);
    let inner = rect.shrink(1.0);
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt("page").max_rect(inner.shrink2(egui::vec2(0.0, 8.0))).layout(Layout::top_down(Align::LEFT)));
    c.set_clip_rect(inner.intersect(ui.clip_rect()));
    add(&mut c);
    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
}

/// The Notes box under the open item.
pub fn notes(ui: &mut Ui, rect: Rect, id: egui::Id, v: &mut String, about: &str, hint: &str, max: usize) -> Response {
    let t = tokens_ui(ui);
    ui.painter().hline(rect.x_range(), rect.min.y, Stroke::new(1.0_f32, t.border_soft));
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt("notes").max_rect(rect.shrink2(egui::vec2(12.0, 8.0))).layout(Layout::top_down(Align::LEFT)));
    c.horizontal(|ui| {
        ui.label(bold("Notes").size(12.5).color(t.text));
        ui.label(RichText::new(about).size(12.5).color(t.text_muted));
    });
    c.add_space(4.0);
    let h = (c.available_height() - 1.0).max(24.0);
    let r = Rect::from_min_size(c.cursor().min, egui::vec2(c.available_width(), h));
    let had = c.memory(|m| m.has_focus(id));
    c.painter().rect(r, 4.0, c.visuals().extreme_bg_color, Stroke::new(1.0_f32, if had { t.accent } else { t.border }), StrokeKind::Inside);
    egui::ScrollArea::vertical().id_salt("notes-box").max_height(h - 2.0).auto_shrink([false, false]).show(&mut c, |ui| {
        ui.add(egui::TextEdit::multiline(v).id(id).hint_text(hint).char_limit(max).font(FontId::proportional(13.6)).frame(false).desired_rows(((h - 14.0) / 16.5).floor().max(1.0) as usize).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)))
    })
    .inner
}

/// The bar shown while rows are ticked. Returns `(the button pressed, Clear)`.
pub fn bulk_bar(ui: &mut Ui, n: usize, buttons: &[(&str, &str)]) -> (Option<usize>, bool) {
    let t = tokens_ui(ui);
    strip(ui, Margin::symmetric(7, 6), true, mix(t.accent, t.bg, 0.08), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.label(bold(format!("{n} selected")).size(12.8).color(t.text));
            let mut hit = None;
            for (k, (icon, label)) in buttons.iter().enumerate() {
                if tool(ui, icon, label, true, if *icon == "trash" { Look::Danger } else { Look::Plain }).clicked() {
                    hit = Some(k);
                }
            }
            let clear = ui.add(egui::Label::new(RichText::new("Clear").size(12.8).underline().color(t.text_muted)).selectable(false).sense(Sense::click())).on_hover_text("Untick everything").clicked();
            (hit, clear)
        })
        .inner
    })
}

/// A document's headings to pick one from, with a box to filter them. The
/// chosen heading's paragraph.
pub fn heading_picker(ui: &mut Ui, doc: &cardmirror_core::Doc, filter: &mut String, usable: impl Fn(usize) -> bool) -> Option<usize> {
    let t = tokens_ui(ui);
    let r = input(ui, filter, "Filter headings…", f32::INFINITY);
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    let f = filter.to_lowercase();
    let mut out = None;
    let mut any = false;
    egui::Frame::new().stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(6).inner_margin(4).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for it in doc.outline() {
                if (!f.is_empty() && !it.title.to_lowercase().contains(&f)) || !usable(it.para) {
                    continue;
                }
                any = true;
                let name = if it.title.trim().is_empty() { format!("({})", it.kind.label()) } else { it.title.clone() };
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 4.0, t.hover);
                }
                let pad = 8.0 + (it.level as f32 - 1.0) * 14.0;
                let fam = if it.level <= 3 { bold_family() } else { egui::FontFamily::Proportional };
                let g = ui.fonts(|f| f.layout_job(chrome::css_job(&name, 13.6, fam, t.text, 0.0, r.width() - pad - 8.0)));
                ui.painter().galley(egui::pos2(r.min.x + pad, r.center().y - g.size().y / 2.0), g, t.text);
                if resp.clicked() {
                    out = Some(it.para);
                }
            }
            if !any {
                ui.label(RichText::new("No headings match.").size(13.1).color(t.text_muted));
            }
        });
    });
    out
}

/// A read-only code or link with its Copy button.
pub fn copy_row(ui: &mut Ui, value: &str, button: &str) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 31.0), Layout::right_to_left(Align::Center), |ui| {
        if btn(ui, button).clicked() {
            ui.ctx().copy_text(value.to_string());
        }
        let mut v = value;
        ui.add(egui::TextEdit::singleline(&mut v).font(FontId::proportional(13.6)).desired_width(f32::INFINITY).margin(Margin::symmetric(9, 6)));
    });
}

/// A session you can go back to: its role, name and when you were last in it.
/// `(rejoin, forget)` pressed.
pub fn session_row(ui: &mut Ui, id: &str, role: &str, name: &str, when: &str) -> (bool, bool) {
    let t = tokens_ui(ui);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::click());
    ui.painter().rect_filled(r, 6.0, if resp.hovered() { t.hover } else { t.surface });
    ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
    let cy = r.center().y;
    let g = ui.fonts(|f| f.layout_job(chrome::css_job(role, 10.4, bold_family(), t.text_muted, 0.4, 90.0)));
    let chip = Rect::from_min_size(egui::pos2(r.min.x + 9.0, cy - 9.0), egui::vec2(g.size().x + 12.0, 18.0));
    ui.painter().rect_filled(chip, 4.0, t.surface_alt);
    ui.painter().galley(chip.center() - g.size() / 2.0, g, t.text_muted);
    let xr = Rect::from_center_size(egui::pos2(r.max.x - 17.0, cy), Vec2::splat(22.0));
    let x = ui.interact(xr, ui.id().with(("forget", id)), Sense::click());
    let c = if x.hovered() { t.danger } else { t.text_muted };
    let k = 4.0;
    ui.painter().line_segment([xr.center() - Vec2::splat(k), xr.center() + Vec2::splat(k)], Stroke::new(1.5_f32, c));
    ui.painter().line_segment([xr.center() + egui::vec2(-k, k), xr.center() + egui::vec2(k, -k)], Stroke::new(1.5_f32, c));
    let w = ui.fonts(|f| f.layout_job(chrome::css_job(when, 12.5, egui::FontFamily::Proportional, t.text_muted, 0.0, 160.0)));
    let wx = xr.min.x - 6.0 - w.size().x;
    ui.painter().galley(egui::pos2(wx, cy - w.size().y / 2.0), w, t.text_muted);
    let nx = chip.max.x + 9.0;
    let n = ui.fonts(|f| f.layout_job(chrome::css_job(name, 14.4, egui::FontFamily::Proportional, t.text, 0.0, (wx - nx - 10.0).max(40.0))));
    ui.painter().galley(egui::pos2(nx, cy - n.size().y / 2.0), n, t.text);
    let forget = x.on_hover_text("Forget this session").clicked();
    (resp.on_hover_text("Rejoin this session").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !forget, forget)
}

/// The color picker's little grid: four swatches a row, the first a blank
/// one with a red bar for "no color". The label under it names the swatch
/// pointed at. `Some(None)` = no color.
pub fn swatches(ui: &mut Ui, none: &str, colors: &[(String, Color32, String)]) -> Option<Option<String>> {
    let t = tokens_ui(ui);
    const S: f32 = 22.4;
    let n = colors.len() + 1;
    let rows = n.div_ceil(4);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(4.0 * S + 6.0, rows as f32 * (S + 2.0) - 2.0), Sense::hover());
    let mut out = None;
    let mut name = none.to_string();
    for k in 0..n {
        let r = Rect::from_min_size(rect.min + egui::vec2((k % 4) as f32 * (S + 2.0), (k / 4) as f32 * (S + 2.0)), Vec2::splat(S));
        let resp = ui.interact(r, ui.id().with(("swatch", none, k)), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 0.0, if k == 0 { Color32::WHITE } else { colors[k - 1].1 });
        if k == 0 {
            p.line_segment([r.left_bottom() + egui::vec2(1.0, -1.0), r.right_top() + egui::vec2(-1.0, 1.0)], Stroke::new(2.0_f32, Color32::from_rgb(0xd0, 0x20, 0x20)));
        }
        p.rect_stroke(r, 0.0, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
        let label = if k == 0 { none } else { &colors[k - 1].2 };
        if resp.hovered() {
            p.rect_stroke(r, 0.0, Stroke::new(2.0_f32, t.accent), StrokeKind::Outside);
            name = label.to_string();
        }
        if resp.clicked() {
            out = Some((k > 0).then(|| colors[k - 1].0.clone()));
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    }
    ui.add_space(2.0);
    ui.add(egui::Label::new(RichText::new(name).size(12.0).color(t.text_secondary)).truncate());
    out
}

/// A small table: its columns' names in capitals, numbers at the right.
pub fn data_table<const N: usize>(ui: &mut Ui, head: &[&str; N], rows: &[[String; N]]) {
    let t = tokens_ui(ui);
    let w = ui.available_width();
    let nw = 110.0;
    let first = w - nw * (N - 1) as f32;
    let row = |ui: &mut Ui, cells: Vec<egui::text::LayoutJob>, c: Color32| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 26.0), Sense::hover());
        for (k, j) in cells.into_iter().enumerate() {
            let g = ui.fonts(|f| f.layout_job(j));
            let x = if k == 0 { r.min.x + 8.0 } else { r.min.x + first + nw * k as f32 - 8.0 - g.size().x };
            ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
        }
        ui.painter().hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0_f32, t.border_soft));
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    row(ui, head.iter().map(|h| chrome::css_job(&h.to_uppercase(), 11.5, bold_family(), t.text_muted, 0.46, first - 16.0)).collect(), t.text_muted);
    for r in rows {
        row(ui, r.iter().map(|c| chrome::css_job(c, 13.6, egui::FontFamily::Proportional, t.text, 0.0, first - 16.0)).collect(), t.text);
    }
    ui.spacing_mut().item_spacing.y = 9.0;
}
