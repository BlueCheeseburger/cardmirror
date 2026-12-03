//! The app's chrome, styled after the desktop app's (`style.css`): the same
//! color tokens (`--pmd-c-*`, light and dark), the system UI font, white
//! bordered buttons with 4 px corners, a light-gray ribbon and status bar,
//! and the blue accent. The document's own look (fonts, sizes, page color)
//! is untouched: this is only the frame around it.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke, TextStyle};

/// The color tokens, by their `--pmd-c-*` names (all of them, used or not).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub bg: Color32,
    pub bg_soft: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub hover: Color32,
    pub hover_strong: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    /// `--pmd-c-accent-soft` flattened onto `bg`, so it can be painted twice
    /// without darkening.
    pub accent_soft: Color32,
    pub link: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const LIGHT: Tokens = Tokens {
    bg: hex(0xffffff),
    bg_soft: hex(0xf7f7f8),
    surface: hex(0xf3f3f3),
    surface_alt: hex(0xececec),
    border: hex(0xc8c8c8),
    border_soft: hex(0xd0d0d0),
    divider: hex(0xe0e0e0),
    text: hex(0x222222),
    text_secondary: hex(0x555555),
    text_muted: hex(0x666666),
    text_faint: hex(0x888888),
    hover: hex(0xebebeb),
    hover_strong: hex(0xe0e0e0),
    accent: hex(0x2563eb),
    accent_hover: hex(0x1d4ed8),
    accent_soft: hex(0xe1e9fc),
    link: hex(0x0563c1),
};

pub const DARK: Tokens = Tokens {
    bg: hex(0x1a1a1a),
    bg_soft: hex(0x222222),
    surface: hex(0x262626),
    surface_alt: hex(0x2f2f2f),
    border: hex(0x4a4a4a),
    border_soft: hex(0x3a3a3a),
    divider: hex(0x303030),
    text: hex(0xe6e6e6),
    text_secondary: hex(0xb8b8b8),
    text_muted: hex(0x9a9a9a),
    text_faint: hex(0x7a7a7a),
    hover: hex(0x333333),
    hover_strong: hex(0x404040),
    accent: hex(0x5a8fff),
    accent_hover: hex(0x7aa5ff),
    accent_soft: hex(0x26324a),
    link: hex(0x7aa5ff),
};

/// The tokens for the theme the context is showing.
pub fn tokens(ctx: &egui::Context) -> Tokens {
    if ctx.style().visuals.dark_mode {
        DARK
    } else {
        LIGHT
    }
}

pub fn tokens_ui(ui: &egui::Ui) -> Tokens {
    if ui.visuals().dark_mode {
        DARK
    } else {
        LIGHT
    }
}

/// The UI font's bold face (egui's `strong()` only changes the color).
pub fn bold_family() -> FontFamily {
    FontFamily::Name(crate::fonts::UI_BOLD.into())
}

/// Text in the UI font's bold face.
pub fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(bold_family())
}

fn visuals(t: &Tokens, dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r4 = CornerRadius::same(4);
    v.panel_fill = t.bg;
    v.window_fill = t.bg;
    v.window_stroke = Stroke::new(1.0_f32, t.border_soft);
    v.window_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 40 }) };
    v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(if dark { 100 } else { 30 }) };
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = t.bg;
    v.text_edit_bg_color = Some(t.bg);
    v.faint_bg_color = t.bg_soft;
    v.code_bg_color = t.surface_alt;
    v.hyperlink_color = t.link;
    v.override_text_color = None;
    v.weak_text_color = Some(t.text_muted);
    v.selection.bg_fill = t.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, t.accent);
    v.striped = false;
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.bg;
    w.noninteractive.weak_bg_fill = t.bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, t.divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, t.text);
    w.noninteractive.corner_radius = r4;

    w.inactive.bg_fill = t.surface_alt;
    w.inactive.weak_bg_fill = t.bg;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, t.border);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, t.text);
    w.inactive.corner_radius = r4;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = t.hover_strong;
    w.hovered.weak_bg_fill = t.hover;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, t.border);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, t.text);
    w.hovered.corner_radius = r4;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = t.hover_strong;
    w.active.weak_bg_fill = t.hover_strong;
    w.active.bg_stroke = Stroke::new(1.0_f32, t.text_faint);
    w.active.fg_stroke = Stroke::new(1.0_f32, t.text);
    w.active.corner_radius = r4;
    w.active.expansion = 0.0;

    w.open.bg_fill = t.hover;
    w.open.weak_bg_fill = t.hover;
    w.open.bg_stroke = Stroke::new(1.0_f32, t.border);
    w.open.fg_stroke = Stroke::new(1.0_f32, t.text);
    w.open.corner_radius = r4;
    v
}

