//! The app's chrome, styled after the desktop app's (`style.css`): the same
//! color tokens (`--pmd-c-*`, light and dark), the system UI font, white
//! bordered buttons with 4 px corners, a light-gray ribbon and status bar,
//! and the blue accent. The document's own look (fonts, sizes, page color)
//! is untouched: this is only the frame around it.

use cardmirror_core::app_theme::Theme;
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
    pub divider_faint: Color32,
    pub danger: Color32,
    pub warning: Color32,
    /// The speech document's bar.
    pub speech_bg: Color32,
    pub speech_border: Color32,
    pub speech_text: Color32,
    /// Tiles and boxes on the page (`--pmd-c-surface-soft`).
    pub surface_soft: Color32,
    /// Text on a filled accent button.
    pub on_accent: Color32,
    /// Where something being dragged will land: the line, the tint of the
    /// target and the outline of what is dragged (clear = the built-in
    /// see-through ones, in `drop_colors`).
    pub drop: Color32,
    pub drop_soft: Color32,
    pub drop_mid: Color32,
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
    divider_faint: hex(0xececec),
    danger: hex(0xcc0000),
    warning: hex(0xb45309),
    speech_bg: hex(0xfff3cd),
    speech_border: hex(0xffe69c),
    speech_text: hex(0x5a3e00),
    surface_soft: hex(0xfafafa),
    on_accent: Color32::WHITE,
    drop: hex(0x2867d8),
    drop_soft: Color32::TRANSPARENT,
    drop_mid: Color32::TRANSPARENT,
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
    link: hex(0x7ab0ff),
    divider_faint: hex(0x292929),
    danger: hex(0xef4444),
    warning: hex(0xf59e0b),
    speech_bg: hex(0x3a3220),
    speech_border: hex(0x6a5a30),
    speech_text: hex(0xffdd88),
    surface_soft: hex(0x1f1f1f),
    on_accent: Color32::WHITE,
    drop: hex(0x6b8fee),
    drop_soft: Color32::TRANSPARENT,
    drop_mid: Color32::TRANSPARENT,
};

/// The tokens for the theme the context is showing.
pub fn tokens(ctx: &egui::Context) -> Tokens {
    current(ctx.style().visuals.dark_mode)
}

pub fn tokens_ui(ui: &egui::Ui) -> Tokens {
    current(ui.visuals().dark_mode)
}

/// The interface colors Settings → Accessibility → Color overrides offers
/// (`CUSTOMIZABLE_COLOR_TOKENS`): the desktop's name, its label, and the
/// light theme's value.
pub const OVERRIDABLE: &[(&str, &str, &str)] = &[
    ("pmd-c-bg", "Background (page / panels / buttons)", "#ffffff"),
    ("pmd-c-bg-soft", "Off-white row background", "#f7f7f8"),
    ("pmd-c-surface", "Chrome surface (ribbon / status bar)", "#f3f3f3"),
    ("pmd-c-surface-alt", "Alt surface (editor viewport / code)", "#ececec"),
    ("pmd-c-border", "Button border", "#c8c8c8"),
    ("pmd-c-border-soft", "Chrome border (ribbon, nav)", "#d0d0d0"),
    ("pmd-c-divider", "Divider", "#e0e0e0"),
    ("pmd-c-divider-faint", "Faint divider", "#ececec"),
    ("pmd-c-text", "Body text", "#222222"),
    ("pmd-c-text-secondary", "Secondary text", "#555555"),
    ("pmd-c-text-muted", "Muted text", "#666666"),
    ("pmd-c-text-faint", "Faint text", "#888888"),
    ("pmd-c-hover", "Hover background", "#ebebeb"),
    ("pmd-c-hover-strong", "Selected / pressed background", "#e0e0e0"),
    ("pmd-c-accent", "Accent (primary)", "#2563eb"),
    ("pmd-c-accent-hover", "Accent hover", "#1d4ed8"),
    ("pmd-c-accent-soft", "Accent tint", "#e1e9fc"),
    ("pmd-c-warning", "Warning", "#b45309"),
    ("pmd-c-danger", "Danger (close)", "#cc0000"),
    ("pmd-c-speech-bg", "Speech-doc band background", "#fff3cd"),
    ("pmd-c-speech-border", "Speech-doc band border", "#ffe69c"),
    ("pmd-c-speech-text", "Speech-doc band text", "#5a3e00"),
    ("pmd-c-card-hover", "Card hover indicator", "#c0c0c0"),
    ("pmd-c-emphasis-box", "Emphasis box border", "#333333"),
    ("pmd-c-card-number", "Card number", "#1f4e9c"),
];

/// The colors in use: the built-in ones, the theme's over them, and the
/// person's own overrides over both.
struct Palette {
    light: Tokens,
    dark: Tokens,
    /// The toolbars' color fade, for light and for dark.
    wash: [Vec<Color32>; 2],
    grain: f32,
    theme: Theme,
    overrides: std::collections::BTreeMap<String, String>,
}

static PALETTE: std::sync::RwLock<Palette> = std::sync::RwLock::new(Palette { light: LIGHT, dark: DARK, wash: [Vec::new(), Vec::new()], grain: 0.0, theme: Theme { colors: Vec::new(), intensity: 0.5, grain: 0.0 }, overrides: std::collections::BTreeMap::new() });

pub fn current(dark: bool) -> Tokens {
    PALETTE.read().map_or(if dark { DARK } else { LIGHT }, |p| if dark { p.dark } else { p.light })
}

/// The system asks for less motion (macOS: Accessibility → Display →
/// Reduce motion). Read once a few seconds.
pub fn os_reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        static AT: AtomicU64 = AtomicU64::new(0);
        static ON: AtomicBool = AtomicBool::new(false);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if now.saturating_sub(AT.load(Ordering::Relaxed)) >= 5 {
            AT.store(now, Ordering::Relaxed);
            let on = objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
            ON.store(on, Ordering::Relaxed);
        }
        ON.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Use this theme and these overrides from now on (the app calls it with
/// its settings). True when that changed anything.
pub fn set_colors(ctx: &egui::Context, theme: &Theme, map: &std::collections::BTreeMap<String, String>) -> bool {
    if PALETTE.read().is_ok_and(|p| p.theme == *theme && p.overrides == *map) {
        return false;
    }
    let Ok(mut p) = PALETTE.write() else { return false };
    p.theme = theme.clone();
    p.overrides = map.clone();
    p.grain = if theme.colors.is_empty() { 0.0 } else { theme.grain as f32 };
    for dark in [false, true] {
        let mut t = if dark { DARK } else { LIGHT };
        let made = cardmirror_core::app_theme::generate(theme, dark).unwrap_or_default();
        for (k, [r, g, b]) in &made.tokens {
            if let Some(slot) = slot(&mut t, k) {
                *slot = Color32::from_rgb(*r, *g, *b);
            }
        }
        if made.tokens.contains_key("accent") {
            t.accent_soft = mix(t.accent, t.bg, if dark { 0.18 } else { 0.12 });
        }
        for (k, v) in map {
            if let (Some(c), Some(slot)) = (crate::display::hex(v), k.strip_prefix("pmd-c-").and_then(|k| slot(&mut t, k))) {
                *slot = c;
            }
        }
        p.wash[usize::from(dark)] = made.wash.iter().map(|[r, g, b]| Color32::from_rgb(*r, *g, *b)).collect();
        if dark { p.dark = t } else { p.light = t }
    }
    let (light, dark) = (p.light, p.dark);
    drop(p);
    ctx.set_visuals_of(egui::Theme::Light, visuals(&light, false));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&dark, true));
    true
}

fn slot<'a>(t: &'a mut Tokens, name: &str) -> Option<&'a mut Color32> {
    Some(match name {
        "bg" => &mut t.bg,
        "bg-soft" => &mut t.bg_soft,
        "surface" => &mut t.surface,
        "surface-soft" => &mut t.surface_soft,
        "surface-alt" => &mut t.surface_alt,
        "border" => &mut t.border,
        "border-soft" => &mut t.border_soft,
        "divider" => &mut t.divider,
        "divider-faint" => &mut t.divider_faint,
        "text" => &mut t.text,
        "text-secondary" => &mut t.text_secondary,
        "text-muted" => &mut t.text_muted,
        "text-faint" => &mut t.text_faint,
        "text-on-accent" => &mut t.on_accent,
        "hover" => &mut t.hover,
        "hover-strong" => &mut t.hover_strong,
        "accent" => &mut t.accent,
        "accent-hover" => &mut t.accent_hover,
        "accent-soft" => &mut t.accent_soft,
        "drop" => &mut t.drop,
        "drop-soft" => &mut t.drop_soft,
        "drop-mid" => &mut t.drop_mid,
        "warning" => &mut t.warning,
        "danger" => &mut t.danger,
        "speech-bg" => &mut t.speech_bg,
        "speech-border" => &mut t.speech_border,
        "speech-text" => &mut t.speech_text,
        _ => return None,
    })
}

