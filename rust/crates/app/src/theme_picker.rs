//! The "Theme colors" control in Settings \u{2192} Appearance
//! (`app-theme-picker.ts`): a hue by vividness field with one to three
//! colors to drag, pages of presets, and depth, intensity and grain.
//! Every change takes effect at once, so the app itself is the preview.

use cardmirror_core::app_theme::{self as at, Seed, Theme};
use eframe::egui::{self, pos2, vec2, Color32, Key, Mesh, Rect, RichText, Sense, Stroke, StrokeKind};

use crate::chrome::{self, tokens_ui};

const W: f32 = 352.0;
const INSET: f32 = 13.6;

fn c32([r, g, b]: at::Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn square(ui: &mut egui::Ui, on: bool, text: &str, tip: &str) -> bool {
    let b = egui::Button::new(RichText::new(text).size(13.6)).min_size(vec2(25.6, 25.6)).corner_radius(4);
    ui.add_enabled(on, b).on_hover_text(tip).clicked()
}

fn slider(ui: &mut egui::Ui, on: bool, label: &str, v: &mut f64) {
    let t = tokens_ui(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.4;
        ui.allocate_ui_with_layout(vec2(if label.len() > 9 { 104.0 } else { 67.2 }, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(ui.max_rect().width());
            ui.label(RichText::new(label).size(13.6).color(t.text));
        });
        let (r, resp) = ui.allocate_exact_size(vec2((W - (r_left(ui) - ui.max_rect().min.x)).max(80.0), 20.0), if on { Sense::click_and_drag() } else { Sense::hover() });
        let track = r.shrink2(vec2(8.0, 0.0));
        if let (true, Some(p)) = (resp.dragged() || resp.clicked(), resp.interact_pointer_pos()) {
            *v = f64::from((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
        }
        if on && resp.clicked() {
            resp.request_focus();
        }
        if resp.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            let step = ui.input(|i| f64::from(i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32)) * 0.01;
            *v = (*v + step).clamp(0.0, 1.0);
        }
        // Chromium's own range control: a 4 px track, filled to the thumb.
        let accent = if on { if resp.hovered() || resp.dragged() { t.accent_hover } else { t.accent } } else { t.border };
        let x = track.min.x + track.width() * *v as f32;
        let bar = |a: f32, b: f32| Rect::from_min_max(pos2(a, r.center().y - 3.0), pos2(b, r.center().y + 3.0));
        ui.painter().rect(bar(track.min.x, track.max.x), 3.0, t.surface_alt, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
        ui.painter().rect_filled(bar(track.min.x, x), 3.0, accent);
        ui.painter().circle_filled(pos2(x, r.center().y), 8.0, accent);
        if resp.has_focus() {
            ui.painter().circle_stroke(pos2(x, r.center().y), 10.0, Stroke::new(2.0_f32, t.accent));
        }
        let (now, name) = (*v * 100.0, label.to_string());
        resp.widget_info(|| egui::WidgetInfo::slider(on, now, name.clone()));
    });
}

fn r_left(ui: &egui::Ui) -> f32 {
    ui.cursor().min.x
}

/// A preset's circle: its color, or its colors fading from corner to corner.
fn swatch(p: &egui::Painter, c: egui::Pos2, r: f32, colors: &[Seed], line: Color32) {
    let stops: Vec<Color32> = colors.iter().map(|s| c32(s.display())).collect();
    if let [one] = stops[..] {
        p.circle_filled(c, r, one);
    } else {
        let at = |t: f32| {
            let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
            let i = (t as usize).min(stops.len() - 2);
            chrome::mix(stops[i + 1], stops[i], t - i as f32)
        };
        let mut m = Mesh::default();
        m.colored_vertex(c, at(0.5));
        const N: u32 = 48;
        for i in 0..N {
            let d = egui::Vec2::angled(i as f32 / N as f32 * std::f32::consts::TAU) * r;
            m.colored_vertex(c + d, at(0.5 + (d.x + d.y) / (4.0 * r)));
            m.add_triangle(0, 1 + i, 1 + (i + 1) % N);
        }
        p.add(m);
    }
    p.circle_stroke(c, r, Stroke::new(1.0_f32, line));
}

pub fn show(ui: &mut egui::Ui, theme: &mut Theme) {
    let t = tokens_ui(ui);
    let id = ui.make_persistent_id("theme-colors");
    let (mut page, mut selected, mut held) = ui.data(|d| d.get_temp::<(usize, usize, Option<usize>)>(id)).unwrap_or_else(|| {
        let page = (0..at::PAGES.len()).find(|p| at::presets(*p).iter().any(|c| c.1 == theme.colors)).unwrap_or(0);
        (page, 0, None)
    });
    ui.spacing_mut().item_spacing.y = 9.6;
    ui.add_space(4.0);

    // The field: hue across, vividness down, drawn as whole dots.
    let (frame, resp) = ui.allocate_exact_size(vec2(W, 152.0), Sense::click_and_drag());
    let plane = frame.shrink(INSET);
    let p = ui.painter().clone();
    p.rect(frame, 10.0, t.bg, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
    let (nx, ny) = ((plane.width() / 12.0).round(), (plane.height() / 12.0).round());
    let cell = vec2(plane.width() / nx, plane.height() / ny);
    let grey = c32(Seed::new(0.0, 0.0).display());
    for x in 0..nx as usize {
        let hue = c32(Seed::new(f64::from((x as f32 + 0.5) / nx) * 360.0, 1.0).display());
        for y in 0..ny as usize {
            let c = plane.min + vec2((x as f32 + 0.5) * cell.x, (y as f32 + 0.5) * cell.y);
            p.circle_filled(c, cell.min_elem() * 0.5 * std::f32::consts::SQRT_2 * 0.37, chrome::mix(grey, hue, (y as f32 + 0.5) / ny));
        }
    }
    let spot = |s: &Seed| pos2(plane.min.x + plane.width() * (s.h / 360.0) as f32, plane.min.y + plane.height() * (1.0 - s.c) as f32);
    let size = |i: usize| if i == 0 { 12.0 } else { 8.8 };
    if resp.is_pointer_button_down_on() {
        if let Some(at) = resp.interact_pointer_pos() {
            if held.is_none() {
                // The handle pressed (the last drawn is on top), else the first.
                let hit = theme.colors.iter().enumerate().rev().find(|(i, s)| spot(s).distance(at) <= size(*i) + 1.0).map_or(0, |h| h.0);
                held = Some(hit);
                selected = hit;
                resp.request_focus();
            }
            let x = f64::from((at.x - plane.min.x) / plane.width()).clamp(0.0, 1.0);
            let y = f64::from((at.y - plane.min.y) / plane.height()).clamp(0.0, 1.0);
            let (h, c) = ((x * 360.0).min(359.9), 1.0 - y);
            match held {
                Some(i) if i < theme.colors.len() => at::move_color(&mut theme.colors, i, h, c),
                _ => theme.colors = vec![Seed::new(h, c)],
            }
        }
    } else {
        held = None;
    }
    selected = selected.min(theme.colors.len().saturating_sub(1));
    if let (true, Some(s)) = (resp.has_focus(), theme.colors.get(selected).copied()) {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let (dx, dy, fine) = ui.input(|i| {
            let n = |k| i.num_presses(k) as f64;
            (n(Key::ArrowRight) - n(Key::ArrowLeft), n(Key::ArrowUp) - n(Key::ArrowDown), i.modifiers.shift)
        });
        if dx != 0.0 || dy != 0.0 {
            let (sh, sc) = if fine { (1.0, 0.01) } else { (5.0, 0.05) };
            at::move_color(&mut theme.colors, selected, (s.h + dx * sh).clamp(0.0, 359.9), s.c + dy * sc);
        }
    }
    let many = theme.colors.len() > 1;
    for (i, s) in theme.colors.iter().enumerate() {
        let (c, r) = (spot(s), size(i));
        p.circle_filled(c + vec2(0.0, 1.0), r + 2.0, Color32::from_black_alpha(40));
        p.circle_filled(c, r + 1.0, Color32::from_black_alpha(90));
        p.circle(c, r - 1.0, c32(s.display()), Stroke::new(2.0_f32, t.bg));
        if (many || resp.has_focus()) && i == selected {
            p.circle_stroke(c, r + 1.0, Stroke::new(2.0_f32, t.accent));
        }
    }
    let on_handle = resp.hover_pos().is_some_and(|m| theme.colors.iter().enumerate().any(|(i, s)| spot(s).distance(m) <= size(i)));
    let n = theme.colors.len();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Theme colors field. Arrow keys adjust the selected color."));
    resp.on_hover_cursor(if held.is_some() { egui::CursorIcon::Grabbing } else if on_handle { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
    if n == 0 {
        ui.label(RichText::new("Click the field or pick a preset to choose a color.").size(12.8).color(t.text_secondary));
    }

    ui.horizontal(|ui| {
        ui.set_width(W);
        ui.spacing_mut().item_spacing.x = 6.4;
        if square(ui, n > 0, "\u{2212}", "Remove a color") {
            theme.colors.pop();
        }
        if square(ui, n < at::MAX_COLORS, "+", "Add a color") {
            selected = n;
            theme.colors.push(theme.colors.last().map_or(Seed::new(255.0, 0.8), |l| at::linked(*l)));
        }
        ui.label(RichText::new(match n { 0 => "Built-in colors".into(), 1 => "1 color".into(), n => format!("{n} colors") }).size(13.6).color(t.text_secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = egui::Button::new(RichText::new("Default colors").size(13.6)).min_size(vec2(0.0, 25.6)).corner_radius(4);
            if ui.add_enabled(n > 0, b).on_hover_text("Remove the theme colors and go back to the built-in look").clicked() {
                theme.colors.clear();
            }
        });
    });

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.4;
        if square(ui, true, "\u{2039}", "Previous presets") {
            page = (page + at::PAGES.len() - 1) % at::PAGES.len();
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 5.6;
            for (name, colors) in at::presets(page) {
                let (r, resp) = ui.allocate_exact_size(vec2(21.6, 21.6), Sense::click());
                let on = colors == theme.colors;
                swatch(ui.painter(), r.center(), 10.3, &colors, t.border);
                if on || resp.has_focus() {
                    ui.painter().circle_stroke(r.center(), 13.8, Stroke::new(2.0_f32, t.accent));
                }
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, &name));
                if resp.on_hover_text(&name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    theme.colors = colors;
                    selected = 0;
                }
            }
        });
        if square(ui, true, "\u{203A}", "Next presets") {
            page = (page + 1) % at::PAGES.len();
        }
        ui.label(RichText::new(at::PAGES[page]).size(13.6).color(t.text_secondary));
    });

    let on = !theme.colors.is_empty();
    let span = at::PALE - at::DEEP;
    let was = (at::PALE - theme.colors.get(selected).map_or(at::STANDARD, Seed::depth)) / span;
    let mut depth = was;
    slider(ui, on, &if theme.colors.len() > 1 { format!("Depth (color {})", selected + 1) } else { "Depth".into() }, &mut depth);
    if depth != was {
        if let Some(s) = theme.colors.get_mut(selected) {
            *s = s.with_depth(at::PALE - depth * span);
        }
    }
    slider(ui, on, "Intensity", &mut theme.intensity);
    slider(ui, on, "Grain", &mut theme.grain);
    ui.data_mut(|d| d.insert_temp(id, (page, selected, held)));
}