/// Put the chrome on: both themes' visuals, the text sizes and spacing,
/// then the theme asked for.
pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, false));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, true));
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(20.0, bold_family())),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 22.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.window_margin = egui::Margin::same(16);
    });
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
}

/// A small uppercase, letter-spaced section label (`RECENT`, `CLEAN`, …).
pub fn section_label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let t = tokens_ui(ui);
    let spaced: String = text.to_uppercase().chars().flat_map(|c| [c, '\u{200A}']).collect();
    ui.label(bold(spaced.trim_end()).size(11.5).color(t.text_secondary))
}

/// A link-like text button with no frame (the home screen's "Settings", "Clear").
pub fn text_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let t = tokens_ui(ui);
    let r = ui.add(egui::Button::new(RichText::new(text).size(12.5).color(t.text_secondary)).frame(false));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

/// A home-screen tile: a rounded card with a bold title over a gray line.
/// Disabled tiles are faded and don't respond.
pub fn tile(ui: &mut egui::Ui, id: impl std::hash::Hash, size: egui::Vec2, title: &str, sub: &str, enabled: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let _ = egui::Id::new(id);
    if ui.is_rect_visible(rect) {
        let hot = enabled && resp.hovered();
        let fill = if hot { t.bg_soft } else { t.bg };
        let stroke = if hot { t.text_faint } else { t.border_soft };
        let p = ui.painter();
        p.rect(rect, 6.0, fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
        let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let inner = rect.shrink2(egui::vec2(18.0, 16.0));
        let title_g = p.layout(title.to_string(), FontId::new(15.0, bold_family()), fade(t.text), inner.width());
        let sub_g = p.layout(sub.to_string(), FontId::new(12.5, FontFamily::Proportional), fade(t.text_secondary), inner.width());
        let th = title_g.size().y;
        p.galley(inner.min, title_g, t.text);
        p.galley(inner.min + egui::vec2(0.0, th + 4.0), sub_g, t.text_secondary);
    }
    resp
}

/// The fill for a panel strip (ribbon, status bar): `--pmd-c-surface`.
pub fn strip_frame(ctx: &egui::Context, x: i8, y: i8) -> egui::Frame {
    let t = tokens(ctx);
    egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(x, y)).stroke(Stroke::NONE)
}

/// A ribbon button: white, bordered, compact; `on` shows it pressed.
pub fn ribbon_button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, on: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let mut b = egui::Button::new(text).min_size(egui::vec2(0.0, 22.0)).corner_radius(4);
    if on {
        b = b.fill(t.hover_strong).stroke(Stroke::new(1.0_f32, t.text_faint));
    }
    ui.add(b)
}