/// Theme colors are on.
pub fn themed() -> bool {
    PALETTE.read().is_ok_and(|p| !p.theme.colors.is_empty())
}

/// The title bar in the interface's colors (`title-bar.ts`).
pub fn title_bar(dark: bool, follows: bool) -> crate::os::TitleBar {
    let t = current(dark);
    let rgb = |c: Color32| [c.r(), c.g(), c.b()];
    let (wash, grain) = PALETTE.read().map(|p| (p.wash[usize::from(dark)].iter().map(|c| rgb(*c)).collect(), (p.grain * 100.0).round() as u32)).unwrap_or_default();
    crate::os::TitleBar { surface: rgb(t.surface), text: rgb(t.text), dark, follows, wash, grain }
}

/// How strongly film grain changes what is under it, at full strength.
const GRAIN: f32 = 0.34;

/// Grey noise around the middle, as the desktop's: one value a pixel.
pub fn noise() -> impl Iterator<Item = f32> {
    let mut x = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::from_fn(move || {
        let mut sum = 0.0;
        for _ in 0..4 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            sum += (x >> 40) as f32 / (1 << 24) as f32;
        }
        Some((0.5 + (sum / 4.0 - 0.5) * 1.45).clamp(0.0, 1.0))
    })
}

/// What a grain value paints: black or white, see-through, which over a
/// color gives the same as the desktop's hard-light blend.
pub fn grain_pixel(n: f32, amount: f32) -> [u8; 4] {
    let a = (GRAIN * amount * (2.0 * n - 1.0).abs() * 255.0).round() as u8;
    let v = if n < 0.5 { 0 } else { 255 };
    [v, v, v, a]
}

/// The theme's color fade over a toolbar (`rect`), lined up with the window,
/// and its grain where asked. Nothing without a theme.
pub fn paint_wash(ui: &egui::Ui, rect: egui::Rect, grain: bool) {
    let Ok(p) = PALETTE.read() else { return };
    let across = ui.ctx().screen_rect().x_range();
    let painter = ui.painter().with_clip_rect(rect);
    let stops = &p.wash[usize::from(ui.visuals().dark_mode)];
    if stops.len() > 1 {
        let mut m = egui::Mesh::default();
        for (i, c) in stops.iter().enumerate() {
            let x = across.min + across.span() * i as f32 / (stops.len() - 1) as f32;
            m.colored_vertex(egui::pos2(x, rect.min.y), *c);
            m.colored_vertex(egui::pos2(x, rect.max.y), *c);
            let n = 2 * i as u32;
            if i > 0 {
                m.add_triangle(n - 2, n - 1, n);
                m.add_triangle(n - 1, n, n + 1);
            }
        }
        painter.add(m);
    }
    if grain && p.grain > 0.0 {
        let step = (p.grain * 100.0).round() as u32;
        paint_grain(&painter, rect, step, [(rect.min.x, Color32::WHITE), (rect.center().x, Color32::WHITE), (rect.max.x, Color32::WHITE)]);
    }
}

/// Grain on the home screen: in the margins beside the content column only,
/// fading out towards it.
pub fn paint_home_grain(ui: &egui::Ui) {
    let grain = PALETTE.read().map_or(0.0, |p| p.grain);
    let (r, step) = (ui.clip_rect(), (grain * 100.0).round() as u32);
    if step == 0 {
        return;
    }
    let c = r.center().x;
    for side in [-1.0, 1.0] {
        let x = |d: f32| c + side * d;
        let edge = if side < 0.0 { r.min.x } else { r.max.x };
        paint_grain(ui.painter(), r, step, [(edge, Color32::WHITE), (x(488.0), Color32::WHITE), (x(376.0), Color32::TRANSPARENT)]);
    }
}

/// Grain across `rect`, as strong at each of three x positions as its tint.
fn paint_grain(painter: &egui::Painter, rect: egui::Rect, step: u32, at: [(f32, Color32); 3]) {
    const N: usize = 256;
    let ctx = painter.ctx();
    let id = egui::Id::new("theme-grain");
    let kept = ctx.data(|d| d.get_temp::<(u32, egui::TextureHandle)>(id)).filter(|k| k.0 == step);
    let (_, tex) = kept.unwrap_or_else(|| {
        let px = noise().take(N * N).flat_map(|n| grain_pixel(n, step as f32 / 100.0)).collect::<Vec<_>>();
        let options = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::NEAREST };
        let made = (step, ctx.load_texture("theme-grain", egui::ColorImage::from_rgba_unmultiplied([N, N], &px), options));
        ctx.data_mut(|d| d.insert_temp(id, made.clone()));
        made
    });
    let k = painter.pixels_per_point() / N as f32;
    let mut m = egui::Mesh::with_texture(tex.id());
    for (i, (x, color)) in at.into_iter().enumerate() {
        for y in [rect.min.y, rect.max.y] {
            let pos = egui::pos2(x, y);
            m.vertices.push(egui::epaint::Vertex { pos, uv: (pos.to_vec2() * k).to_pos2(), color });
        }
        let n = 2 * i as u32;
        if i > 0 {
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n, n + 1);
        }
    }
    painter.add(m);
}

/// An overridden color by its desktop name, if one is set.
pub fn override_color(name: &str) -> Option<Color32> {
    PALETTE.read().ok()?.overrides.get(name).and_then(|h| crate::display::hex(h))
}

/// The UI font's bold face (egui's `strong()` only changes the color).
pub fn bold_family() -> FontFamily {
    FontFamily::Name(crate::fonts::UI_BOLD.into())
}

/// The UI font at CSS weight 700 (`bold_family` is 600).
pub fn heavy_family() -> FontFamily {
    FontFamily::Name(crate::fonts::UI_HEAVY.into())
}

/// Which lines a text has, for [`text_lines`].
#[derive(Clone, Copy, Default)]
pub struct TextLines {
    /// 1, or 2 for `underline double`.
    pub under: u8,
    pub strike: bool,
    /// `text-underline-offset`; None = the font's own.
    pub offset: Option<f32>,
}

/// Underline and strike a laid-out text of `size` at `at`, where Chromium
/// draws them, broken around the descenders they cross.
pub fn text_lines(p: &egui::Painter, at: egui::Pos2, g: &egui::Galley, size: f32, color: Color32, lines: TextLines) {
    use egui::emath::GuiRounding as _;
    let ppp = p.pixels_per_point();
    let (gap, w) = egui::epaint::text::css_underline(size);
    let first = lines.offset.unwrap_or(gap);
    let mut tops = Vec::new();
    if lines.under > 0 {
        tops.push(first);
    }
    if lines.under > 1 {
        let y = first + size / 10.0 + 1.0;
        tops.push(if lines.offset.is_some() { y.ceil() } else { y.round() });
    }
    for row in &g.rows {
        let Some(end) = row.glyphs.iter().rposition(|g| !g.chr.is_whitespace() && !(g.chr == '\u{4E00}' && g.advance_width < 6.0)) else { continue };
        let glyphs = &row.glyphs[..=end];
        let (x, base) = (at.x + row.pos.x, at.y + row.pos.y + glyphs[0].pos.y);
        let draw = |a: f32, b: f32, y: f32| {
            if b > a {
                let y = y.round_to_pixels(ppp);
                p.rect_filled(egui::Rect::from_min_max(egui::pos2((x + a).round_to_pixels(ppp), y), egui::pos2((x + b).round_to_pixels(ppp), y + w)), 0.0, color);
            }
        };
        for top in &tops {
            let mut from = glyphs[0].pos.x;
            for g in glyphs {
                let [a, b] = g.css_ink;
                // With an offset of its own, Chromium draws the line whole.
                if b > a && lines.offset.is_none() {
                    draw(from, g.pos.x + a - w, base + top);
                    from = g.pos.x + b + w;
                }
            }
            draw(from, glyphs[end].max_x(), base + top);
        }
        if lines.strike {
            let up = (glyphs[0].font_ascent.round() / 3.0 + size / 20.0).round();
            draw(glyphs[0].pos.x, glyphs[end].max_x(), base - up);
        }
    }
}

/// The UI font at weight 400 or 700, upright or italic.
pub fn ui_face(heavy: bool, italic: bool) -> FontFamily {
    use crate::fonts as f;
    match (heavy, italic) {
        (false, false) => FontFamily::Proportional,
        (true, false) => heavy_family(),
        (false, true) => FontFamily::Name(f::UI_ITALIC.into()),
        (true, true) => FontFamily::Name(f::UI_HEAVY_ITALIC.into()),
    }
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
    v.window_highlight_topmost = false;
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
    ctx.set_visuals_of(egui::Theme::Light, visuals(&current(false), false));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&current(true), true));
    ctx.all_styles_mut(|s| {
        // Pop-ups and questions appear at once, as the desktop's do.
        s.animation_time = 0.0;
        s.text_styles = [
            (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(17.0, bold_family())),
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
    // `.pmd-home-section-title`: 12.8 px, semibold, muted, uppercase, spaced.
    ui.label(bold(spaced.trim_end()).size(12.8).color(t.text_muted))
}

/// A link-like text button with no frame (the home screen's "Settings", "Clear").
pub fn text_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let t = tokens_ui(ui);
    let r = quiet_btn(ui, text, 12.5, t.text_secondary, t.text);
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
        // `.pmd-home-action`: 10 px corners, a soft fill and border, 20 x 17.6 px
        // padding, a 16 px semibold title over a 13 px muted line.
        let hot = enabled && resp.hovered();
        let fill = if hot { t.hover } else { t.surface_soft };
        let stroke = if hot { t.border } else { t.border_soft };
        let p = ui.painter();
        p.rect(rect, 10.0, fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
        let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let inner = rect.shrink2(egui::vec2(17.6, 20.0));
        let title_g = p.layout(title.to_string(), FontId::new(16.0, bold_family()), fade(t.text), inner.width());
        let sub_g = p.layout(sub.to_string(), FontId::new(13.1, FontFamily::Proportional), fade(t.text_muted), inner.width());
        let th = title_g.size().y;
        p.galley(inner.min, title_g, t.text);
        p.galley(inner.min + egui::vec2(0.0, th + 4.0), sub_g, t.text_muted);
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
            (t.accent, t.on_accent)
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
/// Classic icons (`iconSet: classic`): the desktop's emoji / text glyph per icon.
pub const CLASSIC: &[(&str, &str)] = &[
    ("open", "\u{1f4c2}"),
    ("new", "\u{1f195}"),
    ("save", "\u{1f4be}"),
    ("autosave", "\u{23f1}"),
    ("paragraph-integrity", "\u{b6}"),
    ("mic", "\u{1f3a4}"),
    ("speech-mark", "\u{1f4cc}"),
    ("send-cursor", "\u{27a4}"),
    ("send-end", "\u{2913}"),
    ("search", "\u{1f50d}"),
    ("tag", "\u{1f3f7}"),
    ("manage", "\u{1f5c2}"),
    ("add", "\u{2795}"),
    ("highlight", "\u{270e}"),
    ("shading", "\u{1faa3}"),
    ("image", "\u{1f5bc}"),
    ("settings", "\u{2699}"),
    ("home", "\u{1f3e0}"),
    ("close", "\u{d7}"),
    ("plus", "+"),
    ("reset", "\u{21ba}"),
    ("undo", "\u{21b6}"),
    ("redo", "\u{21b7}"),
    ("arrow-up", "\u{2191}"),
    ("arrow-down", "\u{2193}"),
    ("chevron-up", "\u{25b4}"),
    ("chevron-down", "\u{25be}"),
    ("chevron-left", "\u{25c0}"),
    ("chevron-right", "\u{25b6}"),
    ("expand", "\u{26f6}"),
    ("minimize", "\u{2b77}"),
    ("minus", "\u{2212}"),
    ("read-mode", "\u{1f441}"),
    ("nav-toggle", "\u{2630}"),
    ("auto-scroll", "\u{23ec}"),
    ("three-pane", "\u{25a5}"),
    ("shelf", "\u{2630}"),
    ("grip", "\u{283f}"),
    ("comments", "\u{1f4ac}"),
    ("shortcuts", "\u{1f4d6}"),
    ("timer", "\u{23f1}"),
    ("link", "\u{1f517}"),
    ("link-broken", "\u{26d3}\u{1f4a5}"),
    ("flashcard", "\u{1f393}"),
    ("note", "\u{1f4dd}"),
    ("edit", "\u{270e}"),
    ("ai", "\u{2728}"),
    ("star-filled", "\u{2605}"),
    ("star", "\u{2b50}"),
    ("bookmark", "\u{1f516}"),
    ("flag", "\u{1f6a9}"),
    ("bold", "B"),
    ("italic", "I"),
    ("underline", "U"),
    ("list", "\u{2263}"),
    ("check", "\u{2713}"),
    ("heart", "\u{2665}"),
    ("trash", "\u{1f5d1}"),
    ("copy", "\u{29c9}"),
    ("download", "\u{2913}"),
    ("upload", "\u{2912}"),
    ("printer", "\u{1f5a8}"),
    ("bell", "\u{1f514}"),
    ("zap", "\u{26a1}"),
    ("lightbulb", "\u{1f4a1}"),
    ("scissors", "\u{2702}"),
    ("rocket", "\u{1f680}"),
    ("target", "\u{1f3af}"),
    ("globe", "\u{1f310}"),
    ("calendar", "\u{1f4c5}"),
    ("mail", "\u{2709}"),
    ("camera", "\u{1f4f7}"),
    ("music", "\u{1f3b5}"),
    ("shield", "\u{1f6e1}"),
    ("lock", "\u{1f512}"),
    ("key", "\u{1f511}"),
    ("sun", "\u{2600}"),
    ("moon", "\u{1f319}"),
    ("smile", "\u{1f642}"),
    ("thumbs-up", "\u{1f44d}"),
    ("trophy", "\u{1f3c6}"),
    ("gift", "\u{1f381}"),
    ("send", "\u{1f4e4}"),
    ("puzzle", "\u{1f9e9}"),
    ("palette", "\u{1f3a8}"),
    ("megaphone", "\u{1f4e3}"),
    ("filter", "\u{23f3}"),
    ("tool", "\u{1f527}"),
    ("pin", "\u{1f4cd}"),
    ("book", "\u{1f4d6}"),
    ("coins", "\u{1fa99}"),
    ("archive", "\u{1f5c4}"),
    ("block", "\u{1f6ab}"),
    ("infinity", "\u{221e}"),
    ("anchor", "\u{2693}"),
    ("hash", "#"),
    ("compass", "\u{1f9ed}"),
];

static COLOR_VISION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The color-vision friendly palette is on (`colorVisionFriendly`).
/// A match and the current one's fill and outline, wherever text is searched
/// (`--pmd-c-find-match*`).
pub struct FindColors {
    pub hit: Color32,
    pub current: Color32,
    pub outline: Color32,
}

pub fn find_colors() -> FindColors {
    let c = |name: &str, [r, g, b, a]: [u8; 4]| override_color(name).unwrap_or(Color32::from_rgba_unmultiplied(r, g, b, a));
    if color_vision() {
        FindColors { hit: c("pmd-c-find-match", [240, 228, 66, 128]), current: c("pmd-c-find-match-current", [213, 94, 0, 128]), outline: Color32::from_rgba_unmultiplied(140, 60, 0, 178) }
    } else {
        FindColors { hit: c("pmd-c-find-match", [255, 235, 59, 115]), current: c("pmd-c-find-match-current", [255, 165, 0, 140]), outline: Color32::from_rgba_unmultiplied(180, 100, 0, 178) }
    }
}

impl FindColors {
    /// `line`: draw the current match's outline.
    pub fn paint(&self, p: &egui::Painter, r: egui::Rect, current: bool, fill: bool, line: bool) {
        if fill {
            p.rect_filled(r, 2.0, if current { self.current } else { self.hit });
        }
        if current && line {
            p.rect_stroke(r, 2.0, egui::Stroke::new(1.0_f32, self.outline), egui::StrokeKind::Outside);
        }
    }
}

pub fn color_vision() -> bool {
    COLOR_VISION.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_color_vision(on: bool) {
    COLOR_VISION.store(on, std::sync::atomic::Ordering::Relaxed);
}

static CLASSIC_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Draw the classic glyphs instead of the line icons (`iconSet`).
pub fn set_classic_icons(on: bool) {
    CLASSIC_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, size: f32, name: &str, color: Color32) {
    if CLASSIC_ON.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some((_, g)) = CLASSIC.iter().find(|(n, _)| *n == name) {
            ui.painter().text(center, egui::Align2::CENTER_CENTER, *g, egui::FontId::proportional(size * 0.95), color);
            return;
        }
    }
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
    // As in the desktop's style sheet, the hover color wins over the pressed one.
    let on = on && !(enabled && resp.hovered());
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

/// A split button's face: one border around both halves, each with its own
/// hover and pressed tint (its rectangle, hovered, pressed).
pub fn split_face(ui: &egui::Ui, rect: egui::Rect, halves: [(egui::Rect, bool, bool); 2]) {
    let t = tokens_ui(ui);
    let p = ui.painter();
    p.rect_filled(rect, 3.0, t.bg);
    for (r, hovered, on) in halves {
        if on || hovered {
            p.rect_filled(r.intersect(rect), 3.0, if on { t.hover_strong } else { t.hover });
        }
    }
    p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
}

/// A button with a fill of its own. egui paints a `.fill()` whether or not the
/// pointer is on it, so the fill goes in as the style's color instead, with a
/// hover color to match (`:hover` in the desktop's style sheet).
pub fn fill_btn(ui: &mut egui::Ui, enabled: bool, b: egui::Button<'_>, fill: Color32) -> egui::Response {
    let t = tokens_ui(ui);
    let over = if fill == t.bg || fill == Color32::TRANSPARENT {
        t.hover
    } else if fill == t.accent {
        t.accent_hover
    } else if fill.a() < 255 {
        // A tint of the text color (`color-mix(currentColor 14%)`): about twice it.
        fill.gamma_multiply(1.85)
    } else {
        mix(fill, if ui.visuals().dark_mode { Color32::WHITE } else { Color32::BLACK }, 0.88)
    };
    let old = ui.style().clone();
    let w = &mut ui.style_mut().visuals.widgets;
    for (v, c) in [(&mut w.noninteractive, fill), (&mut w.inactive, fill), (&mut w.hovered, over), (&mut w.active, over), (&mut w.open, over)] {
        v.weak_bg_fill = c;
    }
    let r = ui.add_enabled(enabled, b);
    ui.set_style(old);
    r
}

/// Words with no frame that darken under the pointer (a dialog's ×, the home
/// screen's links).
pub fn quiet_btn(ui: &mut egui::Ui, text: &str, size: f32, color: Color32, over: Color32) -> egui::Response {
    let old = ui.style().clone();
    let v = &mut ui.style_mut().visuals;
    v.override_text_color = None;
    v.widgets.inactive.fg_stroke.color = color;
    v.widgets.hovered.fg_stroke.color = over;
    v.widgets.active.fg_stroke.color = over;
    let r = ui.add(egui::Button::new(RichText::new(text).size(size)).frame(false));
    ui.set_style(old);
    r
}

/// One line of clickable words (when `can`), underlined and in `over` under
/// the pointer.
pub fn link_label(ui: &mut egui::Ui, text: RichText, color: Color32, over: Color32, can: bool) -> egui::Response {
    let sense = if can { egui::Sense::click() } else { egui::Sense::hover() };
    let (pos, galley, r) = egui::Label::new(text).truncate().selectable(false).sense(sense).layout_in_ui(ui);
    let on = can && r.hovered();
    let color = if on { over } else { color };
    let line = galley.rows.first().and_then(|row| row.glyphs.first().map(|g| (pos.y + row.pos.y + g.pos.y + 1.5, pos.x + row.pos.x + row.size.x)));
    ui.painter().galley_with_override_text_color(pos, galley, color);
    if let (true, Some((y, end))) = (on, line) {
        ui.painter().hline(pos.x..=end, y, Stroke::new(1.0_f32, color));
    }
    if can { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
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
    panel_rule_at(ui, 0.25, 0.5);
}

/// The same with its own margin and padding, in rem.
pub fn panel_rule_at(ui: &mut egui::Ui, margin: f32, pad: f32) {
    let t = tokens_ui(ui);
    let h = 2.0 * ROW_H + ROW_GAP;
    let (rect, _) = ui.allocate_exact_size(egui::vec2((0.35 + margin + pad) * REM + 1.0, h), egui::Sense::hover());
    let x = rect.min.x + (0.35 + margin) * REM + 0.5;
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
    let w = if w > 0.0 { w } else { tw + 0.25 * REM * 2.0 + 0.12 * REM + 0.65 * REM + 2.2 };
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

/// A document title bar's colors: the document in use is blue, the speech
/// document cream, any other the ribbon's gray.
#[derive(Clone, Copy)]
pub struct ChipLook {
    pub fill: Color32,
    pub line: Color32,
    pub name: Color32,
    pub glyph: Color32,
    pub hover: Color32,
    pub pressed: Color32,
}

pub fn chip_look(ui: &egui::Ui, focused: bool, speech: bool) -> ChipLook {
    let t = tokens_ui(ui);
    if speech {
        ChipLook { fill: t.speech_bg, line: t.speech_border, name: t.speech_text, glyph: t.text_muted, hover: t.text, pressed: t.speech_border }
    } else if focused {
        ChipLook { fill: t.accent, line: t.border_soft, name: t.on_accent, glyph: t.on_accent, hover: Color32::BLACK, pressed: Color32::from_white_alpha(46) }
    } else {
        ChipLook { fill: t.surface, line: t.border_soft, name: t.text, glyph: t.text_muted, hover: t.text, pressed: t.hover_strong }
    }
}

/// An 18 px button in a document title bar.
pub fn chip_btn(ui: &mut egui::Ui, name: &str, on: bool, look: &ChipLook) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if on {
            ui.painter().rect_filled(rect, 3.0, look.pressed);
        }
        let fg = if !resp.hovered() { look.glyph } else if name == "close" { tokens_ui(ui).danger } else { look.hover };
        paint_icon(ui, rect.center(), if name == "close" { 15.2 } else { 14.4 }, name, fg);
    }
    resp
}

// ---------------------------------------------------------------------------
// Settings rows, after the desktop's `.pmd-settings-row`: a bold title over a
// full-width grey description, the control at the right edge (or, for a set of
// choices, a segmented control under the text), a hairline between rows.
//
// Search: while the dialog's search box has text, a row shows only if its
// title, description or section name contains it, and a section's heading is
// drawn only above its first matching row.

fn st_id(k: &str) -> egui::Id {
    egui::Id::new(("settings-search", k))
}

/// The current search (lowercased), or empty.
pub fn settings_query(ctx: &egui::Context) -> String {
    ctx.data(|d| d.get_temp::<String>(st_id("q"))).unwrap_or_default()
}

pub fn set_settings_query(ctx: &egui::Context, q: &str) {
    ctx.data_mut(|d| d.insert_temp(st_id("q"), q.trim().to_lowercase()));
}

/// Sections that had a matching row in this frame's indexing pass.
pub fn settings_hits(ctx: &egui::Context) -> std::collections::HashSet<String> {
    ctx.data(|d| d.get_temp::<std::collections::HashSet<String>>(st_id("hits"))).unwrap_or_default()
}

/// Start a pass over the settings: forget the section and pending heading;
/// `index` also clears the hit list it is about to fill.
pub fn settings_begin_pass(ctx: &egui::Context, index: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(st_id("section"), String::new());
        d.insert_temp::<Option<String>>(st_id("pending"), None);
        if index {
            d.insert_temp(st_id("hits"), std::collections::HashSet::<String>::new());
        }
    });
}

fn draw_setting_head(ui: &mut egui::Ui, name: &str) -> egui::Response {
    // `.pmd-settings-section-title`: 13.6 px semibold muted capitals.
    let t = tokens_ui(ui);
    ui.add_space(12.0);
    let spaced: String = name.to_uppercase().chars().flat_map(|c| [c, '\u{200A}']).collect();
    let r = ui.label(bold(spaced.trim_end()).size(13.6).color(t.text_muted));
    r
}

/// A section heading (`WORKSPACE`, ...). Returns its response when drawn now
/// (not while searching, when it waits for the section's first match).
pub fn setting_head(ui: &mut egui::Ui, name: &str) -> Option<egui::Response> {
    let ctx = ui.ctx().clone();
    ctx.data_mut(|d| d.insert_temp(st_id("section"), name.to_string()));
    if settings_query(&ctx).is_empty() {
        Some(draw_setting_head(ui, name))
    } else {
        ctx.data_mut(|d| d.insert_temp(st_id("pending"), Some(name.to_string())));
        None
    }
}

/// While searching, matching rows are drawn into a results column (this
/// target) and everything else in the sections is drawn nowhere.
#[derive(Clone)]
struct ResultsTarget {
    layer: egui::LayerId,
    origin: egui::Pos2,
    width: f32,
    clip: egui::Rect,
    y: f32,
}

/// Start the results column at `ui`'s cursor (search render pass).
pub fn settings_results_begin(ui: &egui::Ui) {
    let t = ResultsTarget { layer: ui.layer_id(), origin: ui.cursor().min, width: ui.available_width(), clip: ui.clip_rect(), y: 0.0 };
    ui.ctx().data_mut(|d| d.insert_temp(st_id("target"), Some(t)));
}

/// End the results column, reserving its height in `ui`.
pub fn settings_results_end(ui: &mut egui::Ui) {
    let t: Option<ResultsTarget> = ui.ctx().data_mut(|d| d.get_temp::<Option<ResultsTarget>>(st_id("target")).flatten());
    ui.ctx().data_mut(|d| d.insert_temp::<Option<ResultsTarget>>(st_id("target"), None));
    if let Some(t) = t {
        ui.allocate_space(egui::vec2(t.width, t.y));
    }
}

/// Draw with `f` into the results column when there is one, else into `ui`.
fn with_target<R>(ui: &mut egui::Ui, key: &str, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let target: Option<ResultsTarget> = ctx.data(|d| d.get_temp::<Option<ResultsTarget>>(st_id("target")).flatten());
    match target {
        Some(mut t) => {
            let rect = egui::Rect::from_min_size(t.origin + egui::vec2(0.0, t.y), egui::vec2(t.width, 100_000.0));
            let mut out = egui::Ui::new(ctx.clone(), ui.id().with(("settings-result", key)), egui::UiBuilder::new().layer_id(t.layer).max_rect(rect).layout(egui::Layout::top_down(egui::Align::LEFT)));
            out.set_clip_rect(t.clip);
            out.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            let r = f(&mut out);
            t.y += out.min_rect().height() + 4.0;
            ctx.data_mut(|d| d.insert_temp(st_id("target"), Some(t)));
            r
        }
        None => f(ui),
    }
}

/// Go on with a section after another one was drawn in the middle of it
/// (its heading is not drawn again).
pub fn setting_resume(ui: &mut egui::Ui, name: &str) {
    ui.ctx().data_mut(|d| d.insert_temp(st_id("section"), name.to_string()));
}

/// Whether a row shows under the current search (drawing its section's
/// heading first if it is the section's first match).
fn row_visible(ui: &mut egui::Ui, title: &str, desc: &str) -> bool {
    let ctx = ui.ctx().clone();
    let q = settings_query(&ctx);
    if q.is_empty() {
        if ctx.data(|d| d.get_temp::<String>(st_id("goto"))).is_some_and(|g| g == title) {
            ctx.data_mut(|d| d.remove::<String>(st_id("goto")));
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
        return true;
    }
    let section: String = ctx.data(|d| d.get_temp(st_id("section"))).unwrap_or_default();
    let hit = title.to_lowercase().contains(&q) || desc.to_lowercase().contains(&q) || section.to_lowercase().contains(&q);
    if hit {
        let mut hits = settings_hits(&ctx);
        if hits.insert(section) {
            ctx.data_mut(|d| d.insert_temp(st_id("hits"), hits));
        }
        let pending: Option<String> = ctx.data_mut(|d| d.get_temp::<Option<String>>(st_id("pending")).flatten());
        if let Some(h) = pending {
            ctx.data_mut(|d| d.insert_temp::<Option<String>>(st_id("pending"), None));
            with_target(ui, &format!("head-{h}"), |ui| draw_setting_head(ui, &h));
        }
    }
    hit
}

fn setting_text(ui: &mut egui::Ui, w: f32, title: &str, desc: Option<&str>) {
    let t = tokens_ui(ui);
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add(egui::Label::new(RichText::new(title).size(15.2).color(t.text).family(bold_family())).wrap());
        if let Some(d) = desc.filter(|d| !d.is_empty()) {
            ui.add(egui::Label::new(RichText::new(d).size(13.6).color(t.text_muted).line_height(Some(19.0))).wrap());
        }
    });
}

fn setting_rule(ui: &mut egui::Ui) {
    ui.add_space(12.0);
    let r = ui.max_rect();
    let col = if ui.visuals().dark_mode { hex(0x292929) } else { hex(0xececec) };
    ui.painter().hline(r.x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, col));
    ui.add_space(1.0);
}