/// A style button with its key in the bottom-right corner, as the desktop
/// ribbon shows `Pocket F4`: the label sits left of center so the key never
/// covers it.
pub fn key_button(ui: &mut egui::Ui, text: RichText, key: &str, width: f32) -> egui::Response {
    let t = tokens_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let vis = ui.style().interact(&resp);
        ui.painter().rect(rect, 4.0, vis.weak_bg_fill, vis.bg_stroke, egui::StrokeKind::Inside);
        let key_g = ui.painter().layout_no_wrap(key.to_string(), FontId::new(8.5, FontFamily::Proportional), t.text_muted);
        let kw = if key.is_empty() { 0.0 } else { key_g.size().x + 2.0 };
        let wt: egui::WidgetText = text.into();
        let g = wt.into_galley(ui, Some(egui::TextWrapMode::Truncate), (width - kw - 8.0).max(10.0), TextStyle::Button);
        let x = rect.min.x + ((width - kw) - g.size().x) / 2.0;
        ui.painter().galley(egui::pos2(x.max(rect.min.x + 4.0), rect.center().y - g.size().y / 2.0), g, t.text);
        if !key.is_empty() {
            let kp = rect.right_bottom() - egui::vec2(3.0, 2.0) - key_g.size();
            ui.painter().galley(kp, key_g, t.text_muted);
        }
    }
    resp
}

/// One ribbon group, wrapped onto the next row when it won't fit (its width
/// is remembered from the last frame), with a thin rule before it.
pub fn ribbon_group<R>(ui: &mut egui::Ui, id: &str, rule: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let key = egui::Id::new(("ribbon-group", id));
    let w = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
    let start_of_row = ui.cursor().min.x <= ui.max_rect().min.x + 1.0;
    // In a wrapping layout `available_width` is the whole row; what's left is this.
    let left = ui.max_rect().max.x - ui.cursor().min.x;
    if !start_of_row && w > 0.0 && left < w + if rule { 9.0 } else { 0.0 } {
        ui.end_row();
    }
    let at_start = ui.cursor().min.x <= ui.max_rect().min.x + 1.0;
    if rule && !at_start {
        group_rule(ui);
    }
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        add(ui)
    });
    let nw = r.response.rect.width();
    if (nw - w).abs() > 0.5 {
        // Measured for the first time (or it changed): lay out again with it.
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(key, nw));
    r.inner
}

/// The thin vertical rule between ribbon groups.
pub fn group_rule(ui: &mut egui::Ui) {
    let t = tokens_ui(ui);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 47.0), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range().shrink(4.0), Stroke::new(1.0_f32, t.border_soft));
}

/// What a document tab reported this frame.
pub struct TabResp {
    pub tab: egui::Response,
    pub close: bool,
}

/// A document tab in the desktop's pane-header look: the active one is the
/// blue bar with white text, the others a quiet gray strip. A lone tab
/// stretches to the full width.
pub fn doc_tab(ui: &mut egui::Ui, id: egui::Id, label: &str, active: bool, width: f32) -> TabResp {
    let t = tokens_ui(ui);
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::click());
    let close_rect = egui::Rect::from_center_size(egui::pos2(rect.max.x - 13.0, rect.center().y), egui::vec2(18.0, 18.0));
    let close = ui.interact(close_rect, id.with("close"), egui::Sense::click()).on_hover_text("Close");
    if ui.is_rect_visible(rect) {
        let (fill, fg) = if active {
            (t.accent, Color32::WHITE)
        } else if resp.hovered() {
            (t.hover_strong, t.text)
        } else {
            (t.surface_alt, t.text_secondary)
        };
        let p = ui.painter();
        p.rect_filled(rect, 0.0, fill);
        if !active {
            p.vline(rect.max.x - 0.5, rect.y_range(), Stroke::new(1.0_f32, t.border_soft));
        }
        let g = p.layout_no_wrap(label.to_string(), FontId::new(13.0, FontFamily::Proportional), fg);
        let clip = egui::Rect::from_min_max(rect.min, egui::pos2(close_rect.min.x - 4.0, rect.max.y));
        p.with_clip_rect(clip).galley(egui::pos2(rect.min.x + 14.0, rect.center().y - g.size().y / 2.0), g, fg);
        if close.hovered() {
            p.rect_filled(close_rect, 3.0, if active { Color32::from_white_alpha(46) } else { t.hover });
        }
        p.text(close_rect.center(), egui::Align2::CENTER_CENTER, "\u{d7}", FontId::new(15.0, FontFamily::Proportional), fg);
    }
    TabResp { tab: resp, close: close.clicked() }
}