/// A row with its control at the right edge, at the control's own width
/// (measured last frame).
pub fn setting_row<R>(ui: &mut egui::Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if !row_visible(ui, title, desc.unwrap_or("")) {
        return None;
    }
    with_target(ui, title, |ui| setting_row_in(ui, title, desc, control))
}

fn setting_row_in<R>(ui: &mut egui::Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let id = ui.id().with(("setting-row-w", title));
    let w = ui.available_width();
    let known: Option<f32> = ui.data(|d| d.get_temp(id));
    let ctl_w = known.unwrap_or(260.0).clamp(16.0, (w * 0.6).max(16.0));
    ui.add_space(12.0);
    let (out, used) = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            setting_text(ui, (w - ctl_w - 16.0).max(80.0), title, desc);
            let r = ui.allocate_ui_with_layout(egui::vec2(ctl_w, 0.0), egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                control(ui)
            });
            (r.inner, r.response.rect.width())
        })
        .inner;
    if known.is_none_or(|k| (k - used).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
    setting_rule(ui);
    Some(out)
}

/// A row whose control is a set of choices: drawn under the text as a
/// segmented control (`.pmd-theme-editor`), the chosen segment in the accent.
pub fn setting_block<R>(ui: &mut egui::Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if !row_visible(ui, title, desc.unwrap_or("")) {
        return None;
    }
    with_target(ui, title, |ui| setting_block_in(ui, title, desc, control))
}