// ---------- icons and the desktop ribbon's controls ----------

/// One rem in the desktop app's CSS, in points.
pub const REM: f32 = 16.0;
/// A ribbon row: `1.45rem`.
pub const ROW_H: f32 = 1.45 * REM;
/// The gap between a panel's two rows (`gap: 2px 3px`).
pub const ROW_GAP: f32 = 2.0;
pub const COL_GAP: f32 = 3.0;

fn icon_svg(name: &str) -> Option<&'static str> {
    crate::icons_data::ICONS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// The icon rasterized white at `px` pixels square (cached), to be tinted.
pub fn icon_texture(ctx: &egui::Context, name: &str, px: u32) -> Option<egui::TextureHandle> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(String, u32), Option<egui::TextureHandle>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (name.to_string(), px);
    if let Some(t) = cache.lock().ok()?.get(&key) {
        return t.clone();
    }
    let made = (|| {
        let svg = icon_svg(name)?;
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
        let mut pix = resvg::tiny_skia::Pixmap::new(px, px)?;
        let s = tree.size();
        let k = px as f32 / s.width().max(s.height());
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
        let img = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pix.data());
        Some(ctx.load_texture(format!("icon-{name}-{px}"), img, egui::TextureOptions::LINEAR))
    })();
    if let Ok(mut c) = cache.lock() {
        c.insert(key, made.clone());
    }
    made
}

/// Paint an icon `size` points square, centered at `center`, in `color`.
pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, size: f32, name: &str, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = (size * ppp).round().max(4.0) as u32;
    if let Some(t) = icon_texture(ui.ctx(), name, px) {
        let side = px as f32 / ppp;
        let rect = egui::Rect::from_center_size(center, egui::vec2(side, side));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(t.id(), rect, uv, color);
    }
}

/// The desktop ribbon's button face (`#ribbon button`): white, a 1 px
/// `--pmd-c-border`, 3 px corners; hover tints it, `aria-pressed` darkens it.
pub fn button_face(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, on: bool, enabled: bool) {
    let t = tokens_ui(ui);
    let fill = if on {
        if ui.visuals().dark_mode { Color32::from_white_alpha(40) } else { Color32::from_black_alpha(31) }
    } else if enabled && resp.hovered() {
        t.hover
    } else {
        t.bg
    };
    let base = if on { t.bg } else { fill };
    ui.painter().rect_filled(rect, 3.0, base);
    if on {
        ui.painter().rect_filled(rect, 3.0, fill);
    }
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
}

/// A square-ish icon button: `w` × `h` with the icon at `icon` points.
pub fn icon_btn(ui: &mut egui::Ui, name: &str, w: f32, h: f32, icon: f32, on: bool, enabled: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), sense);
    if ui.is_rect_visible(rect) {
        button_face(ui, rect, &resp, on, enabled);
        let col = if enabled { t.text } else { t.text.gamma_multiply(0.5) };
        paint_icon(ui, rect.center(), icon, name, col);
    }
    resp
}

/// A button with a text face (laid out by the caller), `w` × `h`.
pub fn text_btn(ui: &mut egui::Ui, job: egui::text::LayoutJob, w: f32, h: f32, on: bool) -> (egui::Response, egui::Rect) {
    let t = tokens_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        button_face(ui, rect, &resp, on, true);
        let g = ui.painter().layout_job(job);
        let p = rect.center() - g.size() / 2.0;
        ui.painter().galley(p, g, t.text);
    }
    (resp, rect)
}

/// A simple text format in the UI font.
pub fn fmt(size: f32, bold: bool, color: Color32) -> egui::TextFormat {
    egui::TextFormat { font_id: FontId::new(size, if bold { bold_family() } else { FontFamily::Proportional }), color, ..Default::default() }
}

/// A one-run layout job.
pub fn job(text: &str, f: egui::TextFormat) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    j.append(text, 0.0, f);
    j
}