fn setting_block_in<R>(ui: &mut egui::Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let w = ui.available_width();
    ui.add_space(12.0);
    setting_text(ui, w, title, desc);
    ui.add_space(6.0);
    let out = segmented(ui, control);
    setting_rule(ui);
    Some(out)
}

/// The joined buttons of a segmented control.
pub fn segmented<R>(ui: &mut egui::Ui, control: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = tokens_ui(ui);
        ui.scope(|ui| {
            let v = ui.visuals_mut();
            v.selection.bg_fill = t.accent;
            v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
            for wv in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
                wv.corner_radius = CornerRadius::ZERO;
            }
            v.widgets.hovered.weak_bg_fill = t.hover;
            ui.spacing_mut().button_padding = egui::vec2(11.0, 4.0);
            egui::Frame::new()
                .stroke(Stroke::new(1.0_f32, t.border))
                .corner_radius(CornerRadius::same(4))
                .fill(t.bg)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        control(ui)
                    })
                    .inner
                })
                .inner
        })
        .inner
}

/// The desktop's checkbox: 16 px, 3 px corners; checked = accent fill with a
/// white tick, unchecked = a bordered box.
pub fn checkbox(ui: &mut egui::Ui, v: &mut bool) -> egui::Response {
    let t = tokens_ui(ui);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    if resp.clicked() {
        *v = !*v;
        resp.mark_changed();
    }
    let b = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
    if *v {
        ui.painter().rect_filled(b, 3.0, if resp.hovered() { t.accent_hover } else { t.accent });
        let p = |x: f32, y: f32| egui::pos2(b.min.x + x * b.width(), b.min.y + y * b.height());
        ui.painter().line(vec![p(0.24, 0.52), p(0.42, 0.70), p(0.77, 0.32)], Stroke::new(2.0_f32, Color32::WHITE));
    } else {
        ui.painter().rect_filled(b, 3.0, if resp.hovered() { t.hover } else { t.bg });
        ui.painter().rect_stroke(b, 3.0, Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
    }
    resp
}

/// A row with a checkbox at the right edge.
pub fn setting_check(ui: &mut egui::Ui, v: &mut bool, title: &str, desc: Option<&str>) -> egui::Response {
    if !row_visible(ui, title, desc.unwrap_or("")) {
        return ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
    }
    with_target(ui, title, |ui| setting_check_in(ui, v, title, desc))
}

fn setting_check_in(ui: &mut egui::Ui, v: &mut bool, title: &str, desc: Option<&str>) -> egui::Response {
    let w = ui.available_width();
    ui.add_space(12.0);
    let r = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            setting_text(ui, w - 40.0, title, desc);
            ui.allocate_ui_with_layout(egui::vec2(24.0, 0.0), egui::Layout::right_to_left(egui::Align::Min), |ui| checkbox(ui, v)).inner
        })
        .inner;
    setting_rule(ui);
    r
}

/// A row with a number box at the right edge (`input[type=number]`, 165 px).
pub fn setting_number(ui: &mut egui::Ui, title: &str, desc: Option<&str>, value: egui::DragValue<'_>) -> egui::Response {
    let t = tokens_ui(ui);
    let dark = ui.visuals().dark_mode;
    setting_row(ui, title, desc, |ui| {
        let v = ui.visuals_mut();
        let fill = if dark { hex(0x3b3b3b) } else { t.bg };
        for wv in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            wv.weak_bg_fill = fill;
            wv.bg_fill = fill;
            wv.corner_radius = CornerRadius::same(3);
        }
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, t.border);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, t.text_faint);
        ui.add_sized([165.0, 24.0], value)
    })
    .unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()))
}

/// A row whose control sits under its text at the full width (the desktop's
/// rows that are not wrapped in a `<label>`: radio lists, folder pickers,
/// list editors).
pub fn setting_below<R>(ui: &mut egui::Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if !row_visible(ui, title, desc.unwrap_or("")) {
        return None;
    }
    with_target(ui, title, |ui| {
        let w = ui.available_width();
        ui.add_space(12.0);
        setting_text(ui, w, title, desc);
        ui.add_space(6.0);
        let out = ui
            .allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.set_max_width(w);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                control(ui)
            })
            .inner;
        setting_rule(ui);
        Some(out)
    })
}

/// A desktop setting this edition does not have yet: its title and
/// description, dimmed like the desktop's unavailable rows, and a note.
pub fn setting_missing(ui: &mut egui::Ui, title: &str, desc: Option<&str>) {
    if !row_visible(ui, title, desc.unwrap_or("")) {
        return;
    }
    with_target(ui, title, |ui| {
        let t = tokens_ui(ui);
        let w = ui.available_width();
        ui.add_space(12.0);
        ui.scope(|ui| {
            ui.multiply_opacity(0.55);
            setting_text(ui, w, title, desc);
            ui.add_space(3.0);
            ui.label(RichText::new("Not in CardMirror Native yet.").size(12.8).italics().color(t.text_muted));
        });
        setting_rule(ui);
    });
}

/// A tab with no section titles (Comments & AI, Collaboration, ...): rows
/// belong to `name` for search, but no heading is drawn unless searching.
pub fn setting_section(ui: &mut egui::Ui, name: &str) {
    let ctx = ui.ctx().clone();
    ctx.data_mut(|d| d.insert_temp(st_id("section"), name.to_string()));
    if !settings_query(&ctx).is_empty() {
        ctx.data_mut(|d| d.insert_temp(st_id("pending"), Some(name.to_string())));
    }
}

/// A list of radio choices, one per line (`.pmd-…-editor label`).
pub fn radio_list<T: PartialEq + Clone>(ui: &mut egui::Ui, v: &mut T, opts: &[(T, &str)]) -> bool {
    let mut changed = false;
    for (val, label) in opts {
        if ui.radio(*v == *val, RichText::new(*label).size(14.4)).clicked() && *v != *val {
            *v = val.clone();
            changed = true;
        }
    }
    changed
}

/// A text box in the desktop's settings style (`.pmd-settings-text`, 12rem).
pub fn settings_text(ui: &mut egui::Ui, v: &mut String, hint: &str, password: bool) -> egui::Response {
    ui.add(egui::TextEdit::singleline(v).hint_text(hint).password(password).desired_width(192.0 - 14.0).margin(egui::Margin::symmetric(7, 5)).font(FontId::proportional(14.4)))
}

/// The desktop's large dialog (`.pmd-settings-dialog`, also used for Word
/// Count and the other big screens): centered over a dimmed backdrop, up to
/// 1100 × 800, a 17.6 px semibold title 20 px in with a close button at the
/// right, a rule under the header, and the body padded 20 px. Esc, the close
/// button or a click on the backdrop close it.
pub fn big_dialog<R>(ctx: &egui::Context, id: &str, title: &str, open: &mut bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    if !*open {
        return None;
    }
    let t = tokens(ctx);
    let scr = ctx.screen_rect();
    let size = egui::vec2((scr.width() - 80.0).clamp(420.0, 1100.0), (scr.height() - 70.0).clamp(260.0, 800.0));
    let mut close = false;
    let shown = egui::Modal::new(egui::Id::new(("big-dialog", id)))
        .backdrop_color(Color32::from_black_alpha(90))
        .frame(egui::Frame::window(&ctx.style()).inner_margin(0).corner_radius(8))
        .show(ctx, |outer| {
            let (rect, _) = outer.allocate_exact_size(size, egui::Sense::hover());
            let mut child = outer.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::LEFT)));
            child.set_clip_rect(rect.intersect(outer.clip_rect()));
            let ui = &mut child;
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.set_min_height(29.0);
                ui.add_space(20.0);
                ui.label(bold(title).size(17.6).color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(20.0);
                    if quiet_btn(ui, "\u{d7}", 22.0, t.text_secondary, t.text).on_hover_text("Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(12.0);
            ui.painter().hline(rect.x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, if ui.visuals().dark_mode { hex(0x292929) } else { hex(0xececec) }));
            ui.add_space(1.0);
            let body_h = rect.max.y - ui.cursor().min.y;
            egui::ScrollArea::vertical().id_salt(("big-dialog-body", id)).auto_shrink([false, false]).max_height(body_h).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 20, top: 14, bottom: 20 }).show(ui, |ui| {
                    ui.set_width(rect.width() - 40.0);
                    add(ui)
                })
                .inner
            })
            .inner
        });
    if close || shown.should_close() {
        *open = false;
    }
    Some(shown.inner)
}

/// A plain table in the desktop's style: small uppercase muted headings,
/// equal columns (the first left-aligned, the rest right-aligned), a
/// hairline under the heading row and under each row.
pub fn table(ui: &mut egui::Ui, heads: &[&str], rows: &[Vec<String>]) {
    let t = tokens_ui(ui);
    let rule = if ui.visuals().dark_mode { hex(0x292929) } else { hex(0xececec) };
    let w = ui.available_width();
    let n = heads.len().max(1);
    let cw = w / n as f32;
    let line = |ui: &mut egui::Ui, cells: &[String], head: bool| {
        let h = if head { 24.0 } else { 29.0 };
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        for (k, cell) in cells.iter().enumerate() {
            let (text, font, col) = if head {
                let spaced: String = cell.to_uppercase().chars().flat_map(|c| [c, '\u{200A}']).collect();
                (spaced, FontId::new(11.0, bold_family()), t.text_muted)
            } else {
                (cell.clone(), FontId::proportional(13.6), t.text)
            };
            let cell_r = egui::Rect::from_min_size(egui::pos2(r.min.x + cw * k as f32, r.min.y), egui::vec2(cw, h));
            let (anchor, pos) = if k == 0 { (egui::Align2::LEFT_CENTER, cell_r.left_center() + egui::vec2(4.0, 0.0)) } else { (egui::Align2::RIGHT_CENTER, cell_r.right_center() - egui::vec2(4.0, 0.0)) };
            ui.painter().with_clip_rect(cell_r).text(pos, anchor, text, font, col);
        }
        ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0_f32, rule));
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    line(ui, &heads.iter().map(|s| s.to_string()).collect::<Vec<_>>(), true);
    for row in rows {
        line(ui, row, false);
    }
}

/// The small pop-ups (`.pmd-route-dialog`): centered over a dimmed window,
/// 20 px side padding, rows 12 px apart. `None` when a click outside or Esc
/// dismissed it.
pub fn route_dialog<R>(ctx: &egui::Context, id: impl std::hash::Hash, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let shadow = egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(if ctx.style().visuals.dark_mode { 204 } else { 64 }) };
    let frame = egui::Frame::new().fill(tokens(ctx).bg).corner_radius(8).shadow(shadow).inner_margin(egui::Margin::symmetric(20, 16));
    let m = egui::Modal::new(egui::Id::new(("route-dialog", egui::Id::new(id)))).backdrop_color(Color32::from_black_alpha(if ctx.style().visuals.dark_mode { 140 } else { 102 })).frame(frame).show(ctx, |ui| {
        ui.set_width(width - 40.0);
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);
        add(ui)
    });
    (!m.should_close()).then_some(m.inner)
}

/// A pop-up's title line (`.pmd-route-header`).
pub fn route_header(ui: &mut egui::Ui, text: &str) {
    let t = tokens_ui(ui);
    ui.add(egui::Label::new(RichText::new(text).size(15.2).color(t.text)).wrap());
}

/// Cancel and OK at a pop-up's bottom right: `Some(false)` / `Some(true)`.
pub fn route_buttons(ui: &mut egui::Ui, ok: &str, cancel: &str) -> Option<bool> {
    let t = tokens_ui(ui);
    let mut out = None;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 25.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().button_padding = egui::vec2(14.4, 5.0);
        if fill_btn(ui, true, egui::Button::new(RichText::new(ok).size(13.6).color(t.on_accent)).stroke(Stroke::new(1.0_f32, t.accent)).corner_radius(4), t.accent).clicked() {
            out = Some(true);
        }
        if fill_btn(ui, true, egui::Button::new(RichText::new(cancel).size(13.6).color(t.text_muted)).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(4), Color32::TRANSPARENT).clicked() {
            out = Some(false);
        }
    });
    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        out = Some(true);
    }
    out
}

/// A pop-up's text box (`.pmd-text-prompt-input`), as wide as the pop-up.
pub fn prompt_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).font(FontId::proportional(15.2)).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(10, 7)))
}