/// Width a job needs, in points.
pub fn job_width(ui: &egui::Ui, j: &egui::text::LayoutJob) -> f32 {
    ui.painter().layout_job(j.clone()).size().x
}

/// The rule and spacing before a bordered ribbon panel (`margin-left:
/// .25rem; border-left: 1px; padding-left: .5rem`) after the section's
/// `.35rem` gap.
pub fn panel_rule(ui: &mut egui::Ui) {
    let t = tokens_ui(ui);
    let h = 2.0 * ROW_H + ROW_GAP;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(0.35 * REM + 0.25 * REM + 1.0 + 0.5 * REM, h), egui::Sense::hover());
    let x = rect.min.x + 0.6 * REM + 0.5;
    ui.painter().vline(x, rect.y_range(), Stroke::new(1.0_f32, t.border_soft));
}

/// The `.35rem` gap between unbordered ribbon clusters.
pub fn panel_gap(ui: &mut egui::Ui) {
    ui.add_space(0.35 * REM);
}

/// A dropdown arrow face (`.ribbon-color-arrow`): `w` wide, chevron icon.
pub fn chevron(ui: &egui::Ui, center: egui::Pos2) {
    let t = tokens_ui(ui);
    paint_icon(ui, center, 0.65 * REM, "chevron-down", t.text_secondary);
}

/// A ribbon dropdown button (`.ribbon-doc-menu-btn`): the label and a
/// chevron, `w` wide (0 = fit), opening `add` as a menu below it.
pub fn menu_btn<R>(ui: &mut egui::Ui, label: &str, w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<Option<R>> {
    let t = tokens_ui(ui);
    let j = job(label, fmt(0.78 * REM, false, t.text));
    let tw = job_width(ui, &j);
    let w = if w > 0.0 { w } else { tw + 0.25 * REM * 2.0 + 0.12 * REM + 0.65 * REM };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H), egui::Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), resp.id.with("popup"));
    if ui.is_rect_visible(rect) {
        button_face(ui, rect, &resp, open, true);
        let g = ui.painter().layout_job(j);
        let x = rect.min.x + 0.25 * REM;
        ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, t.text);
        chevron(ui, egui::pos2(rect.max.x - 0.25 * REM - 0.33 * REM, rect.center().y));
    }
    let inner = egui::Popup::menu(&resp).show(add).map(|r| r.inner);
    egui::InnerResponse::new(inner, resp)
}

/// The slim menu bar above the ribbon (the desktop app's native menu bar
/// on Windows and Linux): plain words that open menus.
pub fn menubar_item<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let t = tokens_ui(ui);
    let g = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), t.text);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 16.0, 22.0), egui::Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), resp.id.with("popup"));
    if open || resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, t.hover);
    }
    ui.painter().galley(rect.center() - g.size() / 2.0, g, t.text);
    egui::Popup::menu(&resp).show(add).map(|r| r.inner)
}

/// The key badge in a style button's bottom-right corner (`.ribbon-key`).
pub fn key_badge(ui: &egui::Ui, rect: egui::Rect, key: &str) {
    let t = tokens_ui(ui);
    let g = ui.painter().layout_no_wrap(key.to_string(), FontId::proportional(0.5 * REM), t.text_muted);
    let r = egui::Rect::from_min_size(rect.max - g.size() - egui::vec2(2.0, 1.0), g.size() + egui::vec2(1.0, 0.0));
    ui.painter().rect_filled(r, 1.0, t.bg.gamma_multiply(0.8));
    ui.painter().galley(r.min, g, t.text_muted);
}

/// A frameless icon button (the outline's search and close): a hover
/// wash, the icon in the secondary text color, filled while `on`.
pub fn flat_icon(ui: &mut egui::Ui, name: &str, size: f32, on: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 22.0), egui::Sense::click());
    if on || resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, if on { t.hover_strong } else { t.hover });
    }
    paint_icon(ui, rect.center(), size, name, if on || resp.hovered() { t.text } else { t.text_secondary });
    resp
}