/// A question answered with a line of text (`promptForText`): Some(true) on
/// OK, Some(false) when dismissed. The box has the keyboard, its text
/// selected, as soon as it opens.
pub fn prompt(ctx: &egui::Context, id: &str, message: &str, text: &mut String, hint: &str, ok: &str) -> Option<bool> {
    let opened = egui::Id::new(("prompt-open", id));
    let answer = route_dialog(ctx, ("prompt", id), 420.0, |ui| {
        route_header(ui, message);
        let r = prompt_field(ui, text, hint);
        if !ui.data(|d| d.get_temp::<bool>(opened).unwrap_or(false)) {
            ui.data_mut(|d| d.insert_temp(opened, true));
            r.request_focus();
            select_all(ui.ctx(), r.id, text);
        }
        route_buttons(ui, ok, "Cancel")
    })
    .unwrap_or(Some(false));
    if answer.is_some() {
        ctx.data_mut(|d| d.remove::<bool>(opened));
    }
    answer
}

/// Put the whole text of a box under the selection.
pub fn select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut s = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let (a, b) = (egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
    s.cursor.set_char_range(Some(egui::text::CCursorRange::two(a, b)));
    s.store(ctx, id);
}

/// A plain button of a small panel (`.pmd-recovery-sidebar-row-btn`).
pub fn small_button(ui: &mut egui::Ui, label: &str, size: f32, color: Option<Color32>, w: f32) -> egui::Response {
    let t = tokens_ui(ui);
    let c = color.unwrap_or(t.text);
    fill_btn(ui, true, egui::Button::new(RichText::new(label).size(size).color(c)).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(4).min_size(egui::vec2(w, 0.0)), Color32::TRANSPARENT)
}

/// A message with only an OK (`alertDialog`): true once it is closed.
pub fn alert(ctx: &egui::Context, message: &str) -> bool {
    let t = tokens(ctx);
    route_dialog(ctx, "alert", 420.0, |ui| {
        ui.add(egui::Label::new(RichText::new(message).size(14.4).color(t.text).line_height(Some(20.2))).wrap());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| primary_button(ui, "OK", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter))).inner
    })
    .unwrap_or(true)
}

/// A yes / no question (`confirmDialog`): Some(answer) once given.
pub fn confirm(ctx: &egui::Context, id: &str, title: &str, message: &str, ok: &str, cancel: &str) -> Option<bool> {
    let t = tokens(ctx);
    route_dialog(ctx, id, 460.0, |ui| {
        route_header(ui, title);
        egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(4).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(message).size(14.4).color(t.text).line_height(Some(20.2))).wrap());
        });
        route_buttons(ui, ok, cancel)
    })
    .unwrap_or(Some(false))
}

/// A question in prose with its answers in a row from the left
/// (`promptForChoice`): `Some(Some(i))` once picked, `Some(None)` when
/// cancelled. `warn` is the consequence not to miss; Enter picks `primary`.
#[allow(clippy::too_many_arguments)]
pub fn choice(ctx: &egui::Context, id: &str, title: &str, detail: &str, warn: Option<&str>, buttons: &[&str], primary: usize, cancel: &str) -> Option<Option<usize>> {
    let t = tokens(ctx);
    route_dialog(ctx, ("choice", id), 480.0, |ui| {
        route_header(ui, title);
        ui.add(egui::Label::new(RichText::new(detail).size(14.4).color(t.text).line_height(Some(20.9))).wrap());
        if let Some(w) = warn {
            let (line, fill) = if ui.visuals().dark_mode { (Color32::from_rgb(0xef, 0x44, 0x44), Color32::from_rgb(0x3a, 0x1a, 0x1a)) } else { (Color32::from_rgb(0xb0, 0x00, 0x20), Color32::from_rgb(0xff, 0xee, 0xee)) };
            egui::Frame::new().fill(fill).stroke(Stroke::new(1.0_f32, line)).corner_radius(4).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(w).size(14.4).family(bold_family()).color(line).line_height(Some(20.2))).wrap());
            });
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.spacing_mut().button_padding = egui::vec2(14.4, 5.0);
            for (i, b) in buttons.iter().enumerate() {
                if fill_btn(ui, true, egui::Button::new(RichText::new(*b).size(13.6).color(t.on_accent)).stroke(Stroke::new(1.0_f32, t.accent)).corner_radius(4), t.accent).clicked() {
                    pick = Some(Some(i));
                }
            }
            if fill_btn(ui, true, egui::Button::new(RichText::new(cancel).size(13.6).color(t.text_muted)).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(4), Color32::TRANSPARENT).clicked() {
                pick = Some(None);
            }
        });
        if primary < buttons.len() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            pick = Some(Some(primary));
        }
        pick
    })
    .unwrap_or(Some(None))
}

/// A question answered by picking a card (`promptForRouteChoice`), each with a
/// title and what it does, or by its number: `Some(Some(i))` once picked,
/// `Some(None)` when cancelled. `detail` is a muted line under the question.
pub fn ask(ctx: &egui::Context, id: &str, question: &str, detail: &str, choices: &[(&str, &str)], cancel: &str) -> Option<Option<usize>> {
    let t = tokens(ctx);
    let n = choices.len().max(1) as f32;
    let width = (n * 232.0 + 40.0).min(ctx.screen_rect().width() * 0.94).max(400.0);
    route_dialog(ctx, ("ask", id), width, |ui| {
        route_header(ui, question);
        if !detail.is_empty() {
            ui.add(egui::Label::new(RichText::new(detail).size(12.8).color(t.text_muted)).wrap());
        }
        let w = (ui.available_width() - 8.0 * (n - 1.0)) / n;
        let font = FontId::new(12.8, FontFamily::Name(crate::fonts::BUTTON.into()));
        let rows = choices.iter().map(|(_, sub)| ui.fonts(|f| f.layout(sub.to_string(), font.clone(), t.text, w - 20.0)).rows.len()).max().unwrap_or(1);
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (i, (title, sub)) in choices.iter().enumerate() {
                if route_card(ui, egui::vec2(w, 36.7 + 16.6 * rows as f32), title, sub, Some(&(i + 1).to_string()), true, false, true).clicked() {
                    pick = Some(Some(i));
                }
            }
        });
        const KEYS: [egui::Key; 5] = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5];
        for (i, k) in KEYS.into_iter().enumerate().take(choices.len()) {
            // Taken, or the document under the question gets the digit.
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k)) {
                ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
                pick = Some(Some(i));
            }
        }
        if !cancel.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().button_padding = egui::vec2(14.4, 5.0);
                if small_button(ui, cancel, 13.6, Some(t.text_muted), 0.0).clicked() {
                    pick = Some(None);
                }
            });
        }
        pick
    })
    .unwrap_or(Some(None))
}

/// A choice card (`.pmd-route-btn`): a title over a muted line, with its key
/// in a badge. `dashed`: the "make a new one" look, with a blue title.
pub fn route_card(ui: &mut egui::Ui, size: egui::Vec2, title: &str, sub: &str, key: Option<&str>, centered: bool, dashed: bool, enabled: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let p = ui.painter();
    let fill = if enabled && resp.hovered() { t.hover } else if dashed { t.bg } else { t.surface };
    p.rect_filled(rect, 6.0, fill);
    if dashed {
        let r = rect.shrink(0.5);
        // 6 px corners, as the solid ones.
        let mut pts = Vec::new();
        for (c, from) in [(r.left_top() + egui::vec2(6.0, 6.0), 180.0_f32), (r.right_top() + egui::vec2(-6.0, 6.0), 270.0), (r.right_bottom() - egui::vec2(6.0, 6.0), 0.0), (r.left_bottom() + egui::vec2(6.0, -6.0), 90.0)] {
            pts.extend((0..=4).map(|k| c + 6.0 * egui::Vec2::angled((from + 22.5 * k as f32).to_radians())));
        }
        pts.push(pts[0]);
        p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0_f32, t.border_soft), 3.0, 2.0));
    } else {
        p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
    }
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let (pad, right) = if centered { (9.6, 9.6) } else { (13.8, 39.4) };
    let w = (rect.width() - pad - right).max(10.0);
    let mk = |text: &str, font: FontId, color: Color32| {
        let mut j = egui::text::LayoutJob::default();
        let lh = font.size * 1.3;
        j.append(text, 0.0, egui::TextFormat { font_id: font, color, line_height: Some(lh), ..Default::default() });
        j.wrap.max_width = w;
        if centered {
            j.halign = egui::Align::Center;
        } else {
            j.wrap.max_rows = 1;
        }
        p.layout_job(j)
    };
    let named = |n: &str| FontFamily::Name(n.into());
    let a = mk(title, FontId::new(14.4, named(crate::fonts::BUTTON_BOLD)), fade(if dashed { t.accent } else { t.text }));
    let b = mk(sub, FontId::new(12.8, named(crate::fonts::BUTTON)), fade(t.text_muted));
    let h = a.size().y + b.size().y;
    let x = if centered { rect.center().x } else { rect.min.x + pad };
    let y = rect.center().y - h / 2.0 - 1.0;
    let ah = a.size().y;
    p.galley(egui::pos2(x, y), a, t.text);
    p.galley(egui::pos2(x, y + ah), b, t.text);
    if let Some(k) = key {
        let g = p.layout_no_wrap(k.to_string(), FontId::monospace(10.9), t.text_muted);
        let sz = egui::vec2(g.size().x + 12.2, 15.6);
        let c = if centered { egui::pos2(rect.max.x - 4.8 - sz.x / 2.0, rect.min.y + 4.8 + sz.y / 2.0) } else { egui::pos2(rect.max.x - 10.6 - sz.x / 2.0, rect.center().y) };
        let r = egui::Rect::from_center_size(c, sz);
        p.rect(r, 4.0, t.bg, Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
        p.galley(c - g.size() / 2.0, g, t.text_muted);
    }
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// The desktop's primary button (`.pmd-btn-primary`): accent fill, white text.
pub fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let t = tokens_ui(ui);
    // The desktop keeps the fill when the button is unavailable (the click is
    // just ignored).
    let b = egui::Button::new(RichText::new(text).color(Color32::WHITE)).stroke(Stroke::NONE).corner_radius(4).sense(if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    fill_btn(ui, true, b, t.accent)
}

/// A browser's "normal" line for the UI font at `size`: its height and how
/// far down its baseline is (measured in Chromium on macOS).
pub fn css_line(size: f32) -> (f32, f32) {
    const T: [(f32, f32, f32); 17] = [(9.6, 11.0, 9.0), (10.88, 13.0, 11.0), (11.2, 13.0, 11.0), (11.52, 13.0, 11.0), (11.84, 13.0, 11.0), (12.0, 15.0, 12.0), (12.16, 15.0, 12.0), (12.48, 15.0, 12.0), (12.8, 15.0, 12.0), (13.12, 16.0, 13.0), (13.6, 16.0, 13.0), (14.4, 17.0, 14.0), (14.72, 17.0, 14.0), (15.2, 18.0, 15.0), (16.0, 18.0, 15.0), (17.6, 21.0, 17.0), (20.0, 23.0, 19.0)];
    let m = T.iter().min_by(|a, b| (a.0 - size).abs().total_cmp(&(b.0 - size).abs())).unwrap();
    (m.1, m.2)
}

/// Lay out one line of UI text, cut with "…" at `max` points.
pub fn css_job(text: &str, size: f32, family: FontFamily, color: Color32, spacing: f32, max: f32) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    j.append(text, 0.0, egui::TextFormat { font_id: FontId::new(size, family), color, extra_letter_spacing: spacing, ..Default::default() });
    j.wrap = egui::text::TextWrapping { max_width: max, max_rows: 1, break_anywhere: true, overflow_character: Some('\u{2026}') };
    j
}

/// Draw a laid-out line with the top of its CSS line box at `at`.
pub fn css_put(p: &egui::Painter, at: egui::Pos2, g: std::sync::Arc<egui::Galley>, size: f32) {
    let base = g.rows.first().and_then(|r| r.glyphs.iter().rev().find(|g| g.chr.is_alphanumeric()).or(r.glyphs.first()).map(|gl| r.pos.y + gl.pos.y)).unwrap_or(0.0);
    p.galley(at + egui::vec2(0.0, css_line(size).1 - base), g, Color32::PLACEHOLDER);
}

/// Two colors mixed (`color-mix(in srgb, a pct, b)`).
pub fn mix(a: Color32, b: Color32, pct: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * pct + y as f32 * (1.0 - pct)).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

// Reading and flipping settings without drawing them: Search Everything's
// "Toggle …" and "Cycle …" rows. While a probe is on, the rows of the
// Settings dialog record what they are instead of drawing themselves.

#[derive(Clone, Debug, PartialEq)]
pub enum Probed {
    Toggle(bool),
    /// The choice now, and the one a cycle moves to.
    Choice(String, String),
    Other,
}

#[derive(Clone, Default)]
pub struct Probe {
    /// Every row: its desktop key, its section and its value.
    pub rows: Vec<(&'static str, String, Probed)>,
    /// The row to flip (or move to its next choice).
    pub flip: Option<String>,
}

pub fn probe_begin(ctx: &egui::Context, flip: Option<String>) {
    ctx.data_mut(|d| d.insert_temp(st_id("probe"), Some(Probe { rows: Vec::new(), flip })));
}

pub fn probe_end(ctx: &egui::Context) -> Probe {
    ctx.data_mut(|d| {
        let p = d.get_temp::<Option<Probe>>(st_id("probe")).flatten().unwrap_or_default();
        d.insert_temp::<Option<Probe>>(st_id("probe"), None);
        p
    })
}

/// Record a row; None when no probe is on, else whether to flip it.
pub fn probe_row(ctx: &egui::Context, key: &str, v: impl FnOnce() -> Probed) -> Option<bool> {
    ctx.data_mut(|d| {
        let mut p = d.get_temp::<Option<Probe>>(st_id("probe")).flatten()?;
        let section = d.get_temp::<String>(st_id("section")).unwrap_or_default();
        let flip = p.flip.as_deref() == Some(key);
        if let Some(m) = crate::settings_meta::META.iter().find(|m| m.0 == key) {
            p.rows.push((m.0, section, v()));
        }
        d.insert_temp(st_id("probe"), Some(p));
        Some(flip)
    })
}

/// The setting (by title) the dialog should scroll to once.
pub fn settings_scroll_to(ctx: &egui::Context, title: &str) {
    ctx.data_mut(|d| d.insert_temp(st_id("goto"), title.to_string()));
}

/// A right-click menu in the desktop's look (`.pmd-nav-context-menu`): white,
/// 4 px corners, full-width 27 px rows.
pub fn context_menu(resp: &egui::Response, add: impl FnOnce(&mut egui::Ui)) {
    let t = tokens(&resp.ctx);
    let dark = resp.ctx.style().visuals.dark_mode;
    let frame = egui::Frame::new().fill(t.bg).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(4).inner_margin(egui::Margin::symmetric(0, 4)).shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if dark { 128 } else { 38 }) });
    egui::Popup::context_menu(resp).frame(frame).show(|ui| {
        menu_look(ui);
        add(ui)
    });
}

/// Make plain buttons inside `ui` read as menu rows.
pub fn menu_look(ui: &mut egui::Ui) {
    let t = tokens_ui(ui);
    ui.set_min_width(198.0);
    ui.set_max_width(ui.data(|d| d.get_temp::<f32>(ui.id().with("menu-width"))).unwrap_or(198.0));
    let s = ui.style_mut();
    s.spacing.item_spacing = egui::vec2(0.0, 0.0);
    s.spacing.button_padding = egui::vec2(24.0, 5.6);
    s.spacing.interact_size.y = 27.2;
    s.text_styles.insert(TextStyle::Button, FontId::new(13.6, FontFamily::Proportional));
    s.text_styles.insert(TextStyle::Body, FontId::new(13.6, FontFamily::Proportional));
    let w = &mut s.visuals.widgets;
    for (v, fill) in [(&mut w.inactive, Color32::TRANSPARENT), (&mut w.hovered, t.hover), (&mut w.active, t.hover), (&mut w.open, t.hover)] {
        v.weak_bg_fill = fill;
        v.bg_fill = fill;
        v.bg_stroke = Stroke::NONE;
        v.corner_radius = CornerRadius::ZERO;
        v.expansion = 0.0;
    }
}

/// One row of a right-click menu, with its key at the right.
pub fn menu_item(ui: &mut egui::Ui, label: &str, hint: &str, enabled: bool) -> egui::Response {
    let t = tokens_ui(ui);
    let g = ui.painter().layout_job(css_job(label, 13.6, FontFamily::Proportional, if enabled { t.text } else { t.text_muted }, 0.0, f32::INFINITY));
    let h = ui.painter().layout_job(css_job(hint, 11.56, FontFamily::Proportional, t.text_muted, 0.0, f32::INFINITY));
    let need = 28.0 + g.size().x + if hint.is_empty() { 0.0 } else { 24.0 + h.size().x } + 24.0;
    // As wide as the widest row (known after the first frame).
    let id = ui.id().with("menu-width");
    let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(198.0).max(need);
    ui.data_mut(|d| d.insert_temp(id, w));
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 27.2), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, t.hover);
    }
    css_put(ui.painter(), rect.min + egui::vec2(28.0, 5.6), g, 13.6);
    if !hint.is_empty() {
        let x = rect.max.x - 24.0 - h.size().x;
        css_put(ui.painter(), egui::pos2(x, rect.min.y + 5.6), h, 11.52);
    }
    resp
}
